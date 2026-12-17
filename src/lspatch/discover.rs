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
    let mut candidates = Vec::new();
    #[cfg(windows)]
    {
        candidates.extend(windows_paths());
        if include_wsl {
            candidates.extend(wsl_paths());
        }
    }
    #[cfg(not(windows))]
    let _ = include_wsl;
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
    }

    let mut seen = std::collections::BTreeSet::new();
    let mut found = Vec::new();
    for path in candidates {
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
                std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone())
            }
            _ => path.clone(),
        };
        let key = std::fs::canonicalize(&resolved).unwrap_or_else(|_| resolved.clone());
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

/// The WSL copies: `~/.antigravity-server/bin/<version>/language_server`.
///
/// Windows reaches them over `\\wsl.localhost`, which is slower than a local
/// disk but works without a helper inside the distribution. Both the default
/// root account and ordinary home directories are scanned.
#[cfg(windows)]
fn wsl_paths() -> Vec<PathBuf> {
    let Ok(distros) = crate::wsl::distros() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for distro in distros {
        let root = PathBuf::from(format!(r"\\wsl.localhost\{distro}\root"));
        for bin in installed_server_bins(&root) {
            found.extend(server_bin_dirs(&bin, "language_server"));
        }
        let home = PathBuf::from(format!(r"\\wsl.localhost\{distro}\home"));
        if let Ok(users) = std::fs::read_dir(&home) {
            for user in users.flatten() {
                for bin in installed_server_bins(&user.path()) {
                    found.extend(server_bin_dirs(&bin, "language_server"));
                }
            }
        }
    }
    found
}

/// The `bin` directories of the stable and the insiders server install.
fn installed_server_bins(home: &Path) -> Vec<PathBuf> {
    ["antigravity-server", "antigravity-server-insiders"]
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
    if let Some(local) = std::env::var_os("XDG_DATA_HOME") {
        found.push(
            PathBuf::from(local)
                .join("antigravity")
                .join("resources/bin/language_server"),
        );
    }
    found
}

/// The version shown to the user: the version directory, or `unknown`.
fn version_of(path: &Path) -> String {
    path.parent()
        .and_then(Path::file_name)
        .filter(|name| {
            let name = name.to_string_lossy();
            name != "bin" && name != "resources"
        })
        .map_or_else(
            || "unknown".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_install_layout_covers_the_insiders_flavour() {
        let bins = installed_server_bins(Path::new("/home/user"));
        assert_eq!(bins.len(), 2);
        assert!(bins[0].ends_with(".antigravity-server/bin"));
        assert!(bins[1].ends_with(".antigravity-server-insiders/bin"));
    }

    #[test]
    fn a_version_directory_names_the_version() {
        let path = Path::new("/home/user/.antigravity-server/bin/2.39.0/language_server");
        assert_eq!(version_of(path), "2.39.0");
        assert_eq!(
            version_of(Path::new("/opt/Antigravity/resources/bin")),
            "unknown"
        );
    }
}
