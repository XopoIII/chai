//! Applying relay changes: write the effective config and restart the service.

use std::path::Path;
use std::process::ExitCode;

use crate::cli::Args;
use crate::config::Config;
use crate::ui::Style;

use super::parse_relay;
/// One edit of the `relay` line, applied atomically by [`apply_change`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Change {
    Add(String),
    Remove(String),
    Replace { old: String, new: String },
}

impl Change {
    pub(super) fn summary(&self) -> String {
        match self {
            Change::Add(address) => format!("{address} added"),
            Change::Remove(address) => format!("{address} removed"),
            Change::Replace { old, new } => format!("{old} replaced with {new}"),
        }
    }

    pub(super) fn new_address(&self) -> Option<&str> {
        match self {
            Change::Add(address) | Change::Replace { new: address, .. } => Some(address),
            Change::Remove(_) => None,
        }
    }
}

/// Applies one change to the effective config and restarts the service.
///
/// With an installed service a non-root caller elevates once for both the
/// write and the restart. The elevated copy calls the hidden `apply` action.
pub(super) fn apply_change(style: &Style, change: &Change) -> Result<(), String> {
    if crate::service::is_installed() && !crate::service::is_root() {
        return elevate_change(style, change);
    }
    apply_local(style, change)
}

/// Writes the config and restarts the installed service in the current process.
fn apply_local(style: &Style, change: &Change) -> Result<(), String> {
    let installed = crate::service::is_installed();
    let target = if installed {
        crate::config::system_config_path()
    } else {
        crate::config::config_path()
    };
    if let Err(error) = apply_change_at(&target, change) {
        style.err("relay", &error);
        return Err(error);
    }
    if let Some(address) = change.new_address() {
        crate::quarantine::clear_relay(address);
    }
    style.ok(
        "relay",
        &format!("{} · {}", change.summary(), target.display()),
    );
    if installed {
        match crate::service::restart() {
            Ok(()) => style.ok("service", "restarted"),
            Err(error) => {
                style.err(
                    "service",
                    &format!("relay saved, but the service did not restart: {error}"),
                );
                return Err(error);
            }
        }
    }
    Ok(())
}

/// Changes the `relay` line of one config file, keeping every other line.
fn apply_change_at(path: &Path, change: &Change) -> Result<(), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    let mut relays = Config::parse(&text).relays;
    match change {
        Change::Add(address) => {
            if !relays.iter().any(|known| known == address) {
                relays.push(address.clone());
            }
        }
        Change::Remove(address) => relays.retain(|known| known != address),
        Change::Replace { old, new } => {
            if let Some(index) = relays.iter().position(|known| known == old) {
                relays[index].clone_from(new);
            }
            let mut seen: Vec<String> = Vec::new();
            relays.retain(|relay| {
                if seen.iter().any(|known| known == relay) {
                    false
                } else {
                    seen.push(relay.clone());
                    true
                }
            });
        }
    }
    crate::config::set_relays(path, &relays)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

/// Handles the hidden elevated `chai relay apply` action.
pub(super) fn apply_command(style: &Style, args: &Args) -> ExitCode {
    let Some(change) = change_from_args(args) else {
        style.err(
            "relay",
            "apply needs add/remove <ip> or replace <old> <new>",
        );
        return ExitCode::from(2);
    };
    if args.elevated {
        if !crate::service::is_root() {
            style.err("admin", "elevation did not take effect");
            return ExitCode::from(1);
        }
        return local_result(style, &change);
    }
    if let Some(address) = change.new_address() {
        crate::quarantine::clear_relay(address);
    }
    local_result(style, &change)
}

fn local_result(style: &Style, change: &Change) -> ExitCode {
    match apply_change(style, change) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(1),
    }
}

/// Reads the change passed to the hidden `apply` action.
fn change_from_args(args: &Args) -> Option<Change> {
    let mut values = args.passthrough.iter();
    let verb = values.next()?.as_str();
    let change = match verb {
        "add" => Change::Add(parse_relay(values.next()?)?),
        "remove" => Change::Remove(parse_relay(values.next()?)?),
        "replace" => Change::Replace {
            old: parse_relay(values.next()?)?,
            new: parse_relay(values.next()?)?,
        },
        _ => return None,
    };
    Some(change)
}

/// Arguments for the elevated copy, shared by sudo and UAC.
fn elevated_args(change: &Change) -> Vec<String> {
    let mut args: Vec<String> = ["relay", "apply", "--elevated", "--system"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    match change {
        Change::Add(address) => {
            args.push("add".to_owned());
            args.push(address.clone());
        }
        Change::Remove(address) => {
            args.push("remove".to_owned());
            args.push(address.clone());
        }
        Change::Replace { old, new } => {
            args.push("replace".to_owned());
            args.push(old.clone());
            args.push(new.clone());
        }
    }
    args
}

#[cfg(not(windows))]
fn elevate_change(style: &Style, change: &Change) -> Result<(), String> {
    let Ok(executable) = std::env::current_exe() else {
        let message = "cannot resolve the current executable".to_owned();
        style.err("sudo", &message);
        return Err(message);
    };
    style.info(
        "sudo",
        "administrator rights are needed to change the relay and restart the service",
    );
    let mut command = std::process::Command::new("sudo");
    command
        .arg("--")
        .arg(executable)
        .args(elevated_args(change));
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err("the relay change was not applied".to_owned()),
        Err(error) => {
            let message = format!("sudo: {error}");
            style.err("sudo", &error.to_string());
            Err(message)
        }
    }
}

#[cfg(windows)]
fn elevate_change(style: &Style, change: &Change) -> Result<(), String> {
    let args = elevated_args(change);
    let code = crate::elevate::relaunch(style, &args);
    if code == ExitCode::SUCCESS {
        Ok(())
    } else {
        Err("the relay change was not applied".to_owned())
    }
}
#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn temporary_config() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "chai-relay-change-{}-{id}.conf",
            std::process::id()
        ))
    }

    #[test]
    fn changes_keep_order_and_every_other_line() {
        let path = temporary_config();
        std::fs::write(
            &path,
            "relay = 1.1.1.1, 2.2.2.2\nhosts = a.example\ntimeout = 9\n",
        )
        .unwrap();
        apply_change_at(&path, &Change::Add("3.3.3.3".to_owned())).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("relay = 1.1.1.1, 2.2.2.2, 3.3.3.3"));
        assert!(text.contains("hosts = a.example"));
        assert!(text.contains("timeout = 9"));

        apply_change_at(
            &path,
            &Change::Replace {
                old: "2.2.2.2".to_owned(),
                new: "4.4.4.4".to_owned(),
            },
        )
        .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("relay = 1.1.1.1, 4.4.4.4, 3.3.3.3"));

        apply_change_at(&path, &Change::Remove("1.1.1.1".to_owned())).unwrap();
        apply_change_at(&path, &Change::Remove("3.3.3.3".to_owned())).unwrap();
        apply_change_at(&path, &Change::Remove("4.4.4.4".to_owned())).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("relay ="));
        assert!(text.contains("hosts = a.example"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn changes_accept_a_config_without_a_relay_line() {
        let path = temporary_config();
        std::fs::write(&path, "hosts = a.example\n").unwrap();
        apply_change_at(&path, &Change::Add("5.5.5.5".to_owned())).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("relay = 5.5.5.5"));
        assert!(text.contains("hosts = a.example"));
        let _ = std::fs::remove_file(&path);
    }
}
