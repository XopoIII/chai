//! `chai install` and `chai uninstall`: the persistent system service.

use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::process::Command;
use std::process::ExitCode;

use crate::cli::Args;
use crate::commands::steps::{clis_detail, install_system, repair_rows, show_rows};
use crate::config::Config;
use crate::prompt::{confirm, confirm_default};
use crate::provider;
use crate::service;
use crate::ui::Style;
use crate::web;

pub(crate) mod relay;
mod restore;
use restore::{restore_agy, restore_gates, restore_servers};

/// Installs the service, its configuration and the shell environment.
pub(crate) fn install(style: &Style, args: &Args) -> ExitCode {
    if !service::supported() {
        style.err("service", "this platform has no supported service manager");
        return ExitCode::from(1);
    }
    if !args.elevated {
        style.banner("install the background service");
        style.info(
            "plan",
            "copy the binary, register the service, then measure the network",
        );
    }
    if args.dry_run {
        assess(style, args, &Config::load());
        style.blank();
        style.section("WOULD INSTALL");
        style.rows(
            crate::ui::LABEL,
            &[
                ('o', "binary", "into the system path"),
                ('o', "unit", "a service that starts at boot"),
                ('o', "browser", "scoped DNS rules for the AI sites"),
                ('o', "verify", "one real request through the proxy"),
            ],
        );
        style.blank();
        style.hint("nothing was changed; run `chai install` to apply");
        return ExitCode::SUCCESS;
    }
    if !confirm(style, "Install the chai background service?", args.yes) {
        return ExitCode::from(1);
    }
    let auto_update = args.auto_update.unwrap_or_else(|| {
        if args.yes {
            true
        } else {
            confirm_default("Check for updates once a day and install them?", true)
        }
    });
    let home = user_home();
    let setup = match relay::choose(args) {
        Ok(setup) => setup,
        Err(error) => {
            style.err("relay", &error);
            return ExitCode::from(1);
        }
    };
    match relay::apply(&home, &setup) {
        Ok(Some(detail)) => style.ok("relay", &detail),
        Ok(None) => {}
        Err(error) => {
            style.err("relay", &error);
            return ExitCode::from(1);
        }
    }
    let config = user_config(&home);

    // Only prompts here: the network measurement runs once, after the service
    // is up, in the user's context.
    let (hosts_clean, dns_clean) = crate::foreign::preflight(style, args);

    if !service::is_root() {
        let code = elevate(
            style,
            args,
            "install",
            auto_update,
            hosts_clean,
            dns_clean,
            &setup,
        );
        // On Windows the elevated copy runs the user-level steps itself, so the
        // parent only waits for it and replays its output.
        #[cfg(not(windows))]
        if code == ExitCode::SUCCESS {
            finish(style, args, &home, &config);
        }
        return code;
    }

    // Repair ACLs left damaged by earlier releases before the first write to
    // the system data directory (starting with `cli-source`).
    #[cfg(windows)]
    crate::config::harden_installed_system_dirs();

    let code = install_system(style, &home, args, auto_update, &setup);
    if code != ExitCode::SUCCESS {
        return code;
    }
    crate::foreign::cleanup(style, hosts_clean, dns_clean);
    // The elevated copy stays quiet: the parent prints the checks and the
    // summary once, in the user's context and with the user's config.
    #[cfg(not(windows))]
    if args.elevated {
        return code;
    }
    finish(style, args, &home, &config);
    code
}

/// Reports the network checks and the last steps, once, after the service is up.
fn finish(style: &Style, args: &Args, home: &Path, config: &Config) {
    #[cfg(windows)]
    let _ = home;
    style.blank();
    style.section("REPAIRING");
    let repair = repair_rows(style, args, config);
    show_rows(style, &repair);
    style.blank();
    assess(style, args, config);
    style.blank();
    style.section("FINISHING");
    let mut rows: Vec<(char, String, String)> = Vec::new();
    if let Some(detail) = clis_detail() {
        rows.push(('o', "cli".to_owned(), detail));
    }
    #[cfg(windows)]
    {
        crate::registry::apply(style);
        if crate::wsl::available()
            && let Err(error) = crate::wsl::install(style)
        {
            style.warn("wsl", &error);
        }
    }
    #[cfg(not(windows))]
    if !service::is_root() {
        if crate::shellenv::present(home, config)
            || crate::shellenv::write(style, home, config).is_ok()
        {
            rows.push((
                'o',
                "shell".to_owned(),
                "the proxy is exported in every new terminal".to_owned(),
            ));
        } else {
            rows.push((
                '!',
                "shell".to_owned(),
                "cannot add the proxy to the shell profile".to_owned(),
            ));
        }
    }
    show_rows(style, &rows);
    live_verify(style, args);
    style.blank();
    style.done(
        "chai starts at boot and keeps running",
        Some("run `chai` to open the menu"),
    );
}

/// Runs one real request, so "installed" is never mistaken for "works".
fn live_verify(style: &Style, args: &Args) {
    if args.no_verify || provider::detect_agy().is_err() {
        return;
    }
    style.blank();
    style.section("LIVE VERIFY");
    style.info("live", "running agy models (up to 90 s)");
    let code = crate::commands::check::verify(style);
    if code != ExitCode::SUCCESS {
        style.hint("fix the line above, then run `chai check` again");
    }
}

