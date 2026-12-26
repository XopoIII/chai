//! Original binary restore during `chai uninstall`.

use crate::ui::Style;

/// Puts the original `agy` back so no patched binary is orphaned.
pub(super) fn restore_agy(style: &Style) {
    if !matches!(
        crate::patch::state(),
        Ok(crate::patch::State::Patched | crate::patch::State::Partial)
    ) {
        return;
    }
    let Some(backup) = crate::patch::stock_backup() else {
        style.warn("patch", "agy is patched but no stock backup was found");
        return;
    };
    match crate::patch::restore(&backup) {
        Ok(()) => style.ok("patch", "agy restored to the original binary"),
        Err(error) => style.warn("patch", &error),
    }
}

/// Puts the original language servers back so no patched copy is orphaned.
pub(super) fn restore_servers(style: &Style) {
    let plan = crate::lspatch::restore_plan();
    for backup in &plan.backups {
        match crate::lspatch::restore(backup) {
            Ok(()) => style.ok(
                "patch",
                &format!("language server restored: {}", backup.source.display()),
            ),
            Err(error) => style.warn("patch", &error),
        }
    }
    for target in &plan.inverse {
        match crate::lspatch::restore_in_place(&target.path) {
            Ok(()) => style.ok(
                "patch",
                &format!("language server restored: {}", target.path.display()),
            ),
            Err(error) => style.warn("patch", &error),
        }
    }
}

/// Puts the original IDE scripts and archives back during uninstall.
pub(super) fn restore_gates(style: &Style) {
    for backup in crate::idepatch::restore_plan() {
        match crate::idepatch::restore(&backup) {
            Ok(()) => style.ok(
                "patch",
                &format!("IDE gate restored: {}", backup.source.display()),
            ),
            Err(error) => style.warn("patch", &error),
        }
    }
}

/// Restores the Codex configuration chai changed for telemetry off.
pub(super) fn restore_telemetry(style: &Style, home: &std::path::Path) {
    match crate::telemetry::restore_for_home(home) {
        Ok(message) if message.contains("restored") => style.ok("telemetry", &message),
        Ok(_) => {}
        Err(error) => style.warn("telemetry", &error),
    }
}
