//! Discovery of every Antigravity language server on this machine.

use std::path::{Path, PathBuf};

use super::Target;

/// Files smaller than this are not the language server.
const MIN_SIZE: u64 = 10_000_000;

pub(crate) fn targets() -> Vec<Target> {
    collect(true)
}

/// Language servers on the local filesystem only.
///
/// The running service polls this list; skipping the WSL copies avoids
/// spawning `wsl.exe` and touching `\\wsl.localhost` on every poll.
pub(crate) fn local_targets() -> Vec<Target> {
    collect(false)
}

fn collect(include_wsl: bool) -> Vec<Target> {
    let candidates = local_candidates();
    #[cfg(windows)]
    let candidates = {
        let mut candidates = candidates;
        if include_wsl {
            candidates.extend(wsl_paths());
        }
        candidates
    };
    #[cfg(not(windows))]
    let _ = include_wsl;
    targets_from(candidates)
}

/// Local targets only: the Windows service polls these every half minute.
fn local_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(windows)]
    candidates.extend(windows_paths());
    #[cfg(target_os = "macos")]
    {
        candidates.extend(macos_paths());
        candidates.extend(server_bin_dirs(
            Path::new("/Applications"),
            "language_server",
        ));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        candidates.extend(linux_paths());
    }
    for home in crate::users::homes() {
        candidates.extend(server_bin_dirs(
            &home.join("Applications"),
            "language_server",
        ));
        // The layout a server install and a WSL/Remote-SSH extension use: one
        // directory per version under `~/.antigravity-server/bin`. The insiders
        // flavour keeps its own directory and carries the same binary.
        for root in installed_server_bins(&home) {
            candidates.extend(server_bin_dirs(&root, "language_server"));
        }
        candidates.extend(extension_paths(&home));
        candidates.extend(extension_hub_paths(&home));
    }
    candidates
}

/// The WSL-side targets alone, for the service's slower re-patch pass.
///
/// Kept apart from [`local_targets`] so the half-minute poll never spawns
/// `wsl.exe`; the service scans running distributions on its own interval.
pub(crate) fn wsl_targets() -> Vec<Target> {
    #[cfg(windows)]
    {
        targets_from(wsl_paths())
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

fn targets_from(candidates: Vec<PathBuf>) -> Vec<Target> {
    let mut seen = std::collections::BTreeSet::new();
    let mut found = Vec::new();
    for path in candidates {
        let path = prefer_real_binary(path);
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if !metadata.is_file() || metadata.len() < MIN_SIZE {
            continue;
        }
        // A symlinked copy must be patched through its target; replacing the
        // link itself would leave the real binary stock.
        let resolved = match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                crate::path_resolve::canonicalize(&path).unwrap_or_else(|_| path.clone())
            }
            _ => path.clone(),
        };
        let key = crate::path_resolve::canonicalize(&resolved).unwrap_or_else(|_| resolved.clone());
        if !seen.insert(key) {
            continue;
        }
        found.push(Target {
            version: version_of(&path),
            size: metadata.len(),
            path: resolved,
        });
    }
    found
}

/// `%LOCALAPPDATA%\Programs\*\resources\bin\language_server.exe`.
#[cfg(windows)]
fn windows_paths() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for local in crate::users::local_app_data_dirs() {
        let programs = local.join("Programs");
        let Ok(entries) = std::fs::read_dir(&programs) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !name.contains("antigravity") {
                continue;
            }
            found.push(
                entry
                    .path()
                    .join("resources")
                    .join("bin")
                    .join("language_server.exe"),
            );
        }
    }
    found
}

/// The WSL copies: server bins under the root and ordinary home directories,
/// the extension backend `~/.gemini/bin/agy`, extension folders, and the
/// ordinary Linux install prefixes inside the distribution.
///
/// Windows reaches them over `\\wsl.localhost`, which is slower than a local
/// disk but works without a helper inside the distribution. Both the default
/// root account and ordinary home directories are scanned.
///
/// Only running distributions are read: touching `\\wsl.localhost` starts a
/// stopped one.
#[cfg(windows)]
fn wsl_paths() -> Vec<PathBuf> {
    let Ok(distros) = crate::wsl::running_distros() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for distro in distros {
        let root = PathBuf::from(format!(r"\\wsl.localhost\{distro}\root"));
        found.extend(wsl_root_candidates(&root));
    }
    found
}

