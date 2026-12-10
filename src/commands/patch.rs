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
        "apply" => apply(style, confirm),
        other => {
            style.err("patch", &format!("unknown action: {other}"));
            style.hint("use status, backup, restore or apply");
            ExitCode::from(2)
        }
    }
}

fn apply(style: &Style, confirm: bool) -> ExitCode {
    if !confirm {
        style.warn("patch", "this changes the agy binary; a backup is kept");
        style.hint("close agy, then re-run with --yes, or use `chai patch restore` later");
        return ExitCode::from(1);
    }
    match patch::apply() {
        Ok(applied) => {
            style.ok(
                "patched",
                &format!("agy v{} · {} signature", applied.version, applied.signature),
            );
            style.ok("backup", &applied.backup.display().to_string());
            style.hint("start agy again; `chai patch restore --yes` reverts this");
            ExitCode::SUCCESS
        }
        Err(message) => {
            style.err("patch", &message);
            ExitCode::from(1)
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
            match patch::state() {
                Ok(patch::State::Stock) => {
                    style.info(
                        "state",
                        "stock · `chai patch apply --yes` removes the location gate",
                    );
                }
                Ok(patch::State::Patched) => {
                    style.info("state", "patched · `chai patch restore --yes` reverts it");
                }
                Ok(patch::State::Unsupported) => {
                    style.warn(
                        "state",
                        "no verified byte signature for this version; \
                         `chai update` may add one",
                    );
                }
                Err(message) => style.warn("state", &message),
            }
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
