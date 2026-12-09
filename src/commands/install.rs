//! `chai install` and `chai uninstall`: the persistent system service.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::process::Command;
use std::process::ExitCode;

use crate::cli::Args;
use crate::config::Config;
use crate::service;
use crate::ui::Style;
use crate::web;

/// Installs the service, its configuration and the shell environment.
pub(crate) fn install(style: &Style, args: &Args) -> ExitCode {
    if !service::supported() {
        style.err("service", "this platform has no supported service manager");
        return ExitCode::from(1);
    }
    if !confirm(style, "Install the chai background service?", args.yes) {
        return ExitCode::from(1);
    }
    let auto_update = args.auto_update.unwrap_or_else(|| {
        if args.yes {
            true
        } else {
            confirm_default("Check for updates once a day and install them?", false)
        }
    });
    let home = user_home();
    #[cfg(not(windows))]
    let config = user_config(&home);

    // Measure from the user's network before asking for a password: the result
    // tells the user what will work, and nothing on the system is changed.
    assess(style, &Config::load());

    if !service::is_root() {
        let code = elevate(style, args, "install", auto_update);
        // On Windows the elevated copy runs the user-level steps itself, so the
        // parent only waits for it and replays its output.
        #[cfg(not(windows))]
        if code == ExitCode::SUCCESS {
            if !crate::shellenv::present(&home, &config)
                && let Err(error) = crate::shellenv::write(style, &home, &config)
            {
                style.warn("shell", &error);
            }
            auto_patch(style, args);
            report_clis(style);
        }
        return code;
    }

    style.banner("install the background service");
    let code = install_system(style, &home, args, auto_update);
    if code == ExitCode::SUCCESS {
        // On Windows the installer already runs elevated, so the user-level
        // steps happen here rather than after an elevation.
        #[cfg(windows)]
        {
            auto_patch(style, args);
            report_clis(style);
            crate::registry::apply(style);
            if crate::wsl::available()
                && let Err(error) = crate::wsl::install(style)
            {
                style.warn("wsl", &error);
            }
        }
        #[cfg(not(windows))]
        if args.no_patch {
            style.info("patch", "skipped by --no-patch");
        } else {
            style.info("patch", "run `chai patch apply` as your user to patch agy");
        }
        #[cfg(not(windows))]
        match crate::shellenv::write(style, &home, &config) {
            Ok(()) => {}
            Err(error) => style.warn("shell", &error),
        }
        style.ok("done", "chai now starts at boot and keeps running");
        style.hint("run `chai` to open the menu");
    }
    code
}

