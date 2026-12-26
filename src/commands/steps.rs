//! Installation steps and their result rows.

use std::path::Path;
use std::process::ExitCode;

use crate::cli::Args;
use crate::commands::install::copy_user_config;
use crate::commands::install::relay::{RelaySetup, apply_to, existing_summary};
use crate::config::Config;
use crate::service;
use crate::ui::Style;
use crate::web;

/// Prints rows with one shared label column.
pub(crate) fn show_rows(style: &Style, rows: &[(char, String, String)]) {
    let borrowed: Vec<(char, &str, &str)> = rows
        .iter()
        .map(|(kind, label, detail)| (*kind, label.as_str(), detail.as_str()))
        .collect();
    style.rows(crate::ui::LABEL, &borrowed);
}

/// Patches the CLI when a known signature matches; keeps a backup.
pub(crate) fn patch_row(style: &Style, args: &Args) -> (char, String, String) {
    if args.no_patch {
        return ('i', "patch".to_owned(), "skipped by --no-patch".to_owned());
    }
    let Ok(agy) = crate::provider::detect_agy() else {
        return (
            'i',
            "agy".to_owned(),
            "Antigravity CLI is not installed yet".to_owned(),
        );
    };
    match crate::patch::state() {
        Ok(crate::patch::State::Patched) => (
            'o',
            "patch".to_owned(),
            format!("agy v{} is already patched", agy.version),
        ),
        Ok(crate::patch::State::Stock | crate::patch::State::Partial) => {
            match crate::ui::spin(style, "patching agy", crate::patch::apply) {
                Ok(applied) => {
                    let detail = applied.backup.as_ref().map_or_else(
                        || format!("agy v{} patched", applied.version),
                        |path| {
                            format!(
                                "agy v{} patched · backup {}",
                                applied.version,
                                path.display()
                            )
                        },
                    );
                    ('o', "patch".to_owned(), detail)
                }
                Err(error) => {
                    if matches!(crate::patch::state(), Ok(crate::patch::State::Patched)) {
                        (
                            'o',
                            "patch".to_owned(),
                            format!("agy v{} is already patched", agy.version),
                        )
                    } else {
                        ('!', "patch".to_owned(), error)
                    }
                }
            }
        }
        Ok(crate::patch::State::Unsupported) => (
            '!',
            "patch".to_owned(),
            format!("no verified byte signature for agy v{}", agy.version),
        ),
        Err(error) => ('!', "patch".to_owned(), error),
    }
}

/// Patches the app's language server copies too: the account gate lives there.
pub(crate) fn patch_ide_row(style: &Style, args: &Args) -> (char, String, String) {
    if args.no_patch {
        return (
            'i',
            "ide patch".to_owned(),
            "skipped by --no-patch".to_owned(),
        );
    }
    let targets = crate::lspatch::targets();
    if targets.is_empty() {
        return (
            'i',
            "ide patch".to_owned(),
            "no Antigravity language server or extension backend found".to_owned(),
        );
    }
    let mut patched = 0;
    let mut already = 0;
    let mut skipped = 0;
    let mut errors = Vec::new();
    for target in &targets {
        match crate::lspatch::state(&target.path) {
            Ok(crate::lspatch::State::Stock | crate::lspatch::State::Partial) => {
                // A WSL copy is read and written over \\wsl.localhost and can
                // take a minute; name the file before the long operation.
                style.info(
                    "ide patch",
                    &format!(
                        "patching {} · {:.0} MB",
                        target.path.display(),
                        target.size as f64 / 1_000_000.0
                    ),
                );
                let label = format!("patching {}", target.path.display());
                match crate::ui::spin(style, &label, || crate::lspatch::apply(target)) {
                    Ok(_) => patched += 1,
                    Err(error) => errors.push(error),
                }
            }
            Ok(crate::lspatch::State::Patched) => already += 1,
            Ok(crate::lspatch::State::Unsupported) => skipped += 1,
            Err(error) => {
                if matches!(
                    crate::lspatch::state(&target.path),
                    Ok(crate::lspatch::State::Patched)
                ) {
                    already += 1;
                } else {
                    errors.push(error);
                }
            }
        }
    }
    if let Some(error) = errors.first() {
        return (
            '!',
            "ide patch".to_owned(),
            format!("{patched} patched, {} failed: {error}", errors.len()),
        );
    }
    if patched > 0 {
        return (
            'o',
            "ide patch".to_owned(),
            format!("{patched} copie(s) patched · {already} already · {skipped} skipped"),
        );
    }
    (
        'o',
        "ide patch".to_owned(),
        format!("{already} already patched · {skipped} skipped"),
    )
}

