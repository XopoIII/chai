//! Locating the `agy` executable and reading its version.

use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(any(unix, test))]
mod wrapper;
#[cfg(all(unix, not(target_os = "macos")))]
use wrapper::linux_wrapper_target;
#[cfg(target_os = "macos")]
use wrapper::macos_wrapper_target;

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
            paths.push(home.join(".gemini").join("bin").join("agy.exe"));
            paths.push(
                home.join(".antigravity")
                    .join("antigravity")
                    .join("bin")
                    .join("agy.exe"),
            );
            paths.push(home.join(".antigravity").join("bin").join("agy.exe"));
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
            paths.push(home.join(".gemini").join("bin").join("agy"));
            paths.push(
                home.join(".antigravity")
                    .join("antigravity")
                    .join("bin")
                    .join("agy"),
            );
            paths.push(home.join(".antigravity").join("bin").join("agy"));
        }
        paths.push(PathBuf::from("/opt/homebrew/bin/agy"));
        paths.push(PathBuf::from("/usr/local/bin/agy"));
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            paths.push(PathBuf::from("/snap/bin/agy"));
            paths.push(PathBuf::from("/usr/bin/agy"));
        }
    }
    paths
}

/// An explicit `AGY_CLI_BIN` override, when it names an executable file.
fn env_binary() -> Option<PathBuf> {
    let value = std::env::var_os("AGY_CLI_BIN")?;
    if value.is_empty() {
        return None;
    }
    let path = PathBuf::from(value);
    is_executable(&path).then_some(path)
}

/// A static shell launcher that Homebrew or a package manager put in PATH.
///
/// Homebrew's cask installs `agy` as a symlink to a two-line bash script under
/// `.homebrew-command-wrappers`; the real Mach-O binary sits beside that
/// directory. Patching the script would find no gates and leave the binary
/// stock, so the launcher is resolved to its literal `exec` target without
/// running it. Anything that does not match the known shape is left alone.
const WRAPPER_MAX_BYTES: u64 = 8 * 1024;

/// Detects `agy`, its version and its size.
pub(crate) fn detect_agy() -> Result<Agy, String> {
    let path = env_binary()
        .or_else(|| which("agy"))
        .or_else(|| {
            fallback_paths()
                .into_iter()
                .find(|path| is_executable(path))
        })
        .ok_or_else(|| "agy not found in PATH".to_owned())?;
    // Homebrew and other package managers put a symlink in PATH. Patching or
    // backing up the link itself would replace it with a regular file and
    // leave the real binary untouched, so follow the link to its target.
    let path = resolve_launcher(&path);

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
    if let Some(path) = std::env::var_os("AGY_CLI_BIN")
        && !path.is_empty()
    {
        candidates.push(PathBuf::from(path));
    }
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
        let path = resolve_launcher(&path);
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
///
/// A Snap command such as `/snap/bin/agy` is a symlink to the generic
/// `/usr/bin/snap` launcher, not to the app binary; following it would point
/// the patch at snapd itself, so the command path is kept as is and the patch
/// refuses the read-only mount by its path.
fn resolve_link(path: &Path) -> PathBuf {
    if crate::path_resolve::readonly_snap(path) {
        return path.to_path_buf();
    }
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            crate::path_resolve::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
        }
        _ => path.to_path_buf(),
    }
}

/// Follows a symlink and, when it lands on a known static shell launcher,
/// resolves the launcher to the binary it execs. A launcher that is not a
/// native binary falls back to a `<launcher>.real` sibling when one exists.
fn resolve_launcher(path: &Path) -> PathBuf {
    let linked = resolve_link(path);
    if let Some(wrapper) = resolve_wrapper(&linked) {
        return wrapper;
    }
    if !is_native_binary(&linked)
        && let Some(real) = real_binary_sibling(&linked)
    {
        return real;
    }
    linked
}