/// Candidates below one WSL root, addressed through its `\\wsl.localhost` path.
#[cfg(any(windows, test))]
fn wsl_root_candidates(root: &Path) -> Vec<PathBuf> {
    let mut found = wsl_home_candidates(root);
    for relative in [
        "opt/antigravity/resources/bin/language_server",
        "opt/Antigravity/resources/bin/language_server",
        "usr/share/antigravity/resources/bin/language_server",
        "snap/antigravity/current/resources/bin/language_server",
        "var/lib/snapd/snap/antigravity/current/resources/bin/language_server",
    ] {
        found.push(root.join(relative));
    }
    let home = root.join("home");
    if let Ok(users) = std::fs::read_dir(&home) {
        for user in users.flatten() {
            if user.path().is_dir() {
                found.extend(wsl_home_candidates(&user.path()));
            }
        }
    }
    found
}

/// Every patcher target inside one WSL account's home.
#[cfg(any(windows, test))]
fn wsl_home_candidates(home: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for root in installed_server_bins(home) {
        found.extend(server_bin_dirs(&root, "language_server"));
    }
    found.extend(extension_hub_paths(home));
    found.extend(extension_paths(home));
    found
}

/// The `bin` directories of the stable, insiders and Remote-SSH hub server installs.
fn installed_server_bins(home: &Path) -> Vec<PathBuf> {
    [
        "antigravity-server",
        "antigravity-server-insiders",
        "antigravity-hub-server",
    ]
    .iter()
    .map(|name| home.join(format!(".{name}")).join("bin"))
    .collect()
}

/// Each `bin` directory holds one `language_server` per app version.
fn server_bin_dirs(bin: &Path, name: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(versions) = std::fs::read_dir(bin) else {
        return found;
    };
    for version in versions.flatten() {
        found.push(version.path().join(name));
    }
    found
}

/// Language servers bundled with the Antigravity extension for VS Code-family
/// editors and with Remote-SSH server installs.
fn extension_paths(home: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for root in [
        ".vscode/extensions",
        ".vscode-insiders/extensions",
        ".vscode-server/extensions",
        ".vscode-server-insiders/extensions",
        ".cursor/extensions",
        ".windsurf/extensions",
        ".vscodium/extensions",
    ] {
        collect_extension_root(&home.join(root), &mut found);
    }
    for server in [".vscode-server", ".vscode-server-insiders"] {
        let bin = home.join(server).join("bin");
        let Ok(entries) = std::fs::read_dir(bin) else {
            continue;
        };
        for entry in entries.flatten() {
            collect_extension_root(&entry.path().join("extensions"), &mut found);
        }
    }
    found
}

/// The extension backend: `~/.gemini/bin/agy`, run with `--hub`.
///
/// The extension downloads its own `agy` copy and serves its web UI from it.
/// It carries the same same-length gate literals as the language server, so
/// the literal rename covers it too; an unrecognised build stays untouched.
fn extension_hub_paths(home: &Path) -> Vec<PathBuf> {
    let bin = home.join(".gemini").join("bin");
    let mut found = vec![bin.join("agy")];
    if cfg!(windows) {
        found.push(bin.join("agy.exe"));
    }
    found
}

fn collect_extension_root(root: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !name.contains("antigravity") && !name.starts_with("google.antigravity") {
            continue;
        }
        collect_servers(&entry.path(), 5, found);
    }
}

fn collect_servers(dir: &Path, depth: u8, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if depth > 0 && !matches!(name.as_str(), "node_modules" | ".git") {
                collect_servers(&path, depth - 1, found);
            }
            continue;
        }
        if file_type.is_file() && is_server_name(&entry.file_name().to_string_lossy()) {
            found.push(path);
        }
    }
}

fn is_server_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if !lower.starts_with("language_server") {
        return false;
    }
    let is_bin = ends_with_ascii(&lower, ".bin") || ends_with_ascii(&lower, ".bin.exe");
    let is_exe = Path::new(&lower)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    is_bin || is_exe || !lower.contains('.')
}