/// Patches the IDE main-process tier gate in loose scripts and `app.asar`.
pub(crate) fn patch_ide_gate_row(style: &Style, args: &Args) -> (char, String, String) {
    if args.no_patch {
        return (
            'i',
            "ide gate".to_owned(),
            "skipped by --no-patch".to_owned(),
        );
    }
    let targets = crate::idepatch::targets();
    if targets.is_empty() {
        return (
            'i',
            "ide gate".to_owned(),
            "no Antigravity IDE script found".to_owned(),
        );
    }
    let mut patched = 0;
    let mut already = 0;
    let mut skipped = 0;
    let mut errors = Vec::new();
    for target in &targets {
        match crate::idepatch::state(&target.path) {
            Ok(crate::idepatch::State::Stock | crate::idepatch::State::Partial) => {
                style.info(
                    "ide gate",
                    &format!(
                        "patching {} · {:.0} MB",
                        target.path.display(),
                        target.size as f64 / 1_000_000.0
                    ),
                );
                let label = format!("patching {}", target.path.display());
                match crate::ui::spin(style, &label, || crate::idepatch::apply_stopping(target)) {
                    Ok(_) => patched += 1,
                    Err(error) => errors.push(error),
                }
            }
            Ok(crate::idepatch::State::Patched) => already += 1,
            Ok(crate::idepatch::State::Unsupported) => skipped += 1,
            Err(error) => {
                if matches!(
                    crate::idepatch::state(&target.path),
                    Ok(crate::idepatch::State::Patched)
                ) {
                    already += 1;
                } else {
                    errors.push(error);
                }
            }
        }
    }
    if let Some(error) = errors.first() {
        return (
            '!',
            "ide gate".to_owned(),
            format!("{patched} patched, {} failed: {error}", errors.len()),
        );
    }
    if patched > 0 {
        return (
            'o',
            "ide gate".to_owned(),
            format!("{patched} copie(s) patched · {already} already · {skipped} skipped"),
        );
    }
    (
        'o',
        "ide gate".to_owned(),
        format!("{already} already patched · {skipped} skipped"),
    )
}

/// Repairs everything `doctor` reports that belongs to chai after an install
/// or update: patches, stale persistent proxy variables and list caches.
pub(crate) fn repair_rows(
    style: &Style,
    args: &Args,
    config: &Config,
) -> Vec<(char, String, String)> {
    let mut rows = Vec::new();
    let (kind, label, detail) = patch_row(style, args);
    rows.push((kind, label, detail));
    let (kind, label, detail) = patch_ide_row(style, args);
    rows.push((kind, label, detail));
    let (kind, label, detail) = patch_ide_gate_row(style, args);
    rows.push((kind, label, detail));
    rows.push(telemetry_row());
    #[cfg(windows)]
    match crate::environment::clean_registry_proxies(config) {
        Ok(0) => {}
        Ok(count) => rows.push((
            'o',
            "registry proxy".to_owned(),
            format!("{count} stale persistent proxy variable(s) removed"),
        )),
        Err(error) => rows.push(('!', "registry proxy".to_owned(), error)),
    }
    rows.extend(sync_lists_rows(style, config));
    rows
}

/// Reports the default telemetry row, returning true when a change was written.
pub(crate) fn report_telemetry(style: &Style) -> bool {
    let (kind, label, detail) = telemetry_row();
    match kind {
        'o' => {
            style.ok(&label, &detail);
            true
        }
        'i' => {
            style.info(&label, &detail);
            false
        }
        _ => {
            style.warn(&label, &detail);
            false
        }
    }
}

/// Applies the default telemetry opt-out for Codex CLI; the shell block and
/// child environment carry the exports for Antigravity and other CLIs.
pub(crate) fn telemetry_row() -> (char, String, String) {
    match crate::telemetry::ensure_default() {
        Ok(message) if message.starts_with("no Codex CLI") => {
            ('i', "telemetry".to_owned(), message)
        }
        Ok(message) if message.starts_with("left enabled") => {
            ('i', "telemetry".to_owned(), message)
        }
        Ok(message) => ('o', "telemetry".to_owned(), message),
        Err(error) => ('!', "telemetry".to_owned(), error),
    }
}

/// Refreshes the user-level relay and provider caches so `doctor` and
/// `chai run` see the same catalog the installed service uses.
pub(crate) fn sync_lists_rows(style: &Style, config: &Config) -> Vec<(char, String, String)> {
    let directory = crate::config::data_dir();
    let mut rows = Vec::new();
    if let Some((kind, detail)) = crate::catalog::sync_to(style, config, &directory) {
        rows.push((kind, "catalog".to_owned(), detail));
        return rows;
    }
    if let Some((kind, detail)) = crate::relaylist::sync_to(style, config, &directory) {
        rows.push((kind, "relays".to_owned(), detail));
    }
    if let Some((kind, detail)) = crate::providerlist::sync_to(style, config, &directory) {
        rows.push((kind, "providers".to_owned(), detail));
    }
    rows
}

/// Lists other AI command-line tools that inherit the proxy automatically.
pub(crate) fn clis_detail() -> Option<String> {
    const CANDIDATES: &[&str] = &["claude", "codex", "gemini", "copilot", "cursor-agent"];
    let found: Vec<&str> = CANDIDATES
        .iter()
        .copied()
        .filter(|name| crate::provider::which(name).is_some())
        .collect();
    (!found.is_empty()).then(|| format!("{} use the same proxy", found.join(", ")))
}

