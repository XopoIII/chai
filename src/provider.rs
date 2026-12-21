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
fn resolve_link(path: &Path) -> PathBuf {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            crate::path_resolve::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
        }
        _ => path.to_path_buf(),
    }
}

/// Follows a symlink and, when it lands on a known static shell launcher,
/// resolves the launcher to the binary it execs.
fn resolve_launcher(path: &Path) -> PathBuf {
    let linked = resolve_link(path);
    resolve_wrapper(&linked).unwrap_or(linked)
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

/// Extracts the absolute target of a Homebrew two-line command wrapper.
#[cfg(any(target_os = "macos", test))]
fn macos_wrapper_target(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() != 2 || !matches!(lines[0], "#!/bin/bash" | "#!/bin/sh") {
        return None;
    }
    exec_target(lines[1])
}

/// Extracts the absolute target of a Linux static shell launcher.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn linux_wrapper_target(text: &str) -> Option<String> {
    let mut lines = text.lines();
    let shebang = lines.next()?;
    let mut parts = shebang.strip_prefix("#!")?.split_whitespace();
    let interpreter = parts.next()?;
    let program = Path::new(interpreter).file_name()?.to_str()?;
    if !matches!(program, "sh" | "bash") {
        return None;
    }
    if parts.next().is_some_and(|arg| !matches!(arg, "-e" | "-eu")) {
        return None;
    }
    let mut target = None;
    for line in lines {
        let stripped = line.trim();
        if stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        if is_shell_assignment(stripped) {
            continue;
        }
        if target.is_some() {
            return None;
        }
        target = Some(exec_target(stripped)?);
    }
    target
}

/// True when one shell line only assigns environment variables.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn is_shell_assignment(line: &str) -> bool {
    let mut words = line.split_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
    if first == "export" {
        let rest: Vec<&str> = words.collect();
        return !rest.is_empty() && rest.iter().all(|word| valid_assignment(word));
    }
    valid_assignment(first) && words.next().is_none()
}

/// True for `NAME=value` with a shell identifier and no whitespace.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn valid_assignment(word: &str) -> bool {
    let Some((name, _value)) = word.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// Parses `exec <absolute path> "$@"`, the only command a wrapper may run.
#[cfg(any(unix, test))]
fn exec_target(line: &str) -> Option<String> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() != 3 || tokens[0] != "exec" || tokens[2] != "\"$@\"" {
        return None;
    }
    let target = tokens[1];
    if !target.starts_with('/')
        || target
            .chars()
            .any(|ch| matches!(ch, '$' | '`' | '\\' | '\r' | '\n'))
    {
        return None;
    }
    Some(target.to_owned())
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
    fn reads_a_homebrew_command_wrapper() {
        let text = "#!/bin/bash\nexec /opt/homebrew/Caskroom/antigravity-cli/1.6.1-abc/antigravity \"$@\"\n";
        assert_eq!(
            macos_wrapper_target(text).as_deref(),
            Some("/opt/homebrew/Caskroom/antigravity-cli/1.6.1-abc/antigravity")
        );
    }

    #[test]
    fn rejects_unsafe_or_unusual_homebrew_wrappers() {
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\nexec /a/b \"$@\" extra\n"),
            None
        );
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\necho hi\nexec /a/b \"$@\"\n"),
            None
        );
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\nexec /a/$HOME/b \"$@\"\n"),
            None
        );
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\nexec relative/path \"$@\"\n"),
            None
        );
        assert_eq!(macos_wrapper_target("#!/bin/zsh\nexec /a/b \"$@\"\n"), None);
    }

    #[test]
    fn reads_a_linux_shell_wrapper_past_environment_lines() {
        let text = "#!/bin/sh\n# generated\nexport PATH=/usr/local/bin:$PATH\nFOO=bar\nexec /opt/antigravity/agy \"$@\"\n";
        assert_eq!(
            linux_wrapper_target(text).as_deref(),
            Some("/opt/antigravity/agy")
        );
    }

    #[test]
    fn rejects_a_linux_wrapper_with_extra_commands() {
        assert_eq!(
            linux_wrapper_target("#!/bin/sh\nexec /a/b \"$@\"\necho done\n"),
            None
        );
        assert_eq!(
            linux_wrapper_target("#!/usr/bin/env python\nexec /a/b \"$@\"\n"),
            None
        );
    }
}
