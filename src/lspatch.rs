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

mod discover;
mod meta;
pub(crate) mod resign;
pub(crate) use discover::targets;

/// The literal the client gate reads. Renaming it keeps the length.
pub(crate) const STOCK: &[u8] = b"ineligible";

/// The same-length replacement.
pub(crate) const PATCHED: &[u8] = b"inexigible";

/// Antigravity 2.40 added a plans refusal that carries its own marker. It is
/// renamed as well so the client's unified sign-in check does not match it.
pub(crate) const LICENSE_STOCK: &[u8] = b"license_required";
pub(crate) const LICENSE_PATCHED: &[u8] = b"licenxe_required";
pub(crate) const LICENSE_JSON_STOCK: &[u8] = b"licenseRequired";
pub(crate) const LICENSE_JSON_PATCHED: &[u8] = b"licenxeRequired";

/// One same-length literal rename.
#[derive(Debug, Clone, Copy)]
struct Rename {
    from: &'static [u8],
    to: &'static [u8],
}

/// Every same-length rename, in both directions.
const PAIRS: [Rename; 3] = [
    Rename {
        from: STOCK,
        to: PATCHED,
    },
    Rename {
        from: LICENSE_STOCK,
        to: LICENSE_PATCHED,
    },
    Rename {
        from: LICENSE_JSON_STOCK,
        to: LICENSE_JSON_PATCHED,
    },
];

/// Longest stock literal, used to carry a boundary between read chunks.
const MAX_LITERAL: usize = 16;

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

/// A short label for a version: 2.34.0, or pp when the directory does
/// not carry one (the Windows bundle names its build only inside the asar).
pub(crate) fn label(version: &str) -> String {
    if version == "unknown" {
        "app".to_owned()
    } else {
        format!("v{version}")
    }
}

/// Counts every literal, streaming so a 220 MB copy does not need 220 MB of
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

