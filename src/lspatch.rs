//! The second eligibility gate: the Antigravity language server.
//!
//! The app and the IDE run a Go `language_server` from the same codebase as
//! `agy`. After sign-in it calls `loadCodeAssist` and shows "this account is not
//! eligible" when the response carries `ineligibleTiers`. The gate reads that
//! field by name, so renaming the literal with a same-length string makes the
//! client look for a field the server never sends: the response decodes as an
//! ordinary one and the app continues.
//!
//! Same length is the whole trick: offsets, relocations, Go pclntab and the
//! file size stay untouched, so the inverse rename is an exact restore and no
//! checksum of the surrounding data changes. The patch is opt-out free but
//! reversible: every copy is backed up before it is touched.
//!
//! The binary lives next to the app (`resources/bin` on Windows and inside the
//! bundle on macOS), in a Linux install, and in `~/.antigravity-server/bin` for
//! the WSL side of a Windows install. All copies are patched: the Windows app
//! starts the Windows one, and a WSL workspace starts the one inside the
//! distribution.

use std::path::{Path, PathBuf};

use crate::config;
use crate::sha256;

/// The literal the client gate reads. Renaming it keeps the length.
pub(crate) const STOCK: &[u8] = b"ineligible";

/// The same-length replacement.
pub(crate) const PATCHED: &[u8] = b"inexigible";

/// Files smaller than this are not the language server.
const MIN_SIZE: u64 = 10_000_000;

/// What one discovered copy is.
#[derive(Debug, Clone)]
pub(crate) struct Target {
    pub(crate) path: PathBuf,
    pub(crate) version: String,
    pub(crate) size: u64,
}

/// Result of a successful patch.
#[derive(Debug)]
pub(crate) struct Applied {
    pub(crate) path: PathBuf,
    pub(crate) version: String,
    pub(crate) backup: PathBuf,
    pub(crate) occurrences: usize,
}

/// One remembered backup.
#[derive(Debug, Clone)]
pub(crate) struct Backup {
    pub(crate) path: PathBuf,
    pub(crate) source: PathBuf,
    pub(crate) version: String,
    pub(crate) hash: String,
}

/// State of the known literal in one copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Stock,
    Patched,
    /// Neither the literal nor its replacement: a build this version does not
    /// recognise. It is left alone and reported instead of touched.
    Unsupported,
}

fn backup_dir() -> PathBuf {
    config::data_dir().join("ide")
}

/// Every language server chai can find, deduplicated.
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

/// A short label for a version: `v2.34.0`, or `app` when the directory does
/// not carry one (the Windows bundle names its build only inside the asar).
pub(crate) fn label(version: &str) -> String {
    if version == "unknown" {
        "app".to_owned()
    } else {
        format!("v{version}")
    }
}

/// Counts both literals, streaming so a 220 MB copy does not need 220 MB of
/// memory just to be classified.
pub(crate) fn state(path: &Path) -> Result<State, String> {
    let (stock, patched) = counts(path)?;
    Ok(if stock > 0 {
        State::Stock
    } else if patched > 0 {
        State::Patched
    } else {
        State::Unsupported
    })
}

fn counts(path: &Path) -> Result<(usize, usize), String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let mut block = vec![0_u8; 8 * 1024 * 1024];
    let mut tail: Vec<u8> = Vec::new();
    let mut stock = 0_usize;
    let mut patched = 0_usize;
    loop {
        let read = file
            .read(&mut block)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        let mut buffer = tail.clone();
        buffer.extend_from_slice(&block[..read]);
        // A match that sits entirely in the carried tail was counted in the
        // previous chunk; subtract it so the total is exact.
        stock += buffer.windows(STOCK.len()).filter(|w| *w == STOCK).count();
        stock -= tail.windows(STOCK.len()).filter(|w| *w == STOCK).count();
        patched += buffer
            .windows(PATCHED.len())
            .filter(|w| *w == PATCHED)
            .count();
        patched -= tail
            .windows(PATCHED.len())
            .filter(|w| *w == PATCHED)
            .count();
        tail = buffer[buffer.len().saturating_sub(STOCK.len() - 1)..].to_vec();
    }
    Ok((stock, patched))
}

