//! System service lifecycle for the persistent relay.
//!
//! The service keeps the loopback proxy and the scoped DNS relay alive after
//! the terminal closes. It is the only part of chai that writes system files,
//! and `chai uninstall` removes every one of them.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

#[cfg(any(target_os = "macos", test))]
#[path = "service_macos.rs"]
mod macos;

/// Label or unit name used by the platform service manager.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Status {
    pub(crate) installed: bool,
    pub(crate) active: bool,
}

/// Runs a program quietly and reports whether it exited successfully.
pub(crate) fn exec(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Returns true when the current process has the rights to install the service.
#[cfg(unix)]
pub(crate) fn is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == "0")
}

/// Returns true when the current process runs as administrator.
#[cfg(windows)]
pub(crate) fn is_root() -> bool {
    crate::elevate::is_elevated()
}

/// Path of the installed binary.
pub(crate) fn binary_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        PathBuf::from("/usr/local/bin/chai")
    }
    #[cfg(target_os = "linux")]
    {
        PathBuf::from("/usr/local/bin/chai")
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        crate::config::system_config_dir().join("chai.exe")
    }
}

pub(crate) use crate::cli_copy::{clear_cli_source, record_cli_source, sync_user_binary};

/// Path of the log file written by the service.
pub(crate) fn log_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        PathBuf::from("/usr/local/var/log/chai.log")
    }
    #[cfg(target_os = "linux")]
    {
        PathBuf::from("/var/log/chai.log")
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        crate::config::system_data_dir().join("chai.log")
    }
}

/// Version reported by the installed service binary, if any.
pub(crate) fn binary_version() -> Option<String> {
    let path = binary_path();
    if !path.exists() {
        return None;
    }
    let output = Command::new(&path)
        .arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    text.strip_prefix("chai ").map(str::to_owned)
}

/// Returns true when the platform has a service manager chai can drive.
pub(crate) fn supported() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
}

#[cfg(target_os = "macos")]
fn unit_path() -> PathBuf {
    PathBuf::from("/Library/LaunchDaemons/dev.chai.daemon.plist")
}

#[cfg(target_os = "linux")]
fn unit_path() -> PathBuf {
    PathBuf::from("/etc/systemd/system/chai.service")
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn unit_path() -> PathBuf {
    crate::config::system_config_dir().join("chai-task.txt")
}

/// Returns true when the service definition is present on disk.
pub(crate) fn is_installed() -> bool {
    #[cfg(windows)]
    {
        // The task runs as SYSTEM, so a normal user is denied `schtasks /Query`;
        // the unit file that `chai install` writes is world-readable.
        unit_path().exists() || exec("schtasks", &["/Query", "/TN", "chai"])
    }
    #[cfg(not(windows))]
    {
        unit_path().exists()
    }
}

/// Returns true when the service manager reports the service as running.
pub(crate) fn is_active() -> bool {
    #[cfg(target_os = "macos")]
    {
        // `launchctl print` succeeds for a loaded but waiting/crashed job too;
        // only `state = running` means the proxy and resolver are actually up.
        Command::new("launchctl")
            .args(["print", "system/dev.chai.daemon"])
            .output()
            .is_ok_and(|output| {
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout)
                        .lines()
                        .any(|line| line.trim() == "state = running")
            })
    }
    #[cfg(target_os = "linux")]
    {
        exec("systemctl", &["is-active", "--quiet", "chai"])
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        // The task state is localized and needs administrator rights, so ask the
        // proxy socket instead: it only listens while the daemon serves.
        is_installed() && proxy_listening(system_proxy_port())
    }
}

/// The port the installed service reads from the system config.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn system_proxy_port() -> u16 {
    std::fs::read_to_string(crate::config::system_config_path()).map_or_else(
        |_| crate::config::Config::load().proxy_port,
        |text| crate::config::Config::parse(&text).proxy_port,
    )
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn proxy_listening(port: u16) -> bool {
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok()
}

/// Reads the current state without changing anything.
pub(crate) fn status() -> Status {
    Status {
        installed: is_installed(),
        active: is_active(),
    }
}

/// Writes the platform unit that starts `chai service run` at boot.
pub(crate) fn write_unit(binary: &Path) -> Result<(), String> {
    let unit = unit_path();
    if let Some(parent) = unit.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    if let Some(parent) = log_path().parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&unit, unit_text(binary))
        .map_err(|error| format!("cannot write {}: {error}", unit.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&unit, std::fs::Permissions::from_mode(0o644));
    }
    Ok(())
}

/// Removes the platform unit, if any.
pub(crate) fn remove_unit() -> Result<(), String> {
    let unit = unit_path();
    if unit.exists() {
        std::fs::remove_file(&unit)
            .map_err(|error| format!("cannot remove {}: {error}", unit.display()))?;
    }
    #[cfg(target_os = "linux")]
    {
        let _ = exec("systemctl", &["daemon-reload"]);
    }
    Ok(())
}

/// Loads the unit and starts the service now and at every boot.
pub(crate) fn load() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let _ = exec("launchctl", &["bootout", "system/dev.chai.daemon"]);
        macos::wait_until_unloaded();
        macos::bootstrap()
    }
    #[cfg(target_os = "linux")]
    {
        let _ = exec("systemctl", &["daemon-reload"]);
        if exec("systemctl", &["enable", "--now", "chai"]) {
            return Ok(());
        }
        Err("systemctl enable failed; run `chai service status`".to_owned())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let binary = binary_path();
        let command = format!("\"{}\" service run --system", binary.display());
        let target = unit_path();
        std::fs::write(
            &target,
            format!(
                "chai background task\nbinary: {}\ncommand: {command}\n",
                binary.display()
            ),
        )
        .map_err(|error| format!("cannot write {}: {error}", target.display()))?;
        #[cfg(windows)]
        crate::task::install(&binary)?;
        #[cfg(not(windows))]
        if !exec(
            "schtasks",
            &[
                "/Create", "/TN", "chai", "/TR", &command, "/SC", "ONSTART", "/RU", "SYSTEM",
                "/RL", "HIGHEST", "/F",
            ],
        ) {
            return Err(
                "schtasks failed; check that the Task Scheduler service is running".to_owned(),
            );
        }
        let _ = exec("schtasks", &["/Run", "/TN", "chai"]);
        Ok(())
    }
}