/// Removes the service, every file it wrote and the shell environment.
pub(crate) fn uninstall(style: &Style, args: &Args) -> ExitCode {
    if !args.yes
        && !confirm(
            style,
            "Remove the chai service and all its files?",
            args.yes,
        )
    {
        return ExitCode::from(1);
    }
    if !service::is_root() {
        return elevate(style, args, "uninstall", false);
    }
    style.banner("full removal");
    #[cfg(not(windows))]
    let home = user_home();
    let mut failures = 0;

    if let Err(error) = service::unload().and_then(|()| service::remove_unit()) {
        style.warn("service", &error);
        failures += 1;
    } else {
        style.ok("service", "stopped and removed");
    }
    if web::has_state() {
        match web::revert() {
            Ok(paths) => style.ok("resolver", &format!("{} files restored", paths.len())),
            Err(error) => {
                style.warn("resolver", &error);
                failures += 1;
            }
        }
    }
    web::clear_state();
    restore_agy(style);
    #[cfg(not(windows))]
    match crate::shellenv::remove(&home) {
        Ok(true) => style.ok("shell", "proxy variables removed"),
        Ok(false) => {}
        Err(error) => {
            style.warn("shell", &error);
            failures += 1;
        }
    }
    #[cfg(windows)]
    {
        crate::registry::restore(style);
        if crate::wsl::available()
            && let Err(error) = crate::wsl::remove(style)
        {
            style.warn("wsl", &error);
        }
    }
    remove_system_files(style);
    if failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// Patches the CLI when a known signature matches; keeps a backup.
fn auto_patch(style: &Style, args: &Args) {
    if args.no_patch {
        style.info("patch", "skipped by --no-patch");
        return;
    }
    let Ok(agy) = crate::provider::detect_agy() else {
        style.info("cli", "Antigravity CLI is not installed yet");
        return;
    };
    match crate::patch::state() {
        Ok(crate::patch::State::Patched) => {
            style.ok("patch", &format!("agy v{} is already patched", agy.version));
        }
        Ok(crate::patch::State::Stock) => {
            match crate::ui::spin(style, "patching agy", crate::patch::apply) {
                Ok(applied) => {
                    style.ok(
                        "patch",
                        &format!(
                            "agy v{} patched · backup {}",
                            applied.version,
                            applied.backup.display()
                        ),
                    );
                }
                Err(error) => style.warn("patch", &error),
            }
        }
        Ok(crate::patch::State::Unsupported) => style.warn(
            "patch",
            &format!("no verified byte signature for agy v{}", agy.version),
        ),
        Err(error) => style.warn("patch", &error),
    }
}

/// Lists other AI command-line tools that inherit the proxy automatically.
fn report_clis(style: &Style) {
    const CANDIDATES: &[&str] = &["claude", "codex", "gemini", "copilot", "cursor-agent"];
    let found: Vec<&str> = CANDIDATES
        .iter()
        .copied()
        .filter(|name| crate::provider::which(name).is_some())
        .collect();
    if !found.is_empty() {
        style.ok(
            "cli",
            &format!("{} use the same proxy automatically", found.join(", ")),
        );
    }
}

/// Puts the original `agy` back so no patched binary is orphaned.
fn restore_agy(style: &Style) {
    if !matches!(crate::patch::state(), Ok(crate::patch::State::Patched)) {
        return;
    }
    let Some(backup) = crate::patch::backups().pop() else {
        style.warn("patch", "agy is patched but no backup was found");
        return;
    };
    match crate::patch::restore(&backup) {
        Ok(()) => style.ok("patch", "agy restored to the original binary"),
        Err(error) => style.warn("patch", &error),
    }
}

fn install_system(style: &Style, home: &Path, args: &Args, auto_update: bool) -> ExitCode {
    let binary = service::binary_path();
    let installed = crate::ui::spin(style, "copying the binary", || install_binary(&binary));
    match installed {
        Ok(()) => style.ok("binary", &binary.display().to_string()),
        Err(error) => {
            style.err("binary", &error);
            return ExitCode::from(1);
        }
    }

    let target = crate::config::system_config_path();
    if target.exists() {
        style.info("config", &format!("kept {}", target.display()));
    } else {
        match copy_user_config(home) {
            Ok(()) => style.ok("config", &target.display().to_string()),
            Err(error) => style.warn("config", &format!("cannot write the copy: {error}")),
        }
    }

    match crate::config::set_auto_update(&crate::config::system_config_path(), auto_update) {
        Ok(()) => style.ok(
            "updates",
            if auto_update {
                "checked daily and installed"
            } else {
                "manual"
            },
        ),
        Err(error) => style.warn("updates", &format!("cannot write the setting: {error}")),
    }

    let system = std::fs::read_to_string(crate::config::system_config_path())
        .map_or_else(|_| Config::load(), |text| Config::parse(&text));
    crate::relaylist::sync_to(style, &system, &crate::config::system_data_dir());

    let unit = crate::ui::spin(style, "writing the unit", || service::write_unit(&binary));
    if let Err(error) = unit {
        style.err("unit", &error);
        return ExitCode::from(1);
    }
    style.ok("unit", "written");
    let loaded = crate::ui::spin(style, "starting the service", service::load);
    if let Err(error) = loaded {
        style.err("service", &error);
        return ExitCode::from(1);
    }
    style.ok("service", "loaded");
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

/// Reports what works from this network before anything is installed.
fn assess(style: &Style, config: &Config) {
    style.info(
        "check",
        "measuring relays and browser surfaces; nothing is changed",
    );
    crate::matrix::assess(style, config);
    for check in crate::environment::checks(config) {
        if check.ok {
            style.info(&check.name, &check.detail);
        } else {
            style.warn(&check.name, &check.detail);
        }
    }
    let findings = crate::legacy::findings(&config.hosts);
    if !findings.is_empty() {
        style.warn("other tools", &findings.join("; "));
    }
}

/// Copies the invoking user's config to the system path.
pub(crate) fn copy_user_config(home: &Path) -> Result<(), String> {
    let target = crate::config::system_config_path();
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    let source = user_config_path(home);
    if source.exists() {
        std::fs::copy(&source, &target)
            .map(|_| ())
            .map_err(|error| format!("cannot write {}: {error}", target.display()))
    } else {
        crate::config::write_template(&target)
            .map_err(|error| format!("cannot write {}: {error}", target.display()))
    }
}

/// Ensures the service has a system config after an update.
pub(crate) fn ensure_system_config(style: &Style) {
    if crate::config::system_config_path().exists() {
        return;
    }
    match copy_user_config(&user_home()) {
        Ok(()) => style.ok(
            "config",
            &crate::config::system_config_path().display().to_string(),
        ),
        Err(error) => style.warn("config", &error),
    }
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

fn remove_system_files(style: &Style) {
    let binary = service::binary_path();
    if binary.exists() {
        match std::fs::remove_file(&binary) {
            Ok(()) => style.ok("binary", "removed"),
            Err(error) => style.warn("binary", &error.to_string()),
        }
    }
    for directory in [
        crate::config::system_config_dir(),
        crate::config::system_data_dir(),
    ] {
        if directory.exists() {
            let _ = std::fs::remove_dir_all(&directory);
            style.ok("files", &directory.display().to_string());
        }
    }
    let log = service::log_path();
    if log.exists() {
        let _ = std::fs::remove_file(&log);
        style.ok("log", &log.display().to_string());
    }
}

#[cfg(not(windows))]
fn elevate(style: &Style, args: &Args, verb: &str, auto_update: bool) -> ExitCode {
    let Ok(executable) = std::env::current_exe() else {
        style.err("sudo", "cannot resolve the current executable");
        return ExitCode::from(1);
    };
    let mut command = Command::new("sudo");
    command.arg("--").arg(executable).arg(verb).arg("--yes");
    if args.force {
        command.arg("--force");
    }
    if args.verbose {
        command.arg("--verbose");
    }
    command.arg(if auto_update {
        "--auto-update"
    } else {
        "--no-auto-update"
    });
    style.info("sudo", "requesting administrator rights");
    match command.status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(error) => {
            style.err("sudo", &error.to_string());
            ExitCode::from(1)
        }
    }
}

#[cfg(windows)]
fn elevate(style: &Style, args: &Args, verb: &str, auto_update: bool) -> ExitCode {
    let mut forwarded = vec![verb.to_owned(), "--yes".to_owned()];
    if args.force {
        forwarded.push("--force".to_owned());
    }
    if args.verbose {
        forwarded.push("--verbose".to_owned());
    }
    if args.no_patch {
        forwarded.push("--no-patch".to_owned());
    }
    forwarded.push(if auto_update {
        "--auto-update".to_owned()
    } else {
        "--no-auto-update".to_owned()
    });
    crate::elevate::relaunch(style, &forwarded)
}

/// Asks a yes/no question with an explicit default; non-terminals take it.
fn confirm_default(question: &str, default_yes: bool) -> bool {
    if !std::io::stdin().is_terminal() {
        return default_yes;
    }
    let hint = if default_yes { "Y/n" } else { "y/N" };
    print!("  {question} [{hint}] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).is_err() {
        return default_yes;
    }
    let answer = answer.trim().to_ascii_lowercase();
    if answer.is_empty() {
        return default_yes;
    }
    matches!(answer.as_str(), "y" | "yes")
}

fn confirm(style: &Style, question: &str, forced: bool) -> bool {
    if forced {
        return true;
    }
    if !std::io::stdin().is_terminal() {
        style.warn("confirm", "not a terminal; pass --yes");
        return false;
    }
    print!("  {question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Home directory of the invoking user, even under sudo.
fn user_home() -> PathBuf {
    if let Some(name) = std::env::var_os("SUDO_USER") {
        let name = name.to_string_lossy().into_owned();
        if name != "root"
            && !name.is_empty()
            && let Some(home) = passwd_home(&name)
        {
            return home;
        }
    }
    crate::config::home()
}

fn passwd_home(name: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string("/etc/passwd").ok()?;
    for line in text.lines() {
        let mut fields = line.split(':');
        if fields.next()? != name {
            continue;
        }
        let home = fields.nth(4)?;
        if !home.is_empty() {
            return Some(PathBuf::from(home));
        }
    }
    None
}

fn user_config_path(home: &Path) -> PathBuf {
    home.join(".config").join("chai").join("config.conf")
}

#[cfg(not(windows))]
fn user_config(home: &Path) -> Config {
    std::fs::read_to_string(user_config_path(home))
        .map_or_else(|_| Config::default(), |text| Config::parse(&text))
}