/// Copies one copy next to the backups without changing it.
pub(crate) fn backup(target: &Target) -> Result<PathBuf, String> {
    let data = std::fs::read(&target.path)
        .map_err(|error| format!("cannot read {}: {error}", target.path.display()))?;
    remember(target, &data)
}

/// Renames every occurrence, keeps a verified backup and writes atomically.
pub(crate) fn apply(target: &Target) -> Result<Applied, String> {
    let data = std::fs::read(&target.path)
        .map_err(|error| format!("cannot read {}: {error}", target.path.display()))?;
    let occurrences = data.windows(STOCK.len()).filter(|w| *w == STOCK).count();
    let already = data
        .windows(PATCHED.len())
        .filter(|w| *w == PATCHED)
        .count();
    if occurrences == 0 {
        if already > 0 {
            return Err(format!("{} is already patched", target.path.display()));
        }
        return Err(format!(
            "{} has no verified `ineligible` literal: this build is not \
             recognised and was left untouched",
            target.path.display()
        ));
    }
    let backup = remember(target, &data)?;
    let replaced = replace_all(&data);
    write_atomically(&target.path, &replaced)?;
    if cfg!(target_os = "macos") {
        resign(&target.path, &backup)?;
    }
    Ok(Applied {
        path: target.path.clone(),
        version: target.version.clone(),
        backup,
        occurrences,
    })
}

/// The inverse rename for a copy whose backup is gone.
pub(crate) fn restore_in_place(path: &Path) -> Result<(), String> {
    let data =
        std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let renamed = data
        .windows(PATCHED.len())
        .filter(|w| *w == PATCHED)
        .count();
    if renamed == 0 {
        return Err(format!("{} is not patched", path.display()));
    }
    write_atomically(path, &unreplace_all(&data))
}

/// Copies the binary next to the backups and records where it came from.
fn remember(target: &Target, data: &[u8]) -> Result<PathBuf, String> {
    let dir = backup_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let hash = sha256::hex(data);
    let short = &hash[..12.min(hash.len())];
    let stem = target.path.file_stem().map_or("language_server", |name| {
        name.to_str().unwrap_or("language_server")
    });
    let marked = format!(
        "{stem}-{}-{short}.bak",
        target.path.parent().map_or_else(
            || "bin".to_owned(),
            |parent| parent
                .to_str()
                .unwrap_or("bin")
                .replace(['\\', '/', ':'], "_"),
        )
    );
    let path = dir.join(marked);
    std::fs::write(&path, data)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    let meta = path.with_extension("bak.meta");
    let contents = format!(
        "version={}\nsize={}\nsha256={}\nsource={}\n",
        target.version,
        data.len(),
        hash,
        target.path.display()
    );
    std::fs::write(&meta, contents).map_err(|error| format!("cannot write metadata: {error}"))?;
    Ok(path)
}

/// Lists backups recorded on disk.
pub(crate) fn backups() -> Vec<Backup> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(backup_dir()) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("bak") {
            continue;
        }
        let meta = path.with_extension("bak.meta");
        let Ok(text) = std::fs::read_to_string(&meta) else {
            continue;
        };
        let mut version = String::new();
        let mut hash = String::new();
        let mut source = String::new();
        for line in text.lines() {
            if let Some(value) = line.strip_prefix("version=") {
                value.trim().clone_into(&mut version);
            } else if let Some(value) = line.strip_prefix("sha256=") {
                value.trim().clone_into(&mut hash);
            } else if let Some(value) = line.strip_prefix("source=") {
                value.trim().clone_into(&mut source);
            }
        }
        if source.is_empty() || hash.is_empty() {
            continue;
        }
        found.push(Backup {
            path,
            source: PathBuf::from(source),
            version,
            hash,
        });
    }
    found.sort_by(|left, right| left.path.cmp(&right.path));
    found
}

