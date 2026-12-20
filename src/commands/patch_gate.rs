//! `chai patch` rows and actions for the IDE main-process tier gate.

use crate::idepatch;
use crate::ui::Style;

/// Patches every IDE script and archive gate. Returns false on a real failure.
pub(super) fn apply(style: &Style, confirm: bool) -> bool {
    let targets = idepatch::targets();
    if targets.is_empty() {
        style.info("ide gate", "no Antigravity IDE script found");
        return true;
    }
    let mut ok = true;
    for target in &targets {
        style.info(
            "ide gate",
            &format!(
                "{} · {:.0} MB · checking",
                target.path.display(),
                target.size as f64 / 1_000_000.0
            ),
        );
        match idepatch::state(&target.path) {
            Ok(idepatch::State::Patched) => {
                style.info(
                    "ide gate",
                    &format!("{} is already patched", target.path.display()),
                );
            }
            Ok(idepatch::State::Stock | idepatch::State::Partial) => {
                if idepatch::owner_running(&target.path)
                    && !crate::prompt::confirm(
                        style,
                        "Antigravity is running; close it and continue patching?",
                        confirm,
                    )
                {
                    style.warn(
                        "ide gate",
                        &format!(
                            "{} left untouched: Antigravity is running",
                            target.path.display()
                        ),
                    );
                    ok = false;
                    continue;
                }
                match crate::ui::spin(style, "patching the IDE gate", || {
                    idepatch::apply_stopping(target)
                }) {
                    Ok(applied) => {
                        style.ok(
                            "ide gate",
                            &format!(
                                "{} {} patched · {} occurrences · {}",
                                applied.path.display(),
                                idepatch::label(&applied.version),
                                applied.occurrences,
                                applied.backup.display()
                            ),
                        );
                    }
                    Err(error) => {
                        if matches!(idepatch::state(&target.path), Ok(idepatch::State::Patched)) {
                            style.info(
                                "ide gate",
                                &format!("{} is already patched", target.path.display()),
                            );
                        } else {
                            style.warn("ide gate", &error);
                            ok = false;
                        }
                    }
                }
            }
            Ok(idepatch::State::Unsupported) => {
                style.warn(
                    "ide gate",
                    &format!(
                        "{} has no verified tier gate - left untouched",
                        target.path.display()
                    ),
                );
            }
            Err(error) => {
                style.warn("ide gate", &error);
                ok = false;
            }
        }
    }
    ok
}

/// Prints every discovered IDE script or archive and its state.
pub(super) fn status(style: &Style) {
    let gates = idepatch::targets();
    if gates.is_empty() {
        style.info("ide gate", "no Antigravity IDE tier gate found");
    }
    for target in &gates {
        style.info(
            "ide gate",
            &format!(
                "{} · {:.0} MB · {} · {}",
                idepatch::label(&target.version),
                target.size as f64 / 1_000_000.0,
                target.path.display(),
                state_label(&target.path)
            ),
        );
    }
    for backup in idepatch::backups() {
        style.info(
            "ide gate backup",
            &format!(
                "{} · {}",
                backup.path.display(),
                idepatch::label(&backup.version)
            ),
        );
    }
}

fn state_label(path: &std::path::Path) -> &'static str {
    match idepatch::state(path) {
        Ok(idepatch::State::Stock) => "stock · `chai patch apply` replaces the tier flag",
        Ok(idepatch::State::Partial) => "partially patched · `chai patch apply` finishes it",
        Ok(idepatch::State::Patched) => "patched",
        Ok(idepatch::State::Unsupported) => "no verified tier gate · left untouched",
        Err(_) => "unreadable",
    }
}

/// Backs up every stock IDE script or archive. Returns true on failure.
pub(super) fn backup(style: &Style) -> bool {
    let mut failed = false;
    for target in idepatch::targets() {
        match idepatch::backup(&target) {
            Ok(path) => style.ok("ide gate backup", &path.display().to_string()),
            Err(error) => {
                style.warn("ide gate backup", &error);
                failed = true;
            }
        }
    }
    failed
}

/// What `chai patch restore` can put back for the IDE gate.
pub(super) fn restore_plan() -> Vec<idepatch::Backup> {
    idepatch::restore_plan()
}

/// Lists the IDE gate backups a confirmed restore would write.
pub(super) fn print_plan(style: &Style, backups: &[idepatch::Backup]) {
    for backup in backups {
        style.info("ide gate", &backup.source.display().to_string());
    }
}

/// Restores every planned IDE script or archive. Returns true on failure.
pub(super) fn restore(style: &Style, backups: &[idepatch::Backup]) -> bool {
    let mut failed = false;
    for backup in backups {
        match idepatch::restore(backup) {
            Ok(()) => style.ok("ide gate", &format!("{} restored", backup.source.display())),
            Err(message) => {
                style.warn("ide gate", &message);
                failed = true;
            }
        }
    }
    failed
}