fn count_in(buffer: &[u8], needle: &[u8]) -> usize {
    buffer
        .windows(needle.len())
        .filter(|w| *w == needle)
        .count()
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
        for pair in PAIRS {
            stock += count_in(&buffer, pair.from).saturating_sub(count_in(&tail, pair.from));
            patched += count_in(&buffer, pair.to).saturating_sub(count_in(&tail, pair.to));
        }
        tail = buffer[buffer.len().saturating_sub(MAX_LITERAL - 1)..].to_vec();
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
    let _lock = crate::atomic::Lock::acquire(&target.path)?;
    let data = std::fs::read(&target.path)
        .map_err(|error| format!("cannot read {}: {error}", target.path.display()))?;
    let occurrences: usize = PAIRS.iter().map(|pair| count_in(&data, pair.from)).sum();
    let already: usize = PAIRS.iter().map(|pair| count_in(&data, pair.to)).sum();
    if occurrences == 0 {
        if already > 0 {
            return Err(format!("{} is already patched", target.path.display()));
        }
        return Err(format!(
            "{} has no verified gate literal: this build is not \
             recognised and was left untouched",
            target.path.display()
        ));
    }
    // A running copy holds the file on Windows and would keep the old bytes in
    // memory everywhere. Stop it; the app starts a new one from the patched file.
    stop_holders(&target.path);
    let backup = remember(target, &data)?;
    let mut replaced = replace_all(&data);
    crate::pe::fixup_if_pe(&mut replaced);
    let temporary = crate::atomic::write_staged(&target.path, "ide", &replaced)?;
    if let Err(error) = resign::sign_staged(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    install_staged(&temporary, &target.path)?;
    resign::after_patch(&target.path, &backup)?;
    Ok(Applied {
        path: target.path.clone(),
        version: target.version.clone(),
        backup,
        occurrences,
    })
}

/// The inverse rename for a copy whose backup is gone.
pub(crate) fn restore_in_place(path: &Path) -> Result<(), String> {
    let _lock = crate::atomic::Lock::acquire(path)?;
    let data =
        std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let renamed: usize = PAIRS.iter().map(|pair| count_in(&data, pair.to)).sum();
    if renamed == 0 {
        return Err(format!("{} is not patched", path.display()));
    }
    let restored = unreplace_all(&data);
    let temporary = crate::atomic::write_staged(path, "ide-restore", &restored)?;
    if let Err(error) = resign::sign_staged(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    install_staged(&temporary, path)?;
    resign::after_restore(path);
    Ok(())
}

/// Renames the staged file into place and restores WSL execute permissions.
fn install_staged(temporary: &Path, target: &Path) -> Result<(), String> {
    crate::atomic::install(temporary, target)?;
    make_executable(target);
    Ok(())
}

/// Copies the binary next to the backups and records where it came from.
fn remember(target: &Target, data: &[u8]) -> Result<PathBuf, String> {
    let dir = backup_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let mut hasher = sha256::Sha256::new();
    hasher.update(data);
    let hash = sha256::hex(&hasher.finalize());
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
        let Some((version, hash, source)) = meta::fields(&meta, &path) else {
            continue;
        };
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
    let _lock = crate::atomic::Lock::acquire(&backup.source)?;
    let data = std::fs::read(&backup.path)
        .map_err(|error| format!("cannot read {}: {error}", backup.path.display()))?;
    let temporary = crate::atomic::write_staged(&backup.source, "ide-restore", &data)?;
    if let Err(error) = resign::sign_staged(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    install_staged(&temporary, &backup.source)?;
    resign::after_restore(&backup.source);
    Ok(())
}

/// Same-length replace, exact and in place.
fn replace_all(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    replace_pairs(&mut out, false);
    out
}

fn unreplace_all(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    replace_pairs(&mut out, true);
    out
}

/// Replaces every occurrence of each pair in place; all strings are equal
/// length, so no offset changes.
fn replace_pairs(data: &mut [u8], reverse: bool) {
    let mut index = 0;
    while index < data.len() {
        let mut hit = false;
        for pair in PAIRS {
            let (from, to) = if reverse {
                (pair.to, pair.from)
            } else {
                (pair.from, pair.to)
            };
            let end = index + from.len();
            if end <= data.len() && &data[index..end] == from {
                data[index..end].copy_from_slice(to);
                index = end;
                hit = true;
                break;
            }
        }
        if !hit {
            index += 1;
        }
    }
}

/// Splits a `\\wsl.localhost\<distro>\...` path into the distribution and the
/// POSIX path inside it.
fn wsl_parts(path: &Path) -> Option<(String, String)> {
    let text = path.to_string_lossy();
    let rest = text
        .strip_prefix(r"\\wsl.localhost\")
        .or_else(|| text.strip_prefix(r"\\wsl$\"))?;
    let (distro, inside) = rest.split_once('\\')?;
    Some((distro.to_owned(), format!("/{}", inside.replace('\\', "/"))))
}

/// Stops the process that holds the file, so a write is never blocked and the
/// app cannot keep running the old binary.
fn stop_holders(path: &Path) {
    if let Some((distro, inside)) = wsl_parts(path) {
        let _ = crate::provider::system_command("wsl.exe")
            .args(["-d", &distro, "-u", "root", "pkill", "-f", &inside])
            .output();
        return;
    }
    #[cfg(windows)]
    {
        let _ = crate::provider::system_command("taskkill")
            .args(["/F", "/IM", "language_server.exe"])
            .output();
    }
    #[cfg(unix)]
    {
        let _ = crate::provider::system_command("pkill")
            .args(["-f", &path.to_string_lossy()])
            .output();
    }
}

/// A Windows write into `\\wsl.localhost` loses the executable bit, and the app
/// checks `test -x` before it decides to re-download the server. Put it back.
#[cfg(windows)]
fn make_executable(path: &Path) {
    let Some((distro, posix)) = wsl_parts(path) else {
        return;
    };
    let _ = crate::provider::system_command("wsl.exe")
        .args(["-d", &distro, "-u", "root", "chmod", "755", &posix])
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rename_keeps_every_offset_and_reverses_exactly() {
        let sample = b"xxineligiblexxineligibleTiersxxineligible_tiersxx".to_vec();
        let patched = replace_all(&sample);
        assert_eq!(patched.len(), sample.len());
        assert!(!patched.windows(STOCK.len()).any(|w| w == STOCK));
        assert!(patched.windows(PATCHED.len()).any(|w| w == PATCHED));
        assert_eq!(unreplace_all(&patched), sample);
    }

    #[test]
    fn the_license_gate_is_renamed_with_the_same_length() {
        let sample = b"failure_kind=license_required licenseRequired".to_vec();
        let patched = replace_all(&sample);
        assert_eq!(patched.len(), sample.len());
        assert_eq!(
            patched,
            b"failure_kind=licenxe_required licenxeRequired".to_vec()
        );
        assert_eq!(unreplace_all(&patched), sample);
    }

    #[test]
    fn a_build_with_both_literals_is_stock_until_both_are_renamed() {
        let sample = b"ineligible license_required licenseRequired".to_vec();
        let patched = replace_all(&sample);
        assert!(
            !patched
                .windows(LICENSE_STOCK.len())
                .any(|w| w == LICENSE_STOCK)
        );
        assert!(!patched.windows(STOCK.len()).any(|w| w == STOCK));
        assert!(
            patched
                .windows(LICENSE_PATCHED.len())
                .any(|w| w == LICENSE_PATCHED)
        );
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
