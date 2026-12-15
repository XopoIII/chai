//! `chai service`: control the background relay and run it.

use std::process::ExitCode;

use crate::cli::Args;
use crate::commands::status;
use crate::service;
use crate::ui::Style;

/// Dispatches the service subcommands.
pub(crate) fn run(style: &Style, action: Option<&str>, args: &Args) -> ExitCode {
    match action.unwrap_or("status") {
        "status" => {
            status::show(style, args.verbose, args.json);
            ExitCode::SUCCESS
        }
        "start" => control(style, "start", service::start),
        "stop" => {
            let code = control(style, "stop", stop);
            if code == ExitCode::SUCCESS {
                style.warn(
                    "shell",
                    "this terminal still exports the chai proxy until reopened or `unset`; new terminals start direct",
                );
            }
            code
        }
        "restart" => control(style, "restart", restart),
        "restart-helper" => restart_helper(style),
        "run" => crate::daemon::run(style, args),
        other => {
            style.err("service", &format!("unknown action: {other}"));
            style.hint("use status, start, stop, restart or run");
            ExitCode::from(2)
        }
    }
}

fn stop() -> Result<(), String> {
    service::stop()?;
    if let Err(error) = crate::web::revert() {
        return Err(format!(
            "service stopped, but its resolver rules were not removed: {error}"
        ));
    }
    Ok(())
}

fn restart() -> Result<(), String> {
    service::restart()
}

/// Runs in the scheduled task that restarts the service.
///
/// It does not elevate: the task runs as SYSTEM, and a normal user who calls
/// the hidden action gets the permission error from the task manager.
#[cfg(windows)]
fn restart_helper(style: &Style) -> ExitCode {
    match crate::task::helper() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            style.warn("restart", &error);
            ExitCode::from(1)
        }
    }
}

#[cfg(not(windows))]
fn restart_helper(style: &Style) -> ExitCode {
    style.err("service", "restart-helper is used by the Windows task");
    ExitCode::from(2)
}

/// Runs a control action, escalating to root when the platform needs it.
fn control(style: &Style, verb: &str, action: fn() -> Result<(), String>) -> ExitCode {
    if !service::is_root() {
        return elevate(style, verb);
    }
    report(style, verb, action())
}

#[cfg(not(windows))]
fn elevate(style: &Style, verb: &str) -> ExitCode {
    let Ok(executable) = std::env::current_exe() else {
        style.err("sudo", "cannot resolve the current executable");
        return ExitCode::from(1);
    };
    style.info("sudo", "the service manager needs administrator rights");
    match std::process::Command::new("sudo")
        .arg("--")
        .arg(executable)
        .arg("service")
        .arg(verb)
        .status()
    {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(error) => {
            style.err("sudo", &error.to_string());
            ExitCode::from(1)
        }
    }
}

#[cfg(windows)]
fn elevate(style: &Style, verb: &str) -> ExitCode {
    crate::elevate::relaunch(style, &["service", verb])
}

fn report(style: &Style, verb: &str, result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => {
            style.ok("service", verb);
            ExitCode::SUCCESS
        }
        Err(error) => {
            style.err("service", &error);
            if !service::is_installed() {
                style.hint("install it first: sudo chai install");
            }
            ExitCode::from(1)
        }
    }
}
