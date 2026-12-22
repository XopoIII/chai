//! `chai update`: check GitHub releases and replace the binary.

mod archive;
mod download;
mod fetch;
mod state;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::cli::Args;
use crate::commands::install::relay;
use crate::config::Config;
use crate::service;
use crate::ui::Style;
use fetch::{DOWNLOADS, latest_release};
pub(crate) use fetch::{available, refresh_if_due};
pub(crate) use state::{
    due, failure_retry_secs, last_check_secs, last_failure, mark_checked, note_failure,
};

/// Replaces the installed binary with the newest release; used by the service.
pub(crate) fn service_update(style: &Style) -> Result<bool, String> {
    if managed_by_brew() {
        return Ok(false);
    }
    let current = env!("CARGO_PKG_VERSION");
    let release = latest_release()?;
    let latest = release.tag.trim_start_matches(['v', 'V']).to_owned();
    if !is_newer(&latest, current) {
        return Ok(false);
    }
    apply(style, &latest, &service::binary_path(), release.asset_size)?;
    Ok(true)
}

/// Rewrites the WSL proxy block with the binary that was just installed.
///
/// The running process is still the previous version, so it must not write the
/// block itself. The elevated copy skips this: the parent already runs as the
/// right user and does it once, after the new binary is on disk.
#[cfg(windows)]
fn refresh_wsl(style: &Style) {
    if std::env::var_os("CHAI_ELEVATED").is_some() || !crate::wsl::available() {
        return;
    }
    let binary = destination();
    match Command::new(binary).args(["wsl", "install"]).status() {
        Ok(status) if status.success() => {}
        Ok(_) => style.warn("wsl", "the new binary could not rewrite the proxy block"),
        Err(error) => style.warn("wsl", &error.to_string()),
    }
}

#[cfg(not(windows))]
fn refresh_wsl(_style: &Style) {}

/// True when the running binary lives in a Homebrew cellar, which owns updates.
fn managed_by_brew() -> bool {
    std::env::current_exe().is_ok_and(|path| {
        let text = path.to_string_lossy();
        text.contains("/Cellar/") || text.contains("\\Cellar\\")
    })
}

/// Checks the latest release and installs it unless `--check` was passed.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    style.banner("updates");
    if args.rollback {
        return rollback(style);
    }
    if !args.check && managed_by_brew() {
        style.info("update", "installed by Homebrew; run `brew upgrade chai`");
        return ExitCode::SUCCESS;
    }
    let current = env!("CARGO_PKG_VERSION");
    let release = match latest_release() {
        Ok(release) => release,
        Err(error) => {
            style.err("update", &error);
            if !crate::provider::has_cmd("curl") {
                style.hint("curl is required to reach GitHub");
            }
            return ExitCode::from(1);
        }
    };
    let latest = release.tag.trim_start_matches(['v', 'V']).to_owned();

    if !is_newer(&latest, current) {
        style.ok("version", &format!("v{current} is the latest release"));
        if let Some(installed) = service::binary_version()
            && installed != current
        {
            style.warn(
                "service",
                &format!("the installed service runs v{installed}; run `chai install`"),
            );
        }
        return ExitCode::SUCCESS;
    }
    style.info("version", &format!("v{current} → v{latest}"));

    if args.check {
        style.hint("run `chai update` to install it");
        return ExitCode::SUCCESS;
    }
    if args.yes {
        // already confirmed by the menu
    } else if !confirm(style) {
        return ExitCode::from(1);
    }
    let free = match relay::ask_free(args) {
        Ok(value) => value,
        Err(error) => {
            style.err("relay", &error);
            return ExitCode::from(1);
        }
    };

    if service::is_installed() && !service::is_root() {
        return elevate_and_repair(style, args, free);
    }

    // Repair ACLs left damaged by earlier releases before replacing the
    // installed binary or rewriting the system configuration.
    #[cfg(windows)]
    if service::is_root() {
        crate::config::harden_installed_system_dirs();
    }

    let target = destination();
    match apply(style, &latest, &target, release.asset_size) {
        Ok(()) => {
            style.ok("installed", &target.display().to_string());
            if service::is_installed() {
                crate::commands::install::ensure_system_config(style);
            }
            if let Some(free) = free {
                let path = crate::relaylist::active_path();
                apply_free_to(style, &path, free);
            }
            let service_ok = restart_installed(style, "restarted on the new version");
            refresh_wsl(style);
            if cfg!(windows) || !args.elevated {
                repair_after_update(style, args);
            }
            if service_ok {
                style.blank();
                style.done(
                    &format!("chai v{latest} is installed"),
                    Some("run `chai` to open the menu"),
                );
                ExitCode::SUCCESS
            } else {
                style.hint("run `chai service start` to bring the proxy and DNS back");
                ExitCode::from(1)
            }
        }
        Err(error) => {
            style.err("update", &error);
            ExitCode::from(1)
        }
    }
}

