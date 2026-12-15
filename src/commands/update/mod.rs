//! `chai update`: check GitHub releases and replace the binary.

mod archive;
mod state;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::cli::Args;
use crate::config::{self, Config};
use crate::service;
use crate::sha256;
use crate::ui::Style;
use state::now;
pub(crate) use state::{due, last_check_secs, last_failure, mark_checked, note_failure};

const API: &str = "https://api.github.com/repos/XopoIII/chai/releases/latest";
const DOWNLOADS: &str = "https://github.com/XopoIII/chai/releases/latest/download";

/// How long a checked tag stays usable without touching the network.
const CACHE_TTL_SECS: u64 = 6 * 60 * 60;

fn cache_file() -> PathBuf {
    config::data_dir().join("latest-release.tsv")
}

fn write_cache(tag: &str) {
    let path = cache_file();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, format!("{tag}\t{}\n", now()));
}

fn read_cache(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let line = text.lines().next()?;
    let mut parts = line.trim().split('\t');
    let tag = parts.next()?.trim().to_owned();
    let stamp = parts.next()?.trim().parse::<u64>().ok()?;
    if tag.is_empty() || now().saturating_sub(stamp) > CACHE_TTL_SECS {
        return None;
    }
    Some(tag)
}

/// A newer version found by a previous check, without using the network.
pub(crate) fn available() -> Option<String> {
    for path in [
        config::system_data_dir().join("latest-release.tsv"),
        cache_file(),
    ] {
        if let Some(tag) = read_cache(&path) {
            let version = tag.trim_start_matches(['v', 'V']).to_owned();
            if is_newer(&version, env!("CARGO_PKG_VERSION")) {
                return Some(version);
            }
        }
    }
    None
}

/// Replaces the installed binary with the newest release; used by the service.
pub(crate) fn service_update(style: &Style) -> Result<bool, String> {
    if managed_by_brew() {
        return Ok(false);
    }
    let current = env!("CARGO_PKG_VERSION");
    let latest = latest_tag()?.trim_start_matches(['v', 'V']).to_owned();
    if !is_newer(&latest, current) {
        return Ok(false);
    }
    apply(style, &latest, &service::binary_path())?;
    Ok(true)
}

/// Refreshes the cached release when it is stale; used by the service.
pub(crate) fn refresh_if_due() -> Option<String> {
    if let Some(tag) = read_cache(&cache_file())
        .or_else(|| read_cache(&config::system_data_dir().join("latest-release.tsv")))
    {
        return Some(tag);
    }
    latest_tag().ok()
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
    let latest = match latest_tag() {
        Ok(tag) => tag.trim_start_matches(['v', 'V']).to_owned(),
        Err(error) => {
            style.err("update", &error);
            if !crate::provider::has_cmd("curl") {
                style.hint("curl is required to reach GitHub");
            }
            return ExitCode::from(1);
        }
    };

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

    if service::is_installed() && !service::is_root() {
        let code = elevate(style, args);
        if code == ExitCode::SUCCESS {
            refresh_wsl(style);
            #[cfg(not(windows))]
            repair_after_update(style, args);
        }
        return code;
    }

    let target = destination();
    match apply(style, &latest, &target) {
        Ok(()) => {
            style.ok("installed", &target.display().to_string());
            if service::is_installed() {
                crate::commands::install::ensure_system_config(style);
                let _ = service::stop();
                service::refresh_tasks(style);
                match service::start() {
                    Ok(()) => style.ok("service", "restarted on the new version"),
                    Err(error) => style.warn("service", &error),
                }
            }
            refresh_wsl(style);
            if cfg!(windows) || !args.elevated {
                repair_after_update(style, args);
            }
            style.blank();
            style.done(
                &format!("chai v{latest} is installed"),
                Some("run `chai` to open the menu"),
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            style.err("update", &error);
            ExitCode::from(1)
        }
    }
}

/// After an update, fix everything `doctor` can attribute to chai: patch every
/// CLI and language-server copy, remove stale persistent proxy variables and
/// refresh the user-level list cache.
fn repair_after_update(style: &Style, args: &Args) {
    style.blank();
    style.section("REPAIRING");
    let config = Config::load();
    let rows = crate::commands::steps::repair_rows(style, args, &config);
    crate::commands::steps::show_rows(style, &rows);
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
            if service::is_installed() {
                let _ = service::stop();
                service::refresh_tasks(style);
                match service::start() {
                    Ok(()) => style.ok("service", "restarted on the previous version"),
                    Err(error) => style.warn("service", &error),
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            style.err("rollback", &error);
            ExitCode::from(1)
        }
    }
}

fn apply(style: &Style, version: &str, target: &Path) -> Result<(), String> {
    let asset = asset_name()?;
    let directory = std::env::temp_dir().join(format!("chai-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("cannot create {}: {error}", directory.display()))?;

    let archive = directory.join(asset);
    style.info("download", &format!("{DOWNLOADS}/{asset}"));
    crate::ui::spin(style, "downloading the release", || {
        download(&format!("{DOWNLOADS}/{asset}"), &archive)
    })?;
    style.ok("download", asset);
    verify(&directory, asset, &archive)?;
    style.ok("verify", "sha256 matches");
    archive::extract(&archive, &directory)?;
    style.ok("extract", asset);

    let binary = find_binary(&directory, asset)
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
    let _ = std::fs::remove_dir_all(&directory);
    style.info("version", &format!("now v{version}"));
    Ok(())
}

fn download(url: &str, path: &Path) -> Result<(), String> {
    let status = Command::new("curl")
        .args(["-fsSL", "--max-time", "120", url, "-o"])
        .arg(path)
        .status()
        .map_err(|error| format!("cannot run curl: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cannot download {url}"))
    }
}

fn verify(directory: &Path, asset: &str, archive: &Path) -> Result<(), String> {
    let sums = directory.join("checksums.txt");
    if download(&format!("{DOWNLOADS}/checksums.txt"), &sums).is_err() {
        return Err("cannot download checksums.txt".to_owned());
    }
    let text = std::fs::read_to_string(&sums)
        .map_err(|error| format!("cannot read checksums: {error}"))?;
    let expected = text
        .lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            let hash = parts.next()?;
            let name = parts.next()?.trim_start_matches('*');
            (name == asset).then(|| hash.to_owned())
        })
        .ok_or_else(|| format!("checksums.txt has no entry for {asset}"))?;
    let actual =
        sha256::file_hex(archive).map_err(|error| format!("cannot hash the download: {error}"))?;
    if expected == actual {
        Ok(())
    } else {
        Err(format!(
            "checksum mismatch for {asset}: expected {expected}, got {actual}"
        ))
    }
}

