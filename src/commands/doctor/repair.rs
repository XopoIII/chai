//! Repair actions behind `chai doctor --fix`.
//!
//! Only what chai itself installed is touched: a stopped service, a stale WSL
//! block, the set-aside list, the last good config and the patches. Anything
//! that belongs to another tool stays a hint.

use crate::config::Config;
use crate::journal;
use crate::provider;
use crate::ui::Style;

/// Patches every stock `agy`, language server and IDE gate; returns true on a change.
///
/// An update replaces those files, so every copy found is patched again.
pub(super) fn repair_patches(style: &Style) -> bool {
    let agy = repair_agy(style);
    let servers = repair_servers(style);
    let gates = repair_gates(style);
    agy || servers || gates
}

fn repair_agy(style: &Style) -> bool {
    let mut fixed = false;
    for agy in provider::installed() {
        if !matches!(
            crate::patch::state_at(&agy.path),
            Ok(crate::patch::State::Stock | crate::patch::State::Partial)
        ) {
            continue;
        }
        match crate::patch::apply_at(&agy) {
            Ok(applied) => {
                let backup = applied.backup.as_ref().map_or_else(
                    || "no stock backup found".to_owned(),
                    |path| path.display().to_string(),
                );
                style.ok("agy", &format!("v{} patched · {backup}", applied.version));
                fixed = true;
            }
            Err(error) => {
                if matches!(
                    crate::patch::state_at(&agy.path),
                    Ok(crate::patch::State::Patched)
                ) {
                    style.ok("agy", &format!("v{} is already patched", agy.version));
                    fixed = true;
                } else {
                    style.warn("agy", &error);
                }
            }
        }
    }
    fixed
}

fn repair_servers(style: &Style) -> bool {
    let mut fixed = false;
    for target in crate::lspatch::targets() {
        if !matches!(
            crate::lspatch::state(&target.path),
            Ok(crate::lspatch::State::Stock | crate::lspatch::State::Partial)
        ) {
            continue;
        }
        match crate::lspatch::apply(&target) {
            Ok(applied) => {
                style.ok(
                    "ide",
                    &format!(
                        "{} patched · {} occurrences · {}",
                        crate::lspatch::label(&applied.version),
                        applied.occurrences,
                        applied.backup.display()
                    ),
                );
                fixed = true;
            }
            Err(error) => {
                if matches!(
                    crate::lspatch::state(&target.path),
                    Ok(crate::lspatch::State::Patched)
                ) {
                    style.ok(
                        "ide",
                        &format!("{} is already patched", target.path.display()),
                    );
                    fixed = true;
                } else {
                    style.warn("ide", &error);
                }
            }
        }
    }
    fixed
}

fn repair_gates(style: &Style) -> bool {
    let mut fixed = false;
    for target in crate::idepatch::targets() {
        if !matches!(
            crate::idepatch::state(&target.path),
            Ok(crate::idepatch::State::Stock | crate::idepatch::State::Partial)
        ) {
            continue;
        }
        match crate::idepatch::apply_stopping(&target) {
            Ok(applied) => {
                style.ok(
                    "ide gate",
                    &format!(
                        "{} patched · {} occurrences · {}",
                        crate::idepatch::label(&applied.version),
                        applied.occurrences,
                        applied.backup.display()
                    ),
                );
                fixed = true;
            }
            Err(error) => {
                if matches!(
                    crate::idepatch::state(&target.path),
                    Ok(crate::idepatch::State::Patched)
                ) {
                    style.ok(
                        "ide gate",
                        &format!("{} is already patched", target.path.display()),
                    );
                    fixed = true;
                } else {
                    style.warn("ide gate", &error);
                }
            }
        }
    }
    fixed
}

/// Repairs the states a user cannot fix by editing a file.
///
/// Only actions that restore what chai itself installed: restart a stopped
/// service, rebuild the WSL block, and clear the set-aside relay list. Anything
/// that touches other tools or deletes user data stays a hint.
pub(super) fn repair(style: &Style, config: &Config) {
    style.blank();
    style.section("REPAIRING");
    let mut fixed = false;

    let status = crate::service::status();
    let dns_dead = crate::web::applied_count() > 0 && {
        let host = config
            .hosts
            .first()
            .cloned()
            .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".to_owned());
        crate::dns::query(53, &host).is_none_or(|addresses| addresses.is_empty())
    };
    if status.installed && (!status.active || dns_dead) {
        match crate::service::restart_job() {
            Ok(()) => {
                style.ok("service", "restarted");
                fixed = true;
            }
            Err(error) => style.warn(
                "service",
                &format!("{error}; run `chai service restart` with administrator rights"),
            ),
        }
    }
    if status.installed && !status.active && crate::commands::update::previous_binary().is_some() {
        style.hint("if the service stopped after an update: `chai update --rollback`");
    }

    #[cfg(windows)]
    if crate::wsl::available() {
        let stale = crate::wsl::stale_blocks();
        if !stale.is_empty() {
            match crate::wsl::install(style) {
                Ok(()) => {
                    style.ok("wsl", "proxy block rewritten");
                    fixed = true;
                }
                Err(error) => style.warn("wsl", &error),
            }
        }
    }

    #[cfg(windows)]
    match crate::environment::clean_registry_proxies(config) {
        Ok(0) => {}
        Ok(count) => {
            style.ok(
                "registry proxy",
                &format!("{count} stale persistent proxy variable(s) removed"),
            );
            fixed = true;
        }
        Err(error) => style.warn("registry proxy", &error),
    }

    if !crate::quarantine::aside().is_empty() {
        crate::quarantine::clear();
        style.ok("relay", "set-aside addresses will be tried again");
        fixed = true;
    }

    // A readable config is chai's own file: tighten it without asking, because
    // the alternative is leaving a token visible to every local user.
    if crate::environment::config_permissions_open() {
        crate::config::restrict(&crate::config::config_path());
        style.ok("config", "permissions tightened to 0600");
        fixed = true;
    }

    // A config with no relay and no Smart DNS has no working path at all; that
    // is the one state where the last good configuration is strictly better.
    if config.relays.is_empty() && !config.smart_dns {
        match crate::snapshot::restore() {
            Ok(path) => {
                style.ok(
                    "config",
                    &format!("restored the last working config to {}", path.display()),
                );
                style.hint(
                    "the service reads its own copy; run `chai install` or copy the file there",
                );
                fixed = true;
            }
            Err(error) => style.warn("config", &error),
        }
    }

    let pinned = crate::foreign::pins(config).map_or(0, |pins| pins.names.len());
    let rules = crate::foreign::dns_check(config).is_some();
    if pinned > 0 || rules {
        crate::foreign::cleanup(style, pinned > 0, rules);
        fixed = true;
    }

    fixed |= repair_patches(style);
    let (kind, label, detail) = crate::commands::steps::telemetry_row();
    match kind {
        'o' => {
            style.ok(&label, &detail);
            fixed = true;
        }
        'i' => style.info(&label, &detail),
        _ => style.warn(&label, &detail),
    }

    if !fixed {
        style.info("repair", "nothing to repair");
    }
    if journal::is_dirty() {
        style.hint("an unfinished change is journaled; run `chai revert` to undo it");
    }
}
