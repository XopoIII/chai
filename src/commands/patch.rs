//! `chai patch`: inspect, back up and restore every eligibility gate.
//!
//! Two kinds of binary carry one: the `agy` CLI and the Antigravity language
//! server used by the app and the IDE. `apply` walks every copy found on the
//! machine, patches the ones with a verified signature and says what it did;
//! one unknown build never stops the others.

use std::process::ExitCode;

use super::patch_gate;
use crate::lspatch;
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

/// Patches every copy found: the CLI first, then the language server, then the
/// IDE gate. The order matters on macOS: the IDE gate or the language server
/// may be the last resource changed inside the bundle, and each write re-signs
/// the enclosing `.app`; the language server must never be rewritten after the
/// final bundle signing.
fn apply(style: &Style, confirm: bool) -> ExitCode {
    let mut failed = false;
    let installs = crate::provider::installed();
    if installs.is_empty() {
        style.info("agy", "no CLI installation found");
    }
    for agy in &installs {
        match patch::state_at(&agy.path) {
            Ok(patch::State::Patched) => {
                style.info(
                    "agy",
                    &format!(
                        "v{} at {} is already patched",
                        agy.version,
                        agy.path.display()
                    ),
                );
            }
            Ok(patch::State::Stock | patch::State::Partial) => match patch::apply_at(agy) {
                Ok(applied) => {
                    let backup = applied.backup.as_ref().map_or_else(
                        || "no stock backup found".to_owned(),
                        |path| path.display().to_string(),
                    );
                    style.ok(
                        "agy",
                        &format!(
                            "v{} patched · {} signature · {backup}",
                            applied.version, applied.signature
                        ),
                    );
                }
                Err(error) => {
                    if matches!(patch::state_at(&agy.path), Ok(patch::State::Patched)) {
                        style.ok(
                            "agy",
                            &format!(
                                "v{} at {} is already patched",
                                agy.version,
                                agy.path.display()
                            ),
                        );
                    } else {
                        style.warn("agy", &error);
                        failed = true;
                    }
                }
            },
            Ok(patch::State::Unsupported) => {
                style.warn(
                    "agy",
                    &format!(
                        "no verified signature for v{} at {} - left untouched",
                        agy.version,
                        agy.path.display()
                    ),
                );
            }
            Err(error) => {
                style.warn("agy", &error);
                failed = true;
            }
        }
    }
    failed |= !patch_servers(style);
    failed |= !patch_gate::apply(style, confirm);
    let (kind, label, detail) = crate::commands::steps::telemetry_row();
    match kind {
        'o' => style.ok(&label, &detail),
        'i' => style.info(&label, &detail),
        _ => style.warn(&label, &detail),
    }
    if failed {
        ExitCode::from(1)
    } else {
        style.hint("close and reopen Antigravity; `chai patch restore` reverts everything");
        ExitCode::SUCCESS
    }
}

/// Patches every language server copy. Returns false when a real write failed.
fn patch_servers(style: &Style) -> bool {
    let targets = lspatch::targets();
    if targets.is_empty() {
        style.info(
            "ide",
            "no Antigravity language server or extension backend found",
        );
        return true;
    }
    let mut ok = true;
    for target in &targets {
        style.info(
            "ide",
            &format!(
                "{} · {:.0} MB · checking",
                target.path.display(),
                target.size as f64 / 1_000_000.0
            ),
        );
        match lspatch::state(&target.path) {
            Ok(lspatch::State::Patched) => {
                style.info(
                    "ide",
                    &format!("{} is already patched", target.path.display()),
                );
            }
            Ok(lspatch::State::Stock | lspatch::State::Partial) => {
                match crate::ui::spin(style, "patching the language server", || {
                    lspatch::apply(target)
                }) {
                    Ok(applied) => {
                        style.ok(
                            "ide",
                            &format!(
                                "{} {} patched · {} occurrences · {}",
                                applied.path.display(),
                                lspatch::label(&applied.version),
                                applied.occurrences,
                                applied.backup.display()
                            ),
                        );
                    }
                    Err(error) => {
                        if matches!(lspatch::state(&target.path), Ok(lspatch::State::Patched)) {
                            style.ok(
                                "ide",
                                &format!("{} is already patched", target.path.display()),
                            );
                        } else {
                            style.warn("ide", &error);
                            ok = false;
                        }
                    }
                }
            }
            Ok(lspatch::State::Unsupported) => {
                style.warn(
                    "ide",
                    &format!(
                        "{} has no verified literal - left untouched",
                        target.path.display()
                    ),
                );
            }
            Err(error) => {
                style.warn("ide", &error);
                ok = false;
            }
        }
    }
    ok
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
                        "stock · `chai patch apply` removes the location gate",
                    );
                }
                Ok(patch::State::Partial) => {
                    style.warn(
                        "state",
                        "partially patched · a newer gate is still stock; \
                         `chai patch apply` patches the rest",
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
                            "{} · {} · {}",
                            backup.path.display(),
                            backup_version(&backup.version),
                            marker
                        ),
                    );
                }
            }
        }
        Err(message) => {
            style.err("agy", &message);
        }
    }
    let targets = lspatch::targets();
    if targets.is_empty() {
        style.info(
            "ide",
            "no Antigravity language server or extension backend found",
        );
    }
    for target in &targets {
        let state = ide_state_label(&target.path);
        style.info(
            "ide",
            &format!(
                "{} · {:.0} MB · {} · {state}",
                lspatch::label(&target.version),
                target.size as f64 / 1_000_000.0,
                target.path.display()
            ),
        );
    }
    let backups = lspatch::backups();
    if !backups.is_empty() {
        for backup in backups {
            style.info(
                "ide backup",
                &format!(
                    "{} · {}",
                    backup.path.display(),
                    lspatch::label(&backup.version)
                ),
            );
        }
    }
    patch_gate::status(style);
    ExitCode::SUCCESS
}

