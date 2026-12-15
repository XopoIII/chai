//! macOS launchd bootstrap with retries across an asynchronous unload.

use std::time::Duration;

use super::{exec, unit_path};

/// Loads the job, retrying while launchd finishes an earlier bootout.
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
