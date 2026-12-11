//! `chipai wsl`: proxy integration inside WSL2 distributions.

use std::process::ExitCode;

use crate::ui::Style;
use crate::wsl;

/// Installs or removes the block inside every distribution.
pub(crate) fn run(style: &Style, action: Option<&str>) -> ExitCode {
    if !wsl::available() {
        style.info("wsl", "WSL integration is only available on Windows");
        return ExitCode::SUCCESS;
    }
    match action.unwrap_or("install") {
        "install" => report(style, wsl::install(style)),
        "remove" => report(style, wsl::remove(style)),
        other => {
            style.err("wsl", &format!("unknown action: {other}"));
            style.hint("use install or remove");
            ExitCode::from(2)
        }
    }
}

fn report(style: &Style, result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            style.err("wsl", &error);
            ExitCode::from(1)
        }
    }
}
