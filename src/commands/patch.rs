//! `chai patch`: inspect, back up and restore the `agy` binary.

use std::process::ExitCode;

use crate::patch;
use crate::ui::Style;

/// Runs the patch subcommand for the requested action.
pub(crate) fn run(style: &Style, action: Option<&str>, confirm: bool) -> ExitCode {
    match action.unwrap_or("status") {
        "status" => status(style),
        "backup" => backup(style),
        "restore" => restore(style, confirm),
        "apply" => match patch::apply() {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                style.err("patch", &message);
                ExitCode::from(1)
            }
        },
        other => {
            style.err("patch", &format!("unknown action: {other}"));
            style.hint("use status, backup, restore or apply");
            ExitCode::from(2)
        }
    }
}

fn status(style: &Style) -> ExitCode {
    match patch::status() {
        Ok(status) => {
            style.ok(
                "agy",
                &format!(
                    "v{} · {:.0} MB · {}",
                    status.version,
                    status.size as f64 / 1_000_000.0,
                    status.path.display()
                ),
            );
            style.info("sha256", status.hash.as_deref().unwrap_or("unavailable"));
            if status.backups.is_empty() {
                style.info("backups", "none");
            } else {
                for backup in &status.backups {
                    let marker = if Some(&backup.hash) == status.hash.as_ref() {
                        "matches current"
                    } else {
                        "differs from current"
                    };
                    style.info(
                        "backup",
                        &format!(
                            "{} · v{} · {}",
                            backup.path.display(),
                            backup.version,
                            marker
                        ),
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Err(message) => {
            style.err("agy", &message);
            ExitCode::from(1)
        }
    }
}

fn backup(style: &Style) -> ExitCode {
    match patch::backup() {
        Ok(backup) => {
            style.ok("backup", &backup.path.display().to_string());
            style.info("version", &backup.version);
            style.info("sha256", &backup.hash);
            ExitCode::SUCCESS
        }
        Err(message) => {
            style.err("backup", &message);
            ExitCode::from(1)
        }
    }
}

fn restore(style: &Style, confirm: bool) -> ExitCode {
    let backups = patch::backups();
    let Some(backup) = backups.last() else {
        style.err("restore", "no backup found; run `chai patch backup` first");
        return ExitCode::from(1);
    };
    if !confirm {
        style.warn("restore", "this overwrites the current agy binary");
        style.info("backup", &backup.path.display().to_string());
        style.hint("close agy, then re-run with --yes to restore");
        return ExitCode::from(1);
    }
    match patch::restore(backup) {
        Ok(()) => {
            style.ok("restore", "agy restored from backup");
            ExitCode::SUCCESS
        }
        Err(message) => {
            style.err("restore", &message);
            ExitCode::from(1)
        }
    }
}