fn find_binary(directory: &Path, asset: &str) -> Option<PathBuf> {
    let name = if cfg!(windows) { "chai.exe" } else { "chai" };
    let nested = directory.join(asset.trim_end_matches(".tar.gz").trim_end_matches(".zip"));
    [nested.join(name), directory.join(name)]
        .into_iter()
        .find(|candidate| candidate.is_file())
}

#[cfg(not(windows))]
fn elevate(style: &Style, args: &Args) -> ExitCode {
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
fn elevate(style: &Style, args: &Args) -> ExitCode {
    let mut forwarded = vec!["update".to_owned(), "--yes".to_owned()];
    if args.check {
        forwarded.push("--check".to_owned());
    }
    if args.no_patch {
        forwarded.push("--no-patch".to_owned());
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

fn latest_tag() -> Result<String, String> {
    let output = Command::new("curl")
        .args(["-fsSL", "--max-time", "20", API])
        .output()
        .map_err(|error| format!("cannot run curl: {error}"))?;
    if !output.status.success() {
        return Err(format!("GitHub returned {}", output.status));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let start = text
        .find("\"tag_name\"")
        .ok_or_else(|| "the release response has no tag".to_owned())?;
    let rest = &text[start..];
    let colon = rest
        .find(':')
        .ok_or_else(|| "malformed release response".to_owned())?;
    let rest = rest[colon + 1..].trim_start();
    let rest = rest
        .strip_prefix('"')
        .ok_or_else(|| "malformed release tag".to_owned())?;
    let end = rest
        .find('"')
        .ok_or_else(|| "malformed release tag".to_owned())?;
    let tag = rest[..end].to_owned();
    write_cache(&tag);
    Ok(tag)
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
mod tests {
    use super::*;

    #[test]
    fn the_binary_about_to_be_replaced_is_kept_next_to_it() {
        let dir = std::env::temp_dir().join(format!("chai-previous-{}", std::process::id()));
        assert!(std::fs::create_dir_all(&dir).is_ok());
        let target = dir.join("chai-test");
        assert!(std::fs::write(&target, b"old").is_ok());
        assert!(keep_previous(&target).is_ok());
        let previous = dir.join("chai-test.previous");
        assert_eq!(std::fs::read(&previous).ok(), Some(b"old".to_vec()));
        let _ = std::fs::remove_file(&target);
        let _ = std::fs::remove_file(&previous);
        let _ = std::fs::remove_dir(&dir);
    }
}
