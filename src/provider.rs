//! Locating the `agy` executable and reading its version.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A detected Antigravity CLI installation.
#[derive(Debug)]
pub(crate) struct Agy {
    pub(crate) path: PathBuf,
    pub(crate) version: String,
    pub(crate) size: u64,
}

/// Returns true when a command exists in `PATH`.
pub(crate) fn has_cmd(name: &str) -> bool {
    which(name).is_some()
}

/// Finds an executable in `PATH`.
pub(crate) fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let with_extension = directory.join(format!("{name}.exe"));
            if is_executable(&with_extension) {
                return Some(with_extension);
            }
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    executable_mode(&metadata)
}

#[cfg(unix)]
fn executable_mode(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable_mode(_metadata: &std::fs::Metadata) -> bool {
    true
}

fn fallback_paths() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(PathBuf::default, PathBuf::from);
    let mut paths = Vec::new();
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            paths.push(PathBuf::from(local).join("agy").join("bin").join("agy.exe"));
        }
        paths.push(home.join(".local").join("bin").join("agy.exe"));
    }
    #[cfg(not(windows))]
    {
        paths.push(home.join(".local").join("bin").join("agy"));
        paths.push(PathBuf::from("/opt/homebrew/bin/agy"));
        paths.push(PathBuf::from("/usr/local/bin/agy"));
    }
    paths
}

/// Detects `agy`, its version and its size.
pub(crate) fn detect_agy() -> Result<Agy, String> {
    let path = which("agy")
        .or_else(|| {
            fallback_paths()
                .into_iter()
                .find(|path| is_executable(path))
        })
        .ok_or_else(|| "agy not found in PATH".to_owned())?;

    let metadata = std::fs::metadata(&path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let size = metadata.len();
    let mut version = "unknown".to_owned();
    if let Ok(output) = Command::new(&path).arg("--version").output() {
        let reported = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if !reported.is_empty() {
            version = reported;
        }
    }
    Ok(Agy {
        path,
        version,
        size,
    })
}
