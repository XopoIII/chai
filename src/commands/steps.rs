//! Installation steps and their result rows.

use std::path::Path;
use std::process::ExitCode;

use crate::cli::Args;
use crate::commands::install::copy_user_config;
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
    style.rows(8, &borrowed);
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
        Ok(crate::patch::State::Stock) => {
            match crate::ui::spin(style, "patching agy", crate::patch::apply) {
                Ok(applied) => (
                    'o',
                    "patch".to_owned(),
                    format!(
                        "agy v{} patched · backup {}",
                        applied.version,
                        applied.backup.display()
                    ),
                ),
                Err(error) => ('!', "patch".to_owned(), error),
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
            "no Antigravity language server found".to_owned(),
        );
    }
    let mut patched = 0;
    let mut already = 0;
    let mut skipped = 0;
    let mut errors = Vec::new();
    for target in &targets {
        match crate::lspatch::state(&target.path) {
            Ok(crate::lspatch::State::Stock) => {
                match crate::ui::spin(style, "patching the language server", || {
                    crate::lspatch::apply(target)
                }) {
                    Ok(_) => patched += 1,
                    Err(error) => errors.push(error),
                }
            }
            Ok(crate::lspatch::State::Patched) => already += 1,
            Ok(crate::lspatch::State::Unsupported) => skipped += 1,
            Err(error) => errors.push(error),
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
    auto_update: bool,
) -> ExitCode {
    let binary = service::binary_path();
    println!();
    style.section("INSTALLING");
    let mut rows: Vec<(char, String, String)> = Vec::new();

    match crate::ui::spin(style, "copying the binary", || install_binary(&binary)) {
        Ok(()) => rows.push(('o', "binary".to_owned(), binary.display().to_string())),
        Err(error) => {
            show_rows(style, &rows);
            style.err("binary", &error);
            return ExitCode::from(1);
        }
    }

    let target = crate::config::system_config_path();
    if target.exists() {
        rows.push((
            'i',
            "config".to_owned(),
            format!("kept {}", target.display()),
        ));
    } else {
        match copy_user_config(home) {
            Ok(()) => rows.push(('o', "config".to_owned(), target.display().to_string())),
            Err(error) => rows.push((
                '!',
                "config".to_owned(),
                format!("cannot write the copy: {error}"),
            )),
        }
    }

    match crate::config::set_auto_update(&target, auto_update) {
        Ok(()) => rows.push((
            'o',
            "updates".to_owned(),
            if auto_update {
                "checked daily and installed".to_owned()
            } else {
                "manual".to_owned()
            },
        )),
        Err(error) => rows.push((
            '!',
            "updates".to_owned(),
            format!("cannot write the setting: {error}"),
        )),
    }

    let system = std::fs::read_to_string(&target)
        .map_or_else(|_| Config::load(), |text| Config::parse(&text));
    // A catalog names both lists at once; when it is set it wins, so install
    // never writes one list from a catalog and the other from a separate source.
    if let Some((kind, detail)) =
        crate::catalog::sync_to(style, &system, &crate::config::system_data_dir())
    {
        rows.push((kind, "catalog".to_owned(), detail));
    } else {
        if let Some((kind, detail)) =
            crate::relaylist::sync_to(style, &system, &crate::config::system_data_dir())
        {
            rows.push((kind, "relays".to_owned(), detail));
        }
        if let Some((kind, detail)) =
            crate::providerlist::sync_to(style, &system, &crate::config::system_data_dir())
        {
            rows.push((kind, "providers".to_owned(), detail));
        }
    }

    match crate::ui::spin(style, "writing the unit", || service::write_unit(&binary)) {
        Ok(()) => rows.push(('o', "unit".to_owned(), "written".to_owned())),
        Err(error) => {
            show_rows(style, &rows);
            style.err("unit", &error);
            return ExitCode::from(1);
        }
    }
    match crate::ui::spin(style, "starting the service", service::load) {
        Ok(()) => rows.push(('o', "service".to_owned(), "loaded".to_owned())),
        Err(error) => {
            show_rows(style, &rows);
            style.err("service", &error);
            return ExitCode::from(1);
        }
    }
    crate::ui::spin(style, "waiting for the socket", || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
    });
    if web::supported() && web::applied_count() == 0 {
        rows.push((
            'i',
            "browser".to_owned(),
            "rules are being prepared; `chai status` shows when they are ready".to_owned(),
        ));
    }
    if args.verbose {
        rows.push((
            'i',
            "log".to_owned(),
            service::log_path().display().to_string(),
        ));
    }
    show_rows(style, &rows);
    ExitCode::SUCCESS
}

fn install_binary(target: &Path) -> Result<(), String> {
    let source = std::env::current_exe()
        .map_err(|error| format!("cannot find the current executable: {error}"))?;
    if source == target {
        return Ok(());
    }
    // `is_active` parses a localized task state, so stop instead of asking:
    // ending an inactive task is harmless, and the replacement retries until
    // the running image is released.
    if service::is_installed() {
        let _ = service::stop();
    }
    crate::replace::replace(&source, target)
}