/// ASCII case-insensitive suffix check on an already lower-cased name.
fn ends_with_ascii(lower: &str, suffix: &str) -> bool {
    lower.len() >= suffix.len()
        && lower.as_bytes()[lower.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

/// The compiled `.bin` sibling of a language-server wrapper, when the name is
/// not already a `.bin`.
fn bin_sibling(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let lower = name.to_ascii_lowercase();
    if ends_with_ascii(&lower, ".bin") || ends_with_ascii(&lower, ".bin.exe") {
        return None;
    }
    let sibling = if ends_with_ascii(&lower, ".exe") {
        format!("{}.bin.exe", &name[..name.len() - 4])
    } else {
        format!("{name}.bin")
    };
    Some(path.with_file_name(sibling))
}

/// Prefers the real `.bin` binary when a build ships a wrapper beside it.
fn prefer_real_binary(path: PathBuf) -> PathBuf {
    if let Some(sibling) = bin_sibling(&path)
        && sibling.is_file()
    {
        return sibling;
    }
    path
}

#[cfg(target_os = "macos")]
fn macos_paths() -> Vec<PathBuf> {
    let mut found = vec![
        PathBuf::from("/Applications/Antigravity.app/Contents/Resources/bin/language_server"),
        PathBuf::from("/Applications/Antigravity IDE.app/Contents/Resources/bin/language_server"),
    ];
    for home in crate::users::homes() {
        found
            .push(home.join("Applications/Antigravity.app/Contents/Resources/bin/language_server"));
    }
    found
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_paths() -> Vec<PathBuf> {
    let mut found = vec![
        PathBuf::from("/opt/antigravity/resources/bin/language_server"),
        PathBuf::from("/opt/Antigravity/resources/bin/language_server"),
        PathBuf::from("/usr/share/antigravity/resources/bin/language_server"),
    ];
    // Snap mounts are read-only; discovery lists them so `chai patch status`
    // and `apply` can name the install, and apply refuses it with a clear
    // message instead of a raw write error.
    for root in [
        "/snap/antigravity/current",
        "/snap/antigravity/current/usr/share/antigravity",
        "/var/lib/snapd/snap/antigravity/current",
        "/var/lib/snapd/snap/antigravity/current/usr/share/antigravity",
    ] {
        found.push(PathBuf::from(root).join("resources/bin/language_server"));
    }
    if let Some(local) = std::env::var_os("XDG_DATA_HOME") {
        found.push(
            PathBuf::from(local)
                .join("antigravity")
                .join("resources/bin/language_server"),
        );
    }
    for home in crate::users::homes() {
        for name in ["Antigravity", "antigravity", "Antigravity-x64"] {
            found.push(
                home.join("Applications")
                    .join(name)
                    .join("resources/bin/language_server"),
            );
        }
    }
    for root in path_app_roots() {
        found.push(root.join("resources/bin/language_server"));
    }
    found
}

/// Install roots of Antigravity launchers found in `PATH` on Linux.
#[cfg(all(unix, not(target_os = "macos")))]
fn path_app_roots() -> Vec<PathBuf> {
    let Some(path) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    let mut roots = Vec::new();
    for directory in std::env::split_paths(&path) {
        for name in ["antigravity-app", "antigravity", "antigravity-ide"] {
            let candidate = directory.join(name);
            if !candidate.is_file() {
                continue;
            }
            let resolved = crate::path_resolve::canonicalize(&candidate).unwrap_or(candidate);
            if let Some(root) = resolved.parent() {
                roots.push(root.to_path_buf());
            }
        }
    }
    roots
}

/// The version shown to the user: the version directory, then the app's
/// `app.asar` `package.json`, or `unknown`.
fn version_of(path: &Path) -> String {
    if let Some(name) = path
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| name != "bin" && name != "resources")
    {
        return name;
    }
    asar_version(path).unwrap_or_else(|| "unknown".to_owned())
}

/// Reads the version from the `app.asar` beside a bundled language server.
///
/// The app layout is `<root>/resources/bin/language_server` on Linux and
/// Windows and `<App>.app/Contents/Resources/bin/language_server` on macOS;
/// in both cases the archive is one level above `bin`.
fn asar_version(server: &Path) -> Option<String> {
    let resources = server.parent()?.parent()?;
    crate::asar::package_version(&resources.join("app.asar"))
}

#[cfg(test)]
#[path = "discover_tests.rs"]
mod tests;