pub(crate) fn install_system(
    style: &Style,
    home: &Path,
    args: &Args,
    auto_update: Option<bool>,
    setup: &RelaySetup,
) -> ExitCode {
    let binary = service::binary_path();
    style.blank();
    style.section("INSTALLING");

    // Every step is reported as it finishes: a slow copy or a slow network
    // measurement should never look like a hang.
    match crate::ui::spin(style, "copying the binary", || install_binary(&binary)) {
        Ok(()) => style.ok("binary", &binary.display().to_string()),
        Err(error) => {
            style.err("binary", &error);
            return ExitCode::from(1);
        }
    }

    install_config(style, home, setup);
    install_auto_update(style, auto_update);
    let target = crate::config::system_config_path();

    #[cfg(windows)]
    match crate::commands::install::ensure_token(&target) {
        Ok(true) => style.ok("token", "WSL requests are authenticated"),
        Ok(false) => {}
        Err(error) => style.warn("token", &error),
    }

    let system = std::fs::read_to_string(&target)
        .map_or_else(|_| Config::load(), |text| Config::parse(&text));
    // A catalog names both lists at once; when it is set it wins, so install
    // never writes one list from a catalog and the other from a separate source.
    if let Some((kind, detail)) =
        crate::catalog::sync_to(style, &system, &crate::config::system_data_dir())
    {
        style.field(kind, "catalog", &detail);
    } else {
        if let Some((kind, detail)) =
            crate::relaylist::sync_to(style, &system, &crate::config::system_data_dir())
        {
            style.field(kind, "relays", &detail);
        }
        if let Some((kind, detail)) =
            crate::providerlist::sync_to(style, &system, &crate::config::system_data_dir())
        {
            style.field(kind, "providers", &detail);
        }
    }

    match crate::ui::spin(style, "writing the unit", || service::write_unit(&binary)) {
        Ok(()) => style.ok("unit", "written"),
        Err(error) => {
            style.err("unit", &error);
            return ExitCode::from(1);
        }
    }
    match crate::ui::spin(style, "starting the service", service::load) {
        Ok(()) => style.ok("service", "loaded"),
        Err(error) => {
            style.err("service", &error);
            return ExitCode::from(1);
        }
    }
    crate::ui::spin(style, "waiting for the socket", || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
    });
    if web::supported() && web::applied_count() == 0 {
        style.info(
            "browser",
            "rules are being prepared; `chai status` shows when they are ready",
        );
    }
    if args.verbose {
        style.info("log", &service::log_path().display().to_string());
    }
    ExitCode::SUCCESS
}

/// Reports the active config and applies an explicit relay choice to it.
fn install_config(style: &Style, home: &Path, setup: &RelaySetup) {
    let target = crate::config::system_config_path();
    let keep = matches!(setup, RelaySetup::Keep);
    let detail = |summary: Option<String>| match (keep, summary) {
        (true, Some(summary)) => {
            format!(
                "existing configuration kept · {summary} · {}",
                target.display()
            )
        }
        (true, None) => format!("existing configuration kept · {}", target.display()),
        (false, _) => target.display().to_string(),
    };
    if target.exists() {
        let detail = detail(existing_summary(&target));
        style.info("config", &detail);
    } else {
        match copy_user_config(home) {
            Ok(()) => {
                let detail = detail(existing_summary(&target));
                style.ok("config", &detail);
            }
            Err(error) => style.warn("config", &format!("cannot write the copy: {error}")),
        }
    }
    match apply_to(&target, setup) {
        Ok(Some(detail)) => style.ok("relay", &format!("{detail} · {}", target.display())),
        Ok(None) => {}
        Err(error) => style.warn("relay", &error),
    }
}

/// Writes a new update choice or keeps the one already in the service config.
fn install_auto_update(style: &Style, auto_update: Option<bool>) {
    let target = crate::config::system_config_path();
    match auto_update {
        Some(enabled) => match crate::config::set_auto_update(&target, enabled) {
            Ok(()) => style.ok(
                "updates",
                if enabled {
                    "checked daily and installed"
                } else {
                    "manual"
                },
            ),
            Err(error) => style.warn("updates", &format!("cannot write the setting: {error}")),
        },
        None => match crate::config::explicit_auto_update_at(&target) {
            Some(true) => style.ok("updates", "kept from config · checked daily and installed"),
            Some(false) => style.ok("updates", "kept from config · manual"),
            None => style.info("updates", "kept from config · manual"),
        },
    }
}

fn install_binary(target: &Path) -> Result<(), String> {
    let source = std::env::current_exe()
        .map_err(|error| format!("cannot find the current executable: {error}"))?;
    if source == target {
        service::clear_cli_source();
        return Ok(());
    }
    service::record_cli_source(&source)?;
    // `is_active` parses a localized task state, so stop instead of asking:
    // ending an inactive task is harmless, and the replacement retries until
    // the running image is released.
    if service::is_installed() {
        let _ = service::stop();
    }
    crate::replace::replace(&source, target)
}
