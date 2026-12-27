//! `chai wsl`: proxy integration inside WSL2 distributions.

use std::process::ExitCode;

use crate::ui::Style;
use crate::wsl;

/// Installs or removes the block inside every running distribution; `all` also
/// touches stopped ones, which starts them.
pub(crate) fn run(style: &Style, action: Option<&str>, all: bool) -> ExitCode {
    if !wsl::available() {
        style.info("wsl", "WSL integration is only available on Windows");
        return ExitCode::SUCCESS;
    }
    match action.unwrap_or("install") {
        "install" => report(style, wsl::install_with(style, all)),
        "remove" => report(style, wsl::remove_with(style, all)),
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
