//! Runs the configured relay-rotation command after a region or network failure.
//!
//! The command belongs to the user: it may restart a tunnel on the relay VPS,
//! switch a provider egress or call a local script. The service only enforces a
//! cooldown and the connection-failure threshold so a broken command cannot
//! turn into a restart loop.

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::proxy::Proxy;
use crate::ui::Style;

/// Shortest gap between two rotations triggered by the same process.
const COOLDOWN: Duration = Duration::from_secs(20);
/// How long the external rotation command may run.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(25);
/// Polling step while the external command is running.
const WAIT_STEP: Duration = Duration::from_millis(100);

/// Rotation throttling state owned by the service loop.
#[derive(Debug, Default)]
pub(super) struct Rotation {
    last: Option<Instant>,
    failure_base: Option<u64>,
}

impl Rotation {
    /// Rotates the egress after a region refusal from the active relay.
    pub(super) fn on_refusal(&mut self, style: &Style, config: &Config, relay: &str) -> bool {
        self.run(style, config, Some(relay), "region refusal")
    }

    /// Rotates the egress after repeated failed connections through the relay.
    pub(super) fn on_failures(
        &mut self,
        style: &Style,
        config: &Config,
        proxy: Option<&Proxy>,
    ) -> bool {
        let Some(active) = proxy else {
            return false;
        };
        let epoch = active.failures();
        let Some(base) = self.failure_base else {
            self.failure_base = Some(epoch);
            return false;
        };
        if epoch.saturating_sub(base) < 2 {
            return false;
        }
        self.failure_base = Some(epoch);
        let Some(relay) = active_relay(config, active) else {
            return false;
        };
        self.run(style, config, Some(&relay), "connection failures")
    }

    fn run(&mut self, style: &Style, config: &Config, relay: Option<&str>, reason: &str) -> bool {
        let Some(command) = config.relay_rotate.as_deref() else {
            return false;
        };
        if relay.is_none() {
            return false;
        }
        if self.last.is_some_and(|at| at.elapsed() < COOLDOWN) {
            return false;
        }
        self.last = Some(Instant::now());
        match execute(command) {
            Ok(detail) => {
                style.ok("relay", &format!("egress rotated after {reason}"));
                if !detail.is_empty() && std::env::var_os("CHAI_DEBUG").is_some() {
                    style.info("rotate", detail.lines().next().unwrap_or_default());
                }
                if let Some(relay) = relay {
                    crate::quarantine::clear_relay(relay);
                }
                true
            }
            Err(error) => {
                style.warn("relay", &format!("egress rotation failed: {error}"));
                false
            }
        }
    }
}

/// True when the active relay for the primary host is a configured address.
fn active_relay(config: &Config, proxy: &Proxy) -> Option<String> {
    let host = config.hosts.first()?;
    let relay = proxy.primary_for(host)?;
    crate::relaylist::merged(config)
        .iter()
        .any(|known| known == &relay)
        .then_some(relay)
}

/// Runs the configured command with a hard deadline.
fn execute(command: &str) -> Result<String, String> {
    execute_for(command, COMMAND_TIMEOUT)
}

fn shell_command(command: &str) -> Command {
    #[cfg(windows)]
    {
        let mut shell = Command::new("cmd");
        shell.args(["/D", "/C"]).arg(command);
        shell
    }
    #[cfg(not(windows))]
    {
        let mut shell = Command::new("sh");
        shell.arg("-c").arg(command);
        shell
    }
}

fn execute_for(command: &str, timeout: Duration) -> Result<String, String> {
    let mut shell = shell_command(command);
    shell
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // The command is usually an SSH client that drives a remote helper.
        // Its own group lets a timeout kill the whole tree, not only `sh`,
        // so the remote rotation does not outlive the deadline.
        shell.process_group(0);
    }
    let mut child = shell
        .spawn()
        .map_err(|error| format!("cannot start: {error}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = String::new();
                if let Some(mut pipe) = child.stdout.take() {
                    let _ = pipe.read_to_string(&mut stdout);
                }
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }
                let text = stdout.trim().to_owned();
                if status.success() {
                    return Ok(text);
                }
                let error = stderr.trim().to_owned();
                let detail = if error.is_empty() { text } else { error };
                return Err(if detail.is_empty() {
                    format!("command exited with {status}")
                } else {
                    detail.lines().next().unwrap_or_default().to_owned()
                });
            }
            Ok(None) if Instant::now() >= deadline => {
                terminate(&mut child);
                return Err("command timed out".to_owned());
            }
            Ok(None) => sleep(WAIT_STEP),
            Err(error) => {
                terminate(&mut child);
                return Err(error.to_string());
            }
        }
    }
}

/// Stops the shell and every child it started, then reaps it.
#[cfg(unix)]
#[expect(
    unsafe_code,
    reason = "killing a process group has no safe wrapper without extra crates"
)]
fn terminate(child: &mut std::process::Child) {
    use std::ffi::c_int;

    unsafe extern "C" {
        fn kill(pid: c_int, signal: c_int) -> c_int;
    }

    const SIGKILL: c_int = 9;
    if let Ok(pid) = c_int::try_from(child.id()) {
        let _ = unsafe { kill(-pid, SIGKILL) };
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Stops the shell, then reaps it.
#[cfg(not(unix))]
fn terminate(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    const SUCCESS_COMMAND: &str = "echo   rotated";
    #[cfg(not(windows))]
    const SUCCESS_COMMAND: &str = "printf '  rotated\\n'";
    #[cfg(windows)]
    const FAIL_COMMAND: &str = "echo first line 1>&2 & exit 3";
    #[cfg(not(windows))]
    const FAIL_COMMAND: &str = "echo 'first line' >&2; exit 3";
    #[cfg(windows)]
    const SLEEP_COMMAND: &str = "ping -n 30 127.0.0.1 >nul";
    #[cfg(not(windows))]
    const SLEEP_COMMAND: &str = "sleep 30";

    #[test]
    fn a_command_returns_trimmed_output_on_success() {
        assert_eq!(
            execute_for(SUCCESS_COMMAND, Duration::from_secs(2)).as_deref(),
            Ok("rotated")
        );
    }

    #[test]
    fn a_failing_command_reports_its_first_error_line() {
        let error = execute_for(FAIL_COMMAND, Duration::from_secs(2))
            .err()
            .unwrap_or_default();
        assert!(error.contains("first line"));
    }

    #[test]
    fn a_silent_timeout_is_an_error() {
        let error = execute_for(SLEEP_COMMAND, Duration::from_millis(150)).err();
        assert_eq!(error.as_deref(), Some("command timed out"));
    }

    #[cfg(unix)]
    #[test]
    fn a_timeout_does_not_leave_children_running() {
        let marker = std::env::temp_dir().join(format!("chai-rotate-child-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let script = format!("(sleep 0.4; : > '{}') & wait", marker.display());
        let error = execute_for(&script, Duration::from_millis(100)).err();
        assert_eq!(error.as_deref(), Some("command timed out"));
        sleep(Duration::from_millis(550));
        assert!(!marker.exists(), "a child process outlived the timeout");
        let _ = std::fs::remove_file(&marker);
    }
}