/// Prints the network measurement and anything that needs attention.
fn assess(style: &Style, args: &Args, config: &Config) {
    style.blank();
    style.info(
        "matrix",
        "measuring providers and protocols; this can take a minute",
    );
    crate::matrix::assess(style, config);

    let mut rows: Vec<(char, String, String)> = Vec::new();
    for check in crate::environment::checks(config) {
        if !check.ok || args.verbose {
            let kind = if check.ok { 'i' } else { '!' };
            rows.push((kind, check.name, check.detail));
        }
    }
    let findings = crate::legacy::findings(&config.hosts);
    if !findings.is_empty() {
        rows.push(('!', "other tools".to_owned(), findings.join("; ")));
    }
    if rows.is_empty() {
        return;
    }
    style.blank();
    style.section(if args.verbose {
        "ENVIRONMENT"
    } else {
        "ATTENTION"
    });
    show_rows(style, &rows);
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
        return elevate(
            style,
            args,
            "uninstall",
            false,
            false,
            false,
            &relay::RelaySetup::Keep,
        );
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
    #[cfg(windows)]
    crate::tunroute::cleanup(style);
    match web::revert() {
        Ok(paths) if paths.is_empty() => web::clear_state(),
        Ok(paths) => {
            style.ok("resolver", &format!("{} files restored", paths.len()));
            web::clear_state();
        }
        Err(error) => {
            style.warn("resolver", &error);
            failures += 1;
        }
    }
    restore_agy(style);
    restore_servers(style);
    restore_gates(style);
    #[cfg(not(windows))]
    let shell_removed = match crate::shellenv::remove(&home) {
        Ok(true) => {
            style.ok("shell", "proxy variables removed");
            true
        }
        Ok(false) => false,
        Err(error) => {
            style.warn("shell", &error);
            failures += 1;
            false
        }
    };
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
    #[cfg(not(windows))]
    if shell_removed {
        style.hint(
            "terminals and apps that are still open keep the old proxy variables until restarted",
        );
    }
    if failures == 0 {
        style.blank();
        style.done("the service and every file it wrote are gone", None);
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// Copies the invoking user's config to the system path.
pub(crate) fn copy_user_config(home: &Path) -> Result<(), String> {
    let target = crate::config::system_config_path();
    if let Some(parent) = target.parent() {
        crate::config::private_dir(parent)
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
        #[cfg(windows)]
        ensure_token_row(style);
        return;
    }
    match copy_user_config(&user_home()) {
        Ok(()) => style.ok(
            "config",
            &crate::config::system_config_path().display().to_string(),
        ),
        Err(error) => style.warn("config", &error),
    }
    #[cfg(windows)]
    ensure_token_row(style);
    let _ = crate::config::private_dir(&crate::config::system_data_dir());
    crate::config::harden_installed_system_dirs();
}

/// Adds the WSL proxy token to the system config when it is missing.
///
/// The service runs as SYSTEM, so the token has to live in the config both the
/// daemon and `chai wsl install` read. A config without one is not an error: the
/// proxy simply refuses every non-loopback peer until the next `chai install`.
#[cfg(windows)]
fn ensure_token_row(style: &Style) {
    let target = crate::config::system_config_path();
    match ensure_token(&target) {
        Ok(true) => style.ok("token", "WSL requests are authenticated"),
        Ok(false) => {}
        Err(error) => style.warn("token", &error),
    }
}

/// Writes a token when the config has none; `true` when it wrote one.
#[cfg(windows)]
pub(crate) fn ensure_token(path: &Path) -> Result<bool, String> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    if Config::parse(&text).wsl_token.is_some() {
        return Ok(false);
    }
    crate::config::set_wsl_token(path, &crate::auth::generate())?;
    Ok(true)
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
fn elevate(
    style: &Style,
    args: &Args,
    verb: &str,
    auto_update: bool,
    hosts_clean: bool,
    dns_clean: bool,
    setup: &relay::RelaySetup,
) -> ExitCode {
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
    if hosts_clean {
        command.arg("--hosts-clean");
    }
    if dns_clean {
        command.arg("--dns-clean");
    }
    for arg in setup.forwarded_args() {
        command.arg(arg);
    }
    command.arg("--elevated");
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
fn elevate(
    style: &Style,
    args: &Args,
    verb: &str,
    auto_update: bool,
    hosts_clean: bool,
    dns_clean: bool,
    setup: &relay::RelaySetup,
) -> ExitCode {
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
    if hosts_clean {
        forwarded.push("--hosts-clean".to_owned());
    }
    if dns_clean {
        forwarded.push("--dns-clean".to_owned());
    }
    forwarded.extend(setup.forwarded_args());
    forwarded.push(if auto_update {
        "--auto-update".to_owned()
    } else {
        "--no-auto-update".to_owned()
    });
    crate::elevate::relaunch(style, &forwarded)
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

fn user_config(home: &Path) -> Config {
    std::fs::read_to_string(user_config_path(home))
        .map_or_else(|_| Config::default(), |text| Config::parse(&text))
}
