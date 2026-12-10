//! Discovery of every Antigravity language server on this machine.

use std::path::{Path, PathBuf};

use super::Target;

/// Files smaller than this are not the language server.
const MIN_SIZE: u64 = 10_000_000;

pub(crate) fn targets() -> Vec<Target> {
    let mut candidates = Vec::new();
    #[cfg(windows)]
    {
        candidates.extend(windows_paths());
        candidates.extend(wsl_paths());
    }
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
    candidates.extend(server_bin_dirs(
        &home_dir().join("Applications"),
        "language_server",
    ));

    let mut seen = std::collections::BTreeSet::new();
    let mut found = Vec::new();
    for path in candidates {
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if !metadata.is_file() || metadata.len() < MIN_SIZE {
            continue;
        }
        let key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen.insert(key) {
            continue;
        }
        found.push(Target {
            version: version_of(&path),
            size: metadata.len(),
            path,
        });
    }
    found
}

/// `%LOCALAPPDATA%\Programs\*\resources\bin\language_server.exe`.
#[cfg(windows)]
fn windows_paths() -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return found;
    };
    let programs = PathBuf::from(local).join("Programs");
    let Ok(entries) = std::fs::read_dir(&programs) else {
        return found;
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
        found.extend(server_bin_dirs(
            &root.join(".antigravity-server").join("bin"),
            "language_server",
        ));
        let home = PathBuf::from(format!(r"\\wsl.localhost\{distro}\home"));
        if let Ok(users) = std::fs::read_dir(&home) {
            for user in users.flatten() {
                found.extend(server_bin_dirs(
                    &user.path().join(".antigravity-server").join("bin"),
                    "language_server",
                ));
            }
        }
    }
    found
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
    vec![
        PathBuf::from("/Applications/Antigravity.app/Contents/Resources/bin/language_server"),
        home_dir().join("Applications/Antigravity.app/Contents/Resources/bin/language_server"),
        PathBuf::from("/Applications/Antigravity IDE.app/Contents/Resources/bin/language_server"),
    ]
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

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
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