/// Restarts the installed job; a running service is replaced by the new binary.
pub(crate) fn restart_job() -> Result<(), String> {
    #[cfg(windows)]
    {
        crate::task::restart()
    }
    #[cfg(not(windows))]
    {
        let ok = {
            #[cfg(target_os = "macos")]
            {
                exec("launchctl", &["kickstart", "-k", "system/dev.chai.daemon"])
            }
            #[cfg(target_os = "linux")]
            {
                exec("systemctl", &["restart", "chai"])
            }
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            {
                exec("schtasks", &["/End", "/TN", "chai"])
                    && exec("schtasks", &["/Run", "/TN", "chai"])
            }
        };
        if ok {
            Ok(())
        } else {
            Err("could not restart the service".to_owned())
        }
    }
}

/// Rewrites the platform job so an update picks up the current settings.
pub(crate) fn refresh_tasks(style: &crate::ui::Style) {
    #[cfg(windows)]
    if let Err(error) = crate::task::install(&binary_path()) {
        style.warn("service", &error);
    }
    #[cfg(not(windows))]
    let _ = style;
}

/// Removes the previous binary left behind by a Windows update.
pub(crate) fn cleanup_old_binary() {
    let old = binary_path().with_extension("old");
    let _ = std::fs::remove_file(old);
}

/// Waits until the service manager reports the service as stopped.
///
/// launchd unregisters a job asynchronously and can take several seconds on a
/// loaded machine, so the window is 15 seconds rather than a brief check.
pub(crate) fn wait_until_inactive() {
    for _ in 0..50 {
        if !is_active() {
            return;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Stops the service, waits until the job is gone and starts it again.
///
/// Calling `start()` right after `stop()` races launchd's asynchronous
/// unload and can leave the service down, which breaks the proxy and the
/// resolver rules left behind.
pub(crate) fn restart() -> Result<(), String> {
    stop()?;
    wait_until_inactive();
    start()
}

/// Stops the service until it is started again.
pub(crate) fn stop() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let removed = exec("launchctl", &["bootout", "system/dev.chai.daemon"]);
        if macos::wait_until_unloaded() {
            Ok(())
        } else if removed {
            Err("launchd still holds the service job; retry the command".to_owned())
        } else {
            Err("launchctl bootout failed".to_owned())
        }
    }
    #[cfg(target_os = "linux")]
    {
        if exec("systemctl", &["stop", "chai"]) {
            Ok(())
        } else {
            Err("systemctl stop failed".to_owned())
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        if exec("schtasks", &["/End", "/TN", "chai"]) {
            Ok(())
        } else {
            Err("schtasks /End failed".to_owned())
        }
    }
}

/// Starts an installed service without rewriting the unit.
pub(crate) fn start() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::bootstrap()
    }
    #[cfg(target_os = "linux")]
    {
        if exec("systemctl", &["start", "chai"]) {
            Ok(())
        } else {
            Err("systemctl start failed".to_owned())
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        if exec("schtasks", &["/Run", "/TN", "chai"]) {
            Ok(())
        } else {
            Err("schtasks /Run failed".to_owned())
        }
    }
}

/// Disables the service so it no longer starts at boot.
pub(crate) fn unload() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let _ = exec("launchctl", &["bootout", "system/dev.chai.daemon"]);
        if macos::wait_until_unloaded() {
            Ok(())
        } else {
            Err("launchd still holds the service job; retry uninstall".to_owned())
        }
    }
    #[cfg(target_os = "linux")]
    {
        let _ = exec("systemctl", &["disable", "--now", "chai"]);
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = exec("schtasks", &["/End", "/TN", "chai"]);
        let _ = exec("schtasks", &["/Delete", "/TN", "chai", "/F"]);
        #[cfg(windows)]
        crate::task::remove();
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn unit_text(binary: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>dev.chai.daemon</string>
  <key>ProgramArguments</key>
  <array>
    <string>{binary}</string>
    <string>service</string>
    <string>run</string>
    <string>--system</string>
  </array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>CHAI_SYSTEM</key>
    <string>1</string>
  </dict>
  <key>RunAtLoad</key>
  <true/>
  <key>SoftResourceLimits</key>
  <dict>
    <key>NumberOfFiles</key>
    <integer>8192</integer>
  </dict>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
  <key>ThrottleInterval</key>
  <integer>10</integer>
  <key>StandardOutPath</key>
  <string>{log}</string>
  <key>StandardErrorPath</key>
  <string>{log}</string>
</dict>
</plist>
"#,
        binary = binary.display(),
        log = log_path().display()
    )
}

#[cfg(target_os = "linux")]
fn unit_text(binary: &Path) -> String {
    format!(
        r"[Unit]
Description=chai relay for Antigravity and AI websites
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
Environment=CHAI_SYSTEM=1
ExecStart={} service run --system
Restart=on-failure
RestartSec=5
LimitNOFILE=8192

[Install]
WantedBy=multi-user.target
",
        binary.display()
    )
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn unit_text(binary: &Path) -> String {
    format!(
        "chai scheduled task\nbinary: {}\ncommand: {} service run --system\n",
        binary.display(),
        binary.display()
    )
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