/// Runs the elevated update and repairs the user-level state afterwards.
fn elevate_and_repair(style: &Style, args: &Args, free: Option<bool>) -> ExitCode {
    let code = elevate(style, args, free);
    if code == ExitCode::SUCCESS {
        if let Some(free) = free {
            apply_free_to(style, &crate::config::config_path(), free);
        }
        refresh_wsl(style);
        #[cfg(not(windows))]
        repair_after_update(style, args);
    }
    code
}

/// Writes the free-relay answer into one config file.
fn apply_free_to(style: &Style, path: &Path, free: bool) {
    match relay::apply_free(path, free) {
        Ok(detail) => style.ok("relay", &format!("{detail} · {}", path.display())),
        Err(error) => style.warn("relay", &error),
    }
}

/// Restarts the service after an update, waiting for launchd's unload first.
fn restart_installed(style: &Style, label: &str) -> bool {
    if !service::is_installed() {
        return true;
    }
    let _ = service::stop();
    service::wait_until_inactive();
    service::refresh_tasks(style);
    match service::start() {
        Ok(()) => {
            style.ok("service", label);
            true
        }
        Err(error) => {
            style.err("service", &error);
            false
        }
    }
}

/// After an update, patch, clean stale proxy variables and refresh shell/caches.
fn repair_after_update(style: &Style, args: &Args) {
    style.blank();
    style.section("REPAIRING");
    let config = Config::load();
    let rows = crate::commands::steps::repair_rows(style, args, &config);
    crate::commands::steps::show_rows(style, &rows);
    #[cfg(not(windows))]
    if !service::is_root()
        && let Err(error) = crate::shellenv::write(style, &crate::config::home(), &config)
    {
        style.warn("shell", &error);
    }
}

fn destination() -> PathBuf {
    if service::is_installed() {
        service::binary_path()
    } else {
        std::env::current_exe().unwrap_or_else(|_| service::binary_path())
    }
}

/// The binary replaced by the last update, when there is one.
pub(crate) fn previous_binary() -> Option<PathBuf> {
    let target = destination();
    let name = target.file_name()?.to_string_lossy().into_owned();
    let path = target.with_file_name(format!("{name}.previous"));
    path.exists().then_some(path)
}

/// Copies the binary that is about to be replaced, so an update can be undone.
fn keep_previous(target: &Path) -> Result<(), String> {
    if !target.exists() {
        return Ok(());
    }
    let name = target
        .file_name()
        .map_or_else(|| "chai".into(), |name| name.to_string_lossy().into_owned());
    let previous = target.with_file_name(format!("{name}.previous"));
    std::fs::copy(target, &previous)
        .map(|_| ())
        .map_err(|error| format!("cannot keep {}: {error}", previous.display()))
}

/// Puts the binary from before the last update back and restarts the service.
fn rollback(style: &Style) -> ExitCode {
    let Some(previous) = previous_binary() else {
        style.err("rollback", "no binary from a previous update was kept");
        style.hint("the next `chai update` keeps one before replacing the binary");
        return ExitCode::from(1);
    };
    let target = destination();
    match crate::replace::replace(&previous, &target) {
        Ok(()) => {
            style.ok("rolled back", &target.display().to_string());
            let _ = std::fs::remove_file(&previous);
            if restart_installed(style, "restarted on the previous version") {
                ExitCode::SUCCESS
            } else {
                style.hint("run `chai service start` to bring the proxy and DNS back");
                ExitCode::from(1)
            }
        }
        Err(error) => {
            style.err("rollback", &error);
            ExitCode::from(1)
        }
    }
}

