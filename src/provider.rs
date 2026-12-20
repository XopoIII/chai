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

/// A command for a tool the operating system ships.
///
/// On Windows an elevated process resolves a bare name through the application
/// directory and the current directory first, so a stray `taskkill.exe` next to
/// the binary would be the one that runs. The `System32` path removes that
/// question; elsewhere the name is returned unchanged and `PATH` decides, which
/// is what every Unix tool expects.
pub(crate) fn system_command(name: &str) -> Command {
    #[cfg(windows)]
    {
        let file = if name.to_ascii_lowercase().ends_with(".exe") {
            name.to_owned()
        } else {
            format!("{name}.exe")
        };
        if let Some(root) = std::env::var_os("SystemRoot") {
            let candidate = PathBuf::from(root).join("System32").join(file);
            if candidate.is_file() {
                return Command::new(candidate);
            }
        }
    }
    Command::new(name)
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
    let mut paths = Vec::new();
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            paths.push(PathBuf::from(local).join("agy").join("bin").join("agy.exe"));
        }
        for home in crate::users::homes() {
            paths.push(home.join(".local").join("bin").join("agy.exe"));
            paths.push(
                home.join("AppData")
                    .join("Local")
                    .join("agy")
                    .join("bin")
                    .join("agy.exe"),
            );
            paths.push(
                home.join("AppData")
                    .join("Local")
                    .join("Microsoft")
                    .join("WinGet")
                    .join("Links")
                    .join("agy.exe"),
            );
        }
    }
    #[cfg(not(windows))]
    {
        for home in crate::users::homes() {
            paths.push(home.join(".local").join("bin").join("agy"));
        }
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
    // Homebrew and other package managers put a symlink in PATH. Patching or
    // backing up the link itself would replace it with a regular file and
    // leave the real binary untouched, so follow the link to its target.
    let path = resolve_link(&path);

    let metadata = std::fs::metadata(&path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(Agy {
        version: version_of(&path),
        size: metadata.len(),
        path,
    })
}

/// Existing `agy` binaries chai can find, the one in effect first.
///
/// Two installations are common after a manual update, a second package
/// manager or a leftover `~/.local/bin` copy: the first one in `PATH` wins and
/// the rest stay invisible until a check runs a different build. Listing them
/// makes the choice explicit instead of silent.
pub(crate) fn installed_paths() -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&path) {
            candidates.push(directory.join("agy"));
            #[cfg(windows)]
            candidates.push(directory.join("agy.exe"));
        }
    }
    candidates.extend(fallback_paths());

    let mut seen = std::collections::BTreeSet::new();
    let mut found = Vec::new();
    for path in candidates {
        if found.len() >= 8 {
            break;
        }
        if !is_executable(&path) {
            continue;
        }
        let path = resolve_link(&path);
        let key = crate::path_resolve::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen.insert(key) {
            continue;
        }
        found.push(path);
    }
    found
}

/// Every `agy` binary chai can find, the one in effect first.
pub(crate) fn installed() -> Vec<Agy> {
    installed_paths()
        .into_iter()
        .map(|path| {
            let size = std::fs::metadata(&path).map_or(0, |metadata| metadata.len());
            Agy {
                version: version_of(&path),
                size,
                path,
            }
        })
        .collect()
}

/// The same copies with metadata only: no binary is executed to ask its version.
///
/// The service runs as SYSTEM and must not run a binary from a user's profile
/// just to learn its version; service-side patching works with the path alone.
pub(crate) fn installed_meta() -> Vec<Agy> {
    installed_paths()
        .into_iter()
        .map(|path| {
            let size = std::fs::metadata(&path).map_or(0, |metadata| metadata.len());
            Agy {
                version: "unknown".to_owned(),
                size,
                path,
            }
        })
        .collect()
}

/// Follows a symlink to the file it names, leaving ordinary paths alone.
fn resolve_link(path: &Path) -> PathBuf {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            crate::path_resolve::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
        }
        _ => path.to_path_buf(),
    }
}

/// Asks one binary for `--version`; `unknown` when it does not answer.
fn version_of(path: &Path) -> String {
    let mut version = "unknown".to_owned();
    if let Ok(output) = Command::new(path).arg("--version").output() {
        let reported = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if !reported.is_empty() {
            version = reported;
        }
    }
    version
}
