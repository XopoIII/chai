//! Windows scheduled tasks that run and restart the background service.
//!
//! The service is a task, and a task cannot end itself: `schtasks /End` from
//! inside the task kills the process before the matching `/Run` can happen.
//! The daily update used to do exactly that and left the proxy stopped until
//! the next boot. A second task now performs the stop and start. It lives
//! outside the task it replaces, and a request file tells it when a restart is
//! wanted, so its boot trigger does nothing on a normal start.

use std::path::{Path, PathBuf};

use crate::{config, service};

/// The task that runs the service.
const SERVICE: &str = "chai";
/// The task that restarts the service without being part of it.
const HELPER: &str = "chai restart";
const MAIN_XML: &str = "chai-task.xml";
const HELPER_XML: &str = "chai-restart.xml";
const REQUEST: &str = "restart-request";

/// Settings shared by both tasks.
///
/// A task registered by `schtasks /Create` defaults to a 72-hour execution
/// limit, which would stop a service that is meant to run until reboot. The
/// service task also restarts after a crash instead of waiting for the next
/// boot. The helper runs for a moment at boot and exits.
const SETTINGS: &str = "\
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\n\
    <AllowHardTerminate>true</AllowHardTerminate>\n\
    <StartWhenAvailable>true</StartWhenAvailable>\n\
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>\n\
    <IdleSettings>\n\
      <StopOnIdleEnd>false</StopOnIdleEnd>\n\
      <RestartOnIdle>false</RestartOnIdle>\n\
    </IdleSettings>\n\
    <AllowStartOnDemand>true</AllowStartOnDemand>\n\
    <Enabled>true</Enabled>\n\
    <Hidden>false</Hidden>\n\
    <RunOnlyIfIdle>false</RunOnlyIfIdle>\n\
    <WakeToRun>false</WakeToRun>\n\
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\n\
    <Priority>7</Priority>\n";

/// Registers both tasks, replacing older definitions.
pub(crate) fn install(binary: &Path) -> Result<(), String> {
    install_main(binary)?;
    install_helper(binary)
}

/// Registers the restart task only, when it is missing.
///
/// Called by the service at startup, so a binary updated by an older release
/// gains the helper without a reinstall.
pub(crate) fn ensure() -> Result<(), String> {
    if service::exec("schtasks", &["/Query", "/TN", HELPER]) {
        return Ok(());
    }
    install_helper(&service::binary_path())
}

/// True when the service task is installed, even for a non-elevated caller.
///
/// The task itself is registered as SYSTEM, so `schtasks /Query` is denied to
/// ordinary users. The marker lives in the world-readable data directory; the
/// legacy marker in the protected config directory and the listening proxy
/// detect installs created before the marker moved.
pub(crate) fn installed() -> bool {
    let current = config::system_data_dir().join("chai-task.txt");
    if current.exists() {
        return true;
    }
    let legacy = config::system_config_dir().join("chai-task.txt");
    legacy.exists()
        || service::exec("schtasks", &["/Query", "/TN", SERVICE])
        || service::proxy_listening(service::system_proxy_port())
}

/// Removes the marker older releases wrote into the protected config directory.
pub(crate) fn remove_legacy_marker() {
    let legacy = config::system_config_dir().join("chai-task.txt");
    let _ = std::fs::remove_file(legacy);
}

/// Removes the restart task and the files that belong to it.
pub(crate) fn remove() {
    let _ = service::exec("schtasks", &["/End", "/TN", HELPER]);
    let _ = service::exec("schtasks", &["/Delete", "/TN", HELPER, "/F"]);
    let _ = std::fs::remove_file(request_path());
    for file in [MAIN_XML, HELPER_XML] {
        let _ = std::fs::remove_file(config::system_config_dir().join(file));
    }
}

/// Restarts the service from wherever the request comes from.
///
/// A separate process may end and start the task directly; the service itself
/// may not, so it leaves a request for the helper and returns before the helper
/// stops it.
pub(crate) fn restart() -> Result<(), String> {
    if request().is_ok() {
        return Ok(());
    }
    if config::system_mode() {
        return Err("cannot start the service restart task; run `chai service restart`".to_owned());
    }
    if service::exec("schtasks", &["/End", "/TN", SERVICE])
        && service::exec("schtasks", &["/Run", "/TN", SERVICE])
    {
        Ok(())
    } else {
        Err("could not restart the service".to_owned())
    }
}