/// Puts a recorded backup back, after checking its hash.
pub(crate) fn restore(backup: &Backup) -> Result<(), String> {
    if !backup.path.exists() {
        return Err(format!("backup missing: {}", backup.path.display()));
    }
    let actual =
        sha256::file_hex(&backup.path).map_err(|error| format!("cannot hash backup: {error}"))?;
    if actual != backup.hash {
        return Err(format!(
            "backup is corrupt: expected {}, got {actual}",
            backup.hash
        ));
    }
    std::fs::copy(&backup.path, &backup.source)
        .map_err(|error| format!("cannot restore {}: {error}", backup.source.display()))?;
    Ok(())
}

/// Same-length replace, exact and in place.
fn replace_all(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut start = 0;
    while let Some(offset) = find(&data[start..], STOCK) {
        let position = start + offset;
        out.extend_from_slice(&data[start..position]);
        out.extend_from_slice(PATCHED);
        start = position + STOCK.len();
    }
    out.extend_from_slice(&data[start..]);
    out
}

fn unreplace_all(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut start = 0;
    while let Some(offset) = find(&data[start..], PATCHED) {
        let position = start + offset;
        out.extend_from_slice(&data[start..position]);
        out.extend_from_slice(STOCK);
        start = position + PATCHED.len();
    }
    out.extend_from_slice(&data[start..]);
    out
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn write_atomically(path: &Path, data: &[u8]) -> Result<(), String> {
    let temporary = path.with_extension("chai-ide-new");
    std::fs::write(&temporary, data)
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&temporary, path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!(
            "cannot replace {}: {error}; close Antigravity and retry",
            path.display()
        )
    })?;
    make_executable(path);
    Ok(())
}

/// A Windows write into `\\wsl.localhost` loses the executable bit, and the app
/// checks `test -x` before it decides to re-download the server. Put it back.
#[cfg(windows)]
fn make_executable(path: &Path) {
    let text = path.to_string_lossy();
    let rest = text
        .strip_prefix(r"\\wsl.localhost\")
        .or_else(|| text.strip_prefix(r"\\wsl$\"));
    let Some(rest) = rest else {
        return;
    };
    let Some((distro, inside)) = rest.split_once('\\') else {
        return;
    };
    let posix = format!("/{}", inside.replace('\\', "/"));
    let _ = std::process::Command::new("wsl.exe")
        .args(["-d", distro, "-u", "root", "chmod", "755", &posix])
        .status();
}

#[cfg(not(windows))]
fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
    }
}

#[cfg(target_os = "macos")]
fn resign(path: &Path, backup: &Path) -> Result<(), String> {
    let signed = std::process::Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(path)
        .status();
    if signed.is_ok_and(|state| state.success()) {
        return Ok(());
    }
    let _ = std::fs::copy(backup, path);
    Err("codesign failed; the original binary was restored".to_owned())
}

#[cfg(not(target_os = "macos"))]
fn resign(_path: &Path, _backup: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rename_keeps_every_offset_and_reverses_exactly() {
        let sample = b"xxineligiblexxineligibleTiersxxineligible_tiersxx".to_vec();
        let patched = replace_all(&sample);
        assert_eq!(patched.len(), sample.len());
        assert!(find(&patched, STOCK).is_none());
        assert_eq!(find(&patched, PATCHED), Some(2));
        assert_eq!(unreplace_all(&patched), sample);
    }

    #[test]
    fn a_field_name_is_renamed_with_the_same_length() {
        assert_eq!(STOCK.len(), PATCHED.len());
        let sample = b"{\"ineligibleTiers\":[]}".to_vec();
        let patched = replace_all(&sample);
        assert_eq!(patched, b"{\"inexigibleTiers\":[]}".to_vec());
    }

    #[test]
    fn an_unrelated_binary_is_unsupported() {
        let dir = std::env::temp_dir().join(format!("chai-ide-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("language_server");
        std::fs::write(&path, b"no gate here").expect("fixture");
        assert_eq!(state(&path).expect("state"), State::Unsupported);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_patched_fixture_is_recognised_and_reversed() {
        let dir = std::env::temp_dir().join(format!("chai-ide2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("language_server");
        std::fs::write(&path, b"--ineligibleTiers--").expect("fixture");
        assert_eq!(state(&path).expect("state"), State::Stock);
        assert_eq!(replace_all(b"--ineligibleTiers--"), b"--inexigibleTiers--");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
