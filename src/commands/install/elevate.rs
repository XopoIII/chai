//! Elevated copies of `chai install` and `chai uninstall`.

#[cfg(not(windows))]
use std::process::Command;
use std::process::ExitCode;

use crate::cli::Args;
use crate::commands::install::relay::RelaySetup;
use crate::ui::Style;

#[cfg(not(windows))]
pub(super) fn run(
    style: &Style,
    args: &Args,
    verb: &str,
    auto_update: Option<bool>,
    hosts_clean: bool,
    dns_clean: bool,
    setup: &RelaySetup,
) -> ExitCode {
    let Ok(executable) = std::env::current_exe() else {
        style.err("sudo", "cannot resolve the current executable");
        return ExitCode::from(1);
    };
    let mut command = Command::new("sudo");
    command.arg("--").arg(executable).arg(verb).arg("--yes");
    if args.force {
        command.arg("--force");
    }
    if args.verbose {
        command.arg("--verbose");
    }
    if hosts_clean {
        command.arg("--hosts-clean");
    }
    if dns_clean {
        command.arg("--dns-clean");
    }
    for arg in setup.forwarded_args() {
        command.arg(arg);
    }
    command.arg("--elevated");
    command.arg(auto_update_arg(auto_update));
    style.info("sudo", "requesting administrator rights");
    match command.status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(error) => {
            style.err("sudo", &error.to_string());
            ExitCode::from(1)
        }
    }
}

#[cfg(windows)]
pub(super) fn run(
    style: &Style,
    args: &Args,
    verb: &str,
    auto_update: Option<bool>,
    hosts_clean: bool,
    dns_clean: bool,
    setup: &RelaySetup,
) -> ExitCode {
    let mut forwarded = vec![verb.to_owned(), "--yes".to_owned()];
    if args.force {
        forwarded.push("--force".to_owned());
    }
    if args.verbose {
        forwarded.push("--verbose".to_owned());
    }
    if args.no_patch {
        forwarded.push("--no-patch".to_owned());
    }
    if hosts_clean {
        forwarded.push("--hosts-clean".to_owned());
    }
    if dns_clean {
        forwarded.push("--dns-clean".to_owned());
    }
    forwarded.extend(setup.forwarded_args());
    forwarded.push(auto_update_arg(auto_update).to_owned());
    crate::elevate::relaunch(style, &forwarded)
}

/// Hidden argument that carries the resolved update setting to the elevated copy.
fn auto_update_arg(auto_update: Option<bool>) -> &'static str {
    match auto_update {
        Some(true) => "--auto-update",
        Some(false) => "--no-auto-update",
        None => "--keep-auto-update",
    }
}