/// Runs inside the restart task: restarts the service when a request exists.
pub(crate) fn helper() -> Result<(), String> {
    let path = request_path();
    if !requested_at(&path) {
        return Ok(());
    }
    // Ending a task that is not running is an error on some builds; the start
    // below is what matters.
    let _ = service::stop();
    service::wait_until_inactive();
    // The task may predate this binary; rewrite it while nothing is running.
    let _ = install_main(&service::binary_path());
    match service::start() {
        Ok(()) => {
            clear_request_at(&path);
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn install_main(binary: &Path) -> Result<(), String> {
    let fallback = || {
        let command = format!("\"{}\" service run --system", binary.display());
        service::exec(
            "schtasks",
            &[
                "/Create", "/TN", SERVICE, "/TR", &command, "/SC", "ONSTART", "/RU", "SYSTEM",
                "/RL", "HIGHEST", "/F",
            ],
        )
    };
    register(SERVICE, MAIN_XML, &main_xml(binary), fallback)
}

fn install_helper(binary: &Path) -> Result<(), String> {
    let fallback = || {
        let command = format!("\"{}\" service restart-helper --system", binary.display());
        service::exec(
            "schtasks",
            &[
                "/Create", "/TN", HELPER, "/TR", &command, "/SC", "ONSTART", "/RU", "SYSTEM",
                "/RL", "HIGHEST", "/F",
            ],
        )
    };
    register(HELPER, HELPER_XML, &helper_xml(binary), fallback)
}

/// Registers a task from its XML, falling back to `schtasks /Create`.
fn register(
    name: &str,
    file: &str,
    xml: &str,
    fallback: impl FnOnce() -> bool,
) -> Result<(), String> {
    let path = config::system_config_dir().join(file);
    if write_utf16(&path, xml).is_ok() {
        let path = path.to_string_lossy().into_owned();
        if service::exec("schtasks", &["/Create", "/TN", name, "/XML", &path, "/F"]) {
            return Ok(());
        }
    }
    if fallback() {
        Ok(())
    } else {
        Err(format!("cannot register the scheduled task {name}"))
    }
}

/// Asks the helper to perform the restart.
fn request() -> Result<(), String> {
    let path = request_path();
    write_request_at(&path, env!("CARGO_PKG_VERSION"))?;
    if service::exec("schtasks", &["/Run", "/TN", HELPER]) {
        return Ok(());
    }
    clear_request_at(&path);
    Err("cannot start the service restart task".to_owned())
}

fn request_path() -> PathBuf {
    config::system_data_dir().join(REQUEST)
}

fn requested_at(path: &Path) -> bool {
    path.is_file()
}

fn write_request_at(path: &Path, version: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    std::fs::write(path, format!("{version}\n"))
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn clear_request_at(path: &Path) {
    let _ = std::fs::remove_file(path);
}

fn main_xml(binary: &Path) -> String {
    let command = escape(&binary.display().to_string());
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n\
  <RegistrationInfo>\n\
    <Description>chai background service</Description>\n\
  </RegistrationInfo>\n\
  <Triggers>\n\
    <BootTrigger>\n\
      <Enabled>true</Enabled>\n\
    </BootTrigger>\n\
  </Triggers>\n\
  <Principals>\n\
    <Principal id=\"Author\">\n\
      <UserId>S-1-5-18</UserId>\n\
      <RunLevel>HighestAvailable</RunLevel>\n\
    </Principal>\n\
  </Principals>\n\
  <Settings>\n\
{SETTINGS}\
    <RestartOnFailure>\n\
      <Interval>PT1M</Interval>\n\
      <Count>3</Count>\n\
    </RestartOnFailure>\n\
  </Settings>\n\
  <Actions Context=\"Author\">\n\
    <Exec>\n\
      <Command>{command}</Command>\n\
      <Arguments>service run --system</Arguments>\n\
    </Exec>\n\
  </Actions>\n\
</Task>\n"
    )
}

fn helper_xml(binary: &Path) -> String {
    let command = escape(&binary.display().to_string());
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n\
  <RegistrationInfo>\n\
    <Description>chai service restart</Description>\n\
  </RegistrationInfo>\n\
  <Triggers />\n\
  <Principals>\n\
    <Principal id=\"Author\">\n\
      <UserId>S-1-5-18</UserId>\n\
      <RunLevel>HighestAvailable</RunLevel>\n\
    </Principal>\n\
  </Principals>\n\
  <Settings>\n\
{SETTINGS}\
  </Settings>\n\
  <Actions Context=\"Author\">\n\
    <Exec>\n\
      <Command>{command}</Command>\n\
      <Arguments>service restart-helper --system</Arguments>\n\
    </Exec>\n\
  </Actions>\n\
</Task>\n"
    )
}

/// Task Scheduler reads its XML as UTF-16; a plain UTF-8 file can be rejected.
fn write_utf16(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(path, bytes)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |value| value.as_nanos());
        std::env::temp_dir().join(format!("chai-task-{}-{nanos}-{name}", std::process::id()))
    }

    #[test]
    fn the_service_task_has_no_time_limit_and_restarts_after_a_crash() {
        let xml = main_xml(Path::new(r"C:\ProgramData\chai\chai.exe"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<RestartOnFailure>"));
        assert!(xml.contains("<BootTrigger>"));
        assert!(xml.contains("<Command>C:\\ProgramData\\chai\\chai.exe</Command>"));
        assert!(xml.contains("service run --system"));
    }

    #[test]
    fn the_helper_task_has_no_trigger() {
        let xml = helper_xml(Path::new(r"C:\ProgramData\chai\chai.exe"));
        assert!(xml.contains("<Triggers />"));
        assert!(!xml.contains("<BootTrigger>"));
        assert!(xml.contains("service restart-helper --system"));
    }

    #[test]
    fn the_task_file_is_utf16_and_escaped() {
        let path = unique("xml");
        let xml = main_xml(Path::new(r"C:\a&b\chai.exe"));
        write_utf16(&path, &xml).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
        let units: Vec<u16> = bytes[2..]
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let text = String::from_utf16(&units).unwrap();
        assert!(text.contains(r"C:\a&amp;b\chai.exe"));
    }

    #[test]
    fn a_request_stays_until_the_helper_clears_it() {
        let path = unique("request");
        write_request_at(&path, "0.18.2").unwrap();
        assert!(requested_at(&path));
        clear_request_at(&path);
        assert!(!requested_at(&path));
        clear_request_at(&path);
        assert!(!requested_at(&path));
    }
}
