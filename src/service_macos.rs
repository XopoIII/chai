//! macOS launchd bootstrap with retries across an asynchronous unload.

use std::time::Duration;

#[cfg(target_os = "macos")]
use super::{exec, unit_path};

/// How long `wait_until_unloaded` waits for launchd to drop the job.
pub(super) const UNLOAD_BUDGET: Duration = Duration::from_secs(15);
/// Poll interval while launchd tears the job down.
pub(super) const UNLOAD_POLL: Duration = Duration::from_millis(250);

/// Waits for launchd to drop the job after `bootout`.
///
/// `launchctl bootout` can return while launchd is still tearing the job down,
/// so an immediate `bootstrap` or status check races the unload. Polls until
/// the job disappears or the budget is spent.
#[cfg(any(target_os = "macos", test))]
pub(super) fn wait_for_launchd_unload<Q, S>(
    mut loaded: Q,
    mut sleep: S,
    budget: Duration,
    poll: Duration,
) -> bool
where
    Q: FnMut() -> bool,
    S: FnMut(Duration),
{
    let mut waited = Duration::ZERO;
    loop {
        if !loaded() {
            return true;
        }
        if waited >= budget {
            return false;
        }
        sleep(poll);
        waited += poll;
    }
}

/// True while launchd still registers the daemon job.
#[cfg(target_os = "macos")]
fn mac_job_loaded() -> bool {
    use std::process::{Command, Stdio};
    Command::new("launchctl")
        .args(["print", "system/dev.chai.daemon"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Best-effort wait after bootout so the next call does not race launchd.
#[cfg(target_os = "macos")]
pub(super) fn wait_until_unloaded() -> bool {
    wait_for_launchd_unload(
        mac_job_loaded,
        std::thread::sleep,
        UNLOAD_BUDGET,
        UNLOAD_POLL,
    )
}

/// Loads the job, retrying while launchd finishes an earlier bootout.
#[cfg(target_os = "macos")]
pub(super) fn bootstrap() -> Result<(), String> {
    let plist = unit_path();
    let plist = plist
        .to_str()
        .ok_or_else(|| "the unit path is not valid UTF-8".to_owned())?;
    // launchd finishes removing a job asynchronously, so bootstrap can fail
    // with an I/O error for a moment after bootout and kickstart can miss the
    // still-unloading label. Retry both until one starts the new binary.
    for attempt in 0..12 {
        if exec("launchctl", &["bootstrap", "system", plist])
            || exec("launchctl", &["kickstart", "-k", "system/dev.chai.daemon"])
        {
            return Ok(());
        }
        if attempt < 11 {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    Err("launchctl could not start the service; run `chai service status`".to_owned())
}