/// A backup's version label; the service patches without executing the build.
fn backup_version(version: &str) -> String {
    if version.is_empty() || version == "unknown" {
        "version unknown".to_owned()
    } else {
        format!("v{version}")
    }
}

/// One-word state of a language server copy for `chai patch status`.
fn ide_state_label(path: &std::path::Path) -> &'static str {
    match lspatch::state(path) {
        Ok(lspatch::State::Stock) => "stock · `chai patch apply` renames the field",
        Ok(lspatch::State::Partial) => "partially patched · `chai patch apply` renames the rest",
        Ok(lspatch::State::Patched) => "patched",
        Ok(lspatch::State::Unsupported) => "no verified literal · left untouched",
        Err(_) => "unreadable",
    }
}

fn backup(style: &Style) -> ExitCode {
    let mut failed = false;
    match patch::backup() {
        Ok(backup) => {
            style.ok("backup", &backup.path.display().to_string());
            style.info("version", &backup.version);
            style.info("sha256", &backup.hash);
        }
        Err(message) => {
            style.err("backup", &message);
            failed = true;
        }
    }
    for target in lspatch::targets() {
        match lspatch::backup(&target) {
            Ok(path) => style.ok("ide backup", &path.display().to_string()),
            Err(error) => {
                style.warn("ide backup", &error);
                failed = true;
            }
        }
    }
    if patch_gate::backup(style) {
        failed = true;
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn restore(style: &Style, confirm: bool) -> ExitCode {
    let agy = patch::stock_backup();
    let plan = lspatch::restore_plan();
    let gate_backups = patch_gate::restore_plan();
    if agy.is_none()
        && plan.backups.is_empty()
        && plan.inverse.is_empty()
        && gate_backups.is_empty()
    {
        style.err("restore", "nothing patched or no stock backup found");
        return ExitCode::from(1);
    }
    if !confirm {
        style.warn(
            "restore",
            "this overwrites the patched binaries and scripts",
        );
        if let Some(backup) = &agy {
            style.info("agy", &backup.path.display().to_string());
        }
        for backup in &plan.backups {
            style.info("ide", &backup.path.display().to_string());
        }
        for target in &plan.inverse {
            style.info(
                "ide",
                &format!("{} (inverse rename)", target.path.display()),
            );
        }
        patch_gate::print_plan(style, &gate_backups);
        style.hint("close the apps, then re-run with --yes to restore");
        return ExitCode::from(1);
    }
    let mut failed = false;
    if let Some(backup) = agy {
        match patch::restore(&backup) {
            Ok(()) => style.ok("agy", "restored from backup"),
            Err(message) => {
                style.warn("agy", &message);
                failed = true;
            }
        }
    }
    for backup in &plan.backups {
        match lspatch::restore(backup) {
            Ok(()) => style.ok("ide", &format!("{} restored", backup.source.display())),
            Err(message) => {
                style.warn("ide", &message);
                failed = true;
            }
        }
    }
    // A copy whose backup is gone still has an exact inverse: the rename was
    // same-length, so the bytes can be put back without any stored copy.
    for target in &plan.inverse {
        match lspatch::restore_in_place(&target.path) {
            Ok(()) => style.ok(
                "ide",
                &format!("{} restored by inverse rename", target.path.display()),
            ),
            Err(message) => {
                style.warn("ide", &message);
                failed = true;
            }
        }
    }
    if patch_gate::restore(style, &gate_backups) {
        failed = true;
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