/// The `<name>.real` sibling some wrappers keep beside the launcher script.
fn real_binary_sibling(path: &Path) -> Option<PathBuf> {
    let mut name = path.as_os_str().to_os_string();
    name.push(".real");
    let sibling = PathBuf::from(name);
    is_native_binary(&sibling).then_some(sibling)
}

/// True for an ELF, PE or Mach-O file, read from its magic bytes only.
fn is_native_binary(path: &Path) -> bool {
    use std::io::Read as _;
    let mut header = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok_and(|()| {
            matches!(
                header,
                [0x7f, b'E', b'L', b'F']
                    | [b'M', b'Z', ..]
                    | [0xcf, 0xfa, 0xed, 0xfe]
                    | [0xce, 0xfa, 0xed, 0xfe]
                    | [0xfe, 0xed, 0xfa, 0xcf]
                    | [0xfe, 0xed, 0xfa, 0xce]
                    | [0xca, 0xfe, 0xba, 0xbe]
                    | [0xbe, 0xba, 0xfe, 0xca]
                    | [0xca, 0xfe, 0xba, 0xbf]
                    | [0xbf, 0xba, 0xfe, 0xca]
            )
        })
}

/// Resolves a Homebrew or Linux shell wrapper to its literal exec target.
fn resolve_wrapper(path: &Path) -> Option<PathBuf> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > WRAPPER_MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if !bytes.starts_with(b"#!") {
        return None;
    }
    let text = std::str::from_utf8(&bytes).ok()?;
    #[cfg(target_os = "macos")]
    {
        if path.parent()?.file_name()?.to_str()? != ".homebrew-command-wrappers" {
            return None;
        }
        let target = PathBuf::from(macos_wrapper_target(text)?);
        let resolved = crate::path_resolve::canonicalize(&target).ok()?;
        let expected = path.parent()?.parent()?;
        if resolved.parent()? != expected || !is_macho(&resolved) {
            return None;
        }
        Some(resolved)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let target = PathBuf::from(linux_wrapper_target(text)?);
        let resolved = crate::path_resolve::canonicalize(&target).ok()?;
        if resolved == path || !is_elf(&resolved) {
            return None;
        }
        Some(resolved)
    }
    #[cfg(not(unix))]
    {
        let _ = (path, text);
        None
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn is_elf(path: &Path) -> bool {
    use std::io::Read as _;
    let mut header = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok_and(|()| header == *b"\x7fELF")
}

#[cfg(target_os = "macos")]
fn is_macho(path: &Path) -> bool {
    use std::io::Read as _;
    let mut header = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok_and(|()| {
            matches!(
                header,
                [0xcf, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe] | [0xca, 0xfe, 0xba, 0xbf]
            )
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launcher_script_falls_back_to_its_real_sibling() {
        let dir = std::env::temp_dir().join(format!("chai-provider-real-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let launcher = dir.join("agy");
        let real = dir.join("agy.real");
        std::fs::write(&launcher, b"#!/bin/sh\nexec \"$0.real\" \"$@\"\n").expect("launcher");
        std::fs::write(&real, b"\x7fELF").expect("real");
        assert_eq!(resolve_launcher(&launcher), real);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fallback_paths_cover_the_extra_install_locations() {
        let paths = fallback_paths();
        assert!(paths.iter().any(|path| {
            path.ends_with(Path::new(".gemini").join("bin").join("agy"))
                || path.ends_with(Path::new(".gemini").join("bin").join("agy.exe"))
        }));
        assert!(paths.iter().any(|path| {
            path.ends_with(
                Path::new(".antigravity")
                    .join("antigravity")
                    .join("bin")
                    .join("agy"),
            ) || path.ends_with(
                Path::new(".antigravity")
                    .join("antigravity")
                    .join("bin")
                    .join("agy.exe"),
            )
        }));
        #[cfg(all(unix, not(target_os = "macos")))]
        assert!(paths.contains(&PathBuf::from("/snap/bin/agy")));
    }
}