fn apply(
    style: &Style,
    version: &str,
    target: &Path,
    expected_size: Option<u64>,
) -> Result<(), String> {
    let asset = asset_name()?;
    let staging = download::temp_update_dir()?;
    let directory = staging.path();

    let archive = directory.join(asset);
    style.info("download", &format!("{DOWNLOADS}/{asset}"));
    let bytes = crate::ui::spin(style, "downloading the release", || {
        download::download(&format!("{DOWNLOADS}/{asset}"), &archive)
    })?;
    style.ok("download", &format!("{asset} ({bytes} bytes)"));
    download::verify(directory, asset, &archive, expected_size)?;
    style.ok("verify", "size and sha256 match");
    archive::extract(&archive, directory)?;
    style.ok("extract", asset);

    let binary = find_binary(directory, asset)
        .ok_or_else(|| "the archive does not contain the chai binary".to_owned())?;
    keep_previous(target)?;
    crate::replace::replace(&binary, target)?;
    style.ok("binary", &target.display().to_string());
    match service::sync_user_binary(target) {
        Ok(Some(user)) => {
            let detail = format!("user command updated: {}", user.display());
            style.ok("cli", &detail);
        }
        Ok(None) => {}
        Err(error) => style.warn("cli", &error),
    }
    drop(staging);
    style.info("version", &format!("now v{version}"));
    Ok(())
}

fn find_binary(directory: &Path, asset: &str) -> Option<PathBuf> {
    let name = if cfg!(windows) { "chai.exe" } else { "chai" };
    let nested = directory.join(asset.trim_end_matches(".tar.gz").trim_end_matches(".zip"));
    [nested.join(name), directory.join(name)]
        .into_iter()
        .find(|candidate| candidate.is_file())
}

#[cfg(not(windows))]
fn elevate(style: &Style, args: &Args, free: Option<bool>) -> ExitCode {
    let Ok(executable) = std::env::current_exe() else {
        style.err("sudo", "cannot resolve the current executable");
        return ExitCode::from(1);
    };
    let mut command = Command::new("sudo");
    command.arg("--").arg(executable).arg("update").arg("--yes");
    if args.check {
        command.arg("--check");
    }
    if args.no_patch {
        command.arg("--no-patch");
    }
    if let Some(free) = free {
        command.arg(relay::free_arg(free));
    }
    command.arg("--elevated");
    style.info("sudo", "the installed binary needs administrator rights");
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
fn elevate(style: &Style, args: &Args, free: Option<bool>) -> ExitCode {
    let mut forwarded = vec!["update".to_owned(), "--yes".to_owned()];
    if args.check {
        forwarded.push("--check".to_owned());
    }
    if args.no_patch {
        forwarded.push("--no-patch".to_owned());
    }
    if let Some(free) = free {
        forwarded.push(relay::free_arg(free));
    }
    crate::elevate::relaunch(style, &forwarded)
}

fn confirm(style: &Style) -> bool {
    use std::io::{IsTerminal, Write};
    if !std::io::stdin().is_terminal() {
        style.warn("confirm", "not a terminal; pass --yes");
        return false;
    }
    print!("  Install the update? [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

fn asset_name() -> Result<&'static str, String> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Ok("chai-darwin-arm64.tar.gz")
    }
    #[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
    {
        Ok("chai-darwin-x86_64.tar.gz")
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        Ok("chai-linux-arm64.tar.gz")
    }
    #[cfg(all(target_os = "linux", not(target_arch = "aarch64")))]
    {
        Ok("chai-linux-x86_64.tar.gz")
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        Ok("chai-windows-x86_64.zip")
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "linux",
        all(windows, target_arch = "x86_64")
    )))]
    {
        Err(
            "no release asset for this platform; see https://github.com/XopoIII/chai/releases"
                .to_owned(),
        )
    }
}

mod version;

pub(crate) use version::is_newer;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
