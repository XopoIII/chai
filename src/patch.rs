//! Bookkeeping and the optional eligibility patch for the `agy` binary.
//!
//! The patch flips the single client-side eligibility flag that the CLI reads
//! after sign-in. It is applied only when a known byte signature matches (the
//! login gate wins when a second, unpatched gate shares its prefix), the
//! original is backed up first, and the result is re-signed ad hoc.
//! `chai patch restore` puts the original bytes back.

use std::path::{Path, PathBuf};

use crate::config;
use crate::sha256;

/// The signer, by absolute path on macOS: an elevated run must not resolve it
/// through `PATH`, where the current directory comes first on Windows and a
/// writable directory can on Unix.
#[cfg(target_os = "macos")]
const CODESIGN: &str = "/usr/bin/codesign";
#[cfg(not(target_os = "macos"))]
const CODESIGN: &str = "codesign";

/// Metadata stored next to a backup.
#[derive(Debug, Clone)]
pub(crate) struct Backup {
    pub(crate) path: PathBuf,
    pub(crate) source: PathBuf,
    pub(crate) version: String,
    pub(crate) hash: String,
}

/// The observed state of the installed `agy`.
#[derive(Debug)]
pub(crate) struct Status {
    pub(crate) path: PathBuf,
    pub(crate) version: String,
    pub(crate) size: u64,
    pub(crate) hash: Option<String>,
    pub(crate) backups: Vec<Backup>,
}

fn backup_dir() -> PathBuf {
    config::data_dir().join("agy")
}

fn read_meta(path: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut version = String::new();
    let mut hash = String::new();
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("version=") {
            value.trim().clone_into(&mut version);
        } else if let Some(value) = line.strip_prefix("sha256=") {
            value.trim().clone_into(&mut hash);
        }
    }
    Some((version, hash))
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
        if let Some((version, hash)) = read_meta(&meta) {
            let source = std::fs::read_to_string(&meta)
                .ok()
                .and_then(|text| {
                    text.lines()
                        .find_map(|line| line.strip_prefix("source="))
                        .map(|value| PathBuf::from(value.trim()))
                })
                .unwrap_or_default();
            found.push(Backup {
                path,
                source,
                version,
                hash,
            });
        }
    }
    found.sort_by(|left, right| left.path.cmp(&right.path));
    found
}

/// Inspects the installed binary without changing anything.
pub(crate) fn status() -> Result<Status, String> {
    let agy = crate::provider::detect_agy()?;
    let metadata = std::fs::metadata(&agy.path)
        .map_err(|error| format!("cannot read {}: {error}", agy.path.display()))?;
    let hash = sha256::file_hex(&agy.path).ok();
    Ok(Status {
        path: agy.path,
        version: agy.version,
        size: metadata.len(),
        hash,
        backups: backups(),
    })
}

/// Copies the current binary into the backup directory with metadata.
pub(crate) fn backup() -> Result<Backup, String> {
    let status = status()?;
    write_backup(&status.path, &status.version, status.size)
}

/// Backs up one `agy` copy, whichever installation it belongs to.
fn write_backup(source: &Path, version: &str, size: u64) -> Result<Backup, String> {
    let hash = sha256::file_hex(source)
        .map_err(|error| format!("cannot hash {}: {error}", source.display()))?;
    let dir = backup_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let short = &hash[..12.min(hash.len())];
    let path = dir.join(format!("agy-{version}-{short}.bak"));
    let meta = path.with_extension("bak.meta");
    std::fs::copy(source, &path)
        .map_err(|error| format!("cannot copy {}: {error}", source.display()))?;
    let contents = format!(
        "version={version}\nsize={size}\nsha256={hash}\nsource={}\n",
        source.display()
    );
    std::fs::write(&meta, contents).map_err(|error| format!("cannot write metadata: {error}"))?;

    Ok(Backup {
        path,
        source: source.to_path_buf(),
        version: version.to_owned(),
        hash,
    })
}

/// Restores a backup, verifying its recorded hash first.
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
    let target = if backup.source.as_os_str().is_empty() {
        crate::provider::detect_agy()?.path
    } else {
        backup.source.clone()
    };
    std::fs::copy(&backup.path, &target)
        .map_err(|error| format!("cannot restore {}: {error}", target.display()))?;
    Ok(())
}

/// State of the known eligibility signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Stock,
    Patched,
    Unsupported,
}

/// Result of a successful patch.
#[derive(Debug)]
pub(crate) struct Applied {
    pub(crate) version: String,
    pub(crate) signature: &'static str,
    pub(crate) backup: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// arm64: the flag load `LDRB W2,[X0,#8]` becomes `MOV W2,#1`.
    Arm64(usize),
    /// `x86_64`: the flag comparison is replaced with four NOPs.
    X64Long(usize),
    /// `x86_64` with the flag checked in a backend helper.
    X64Backend(usize),
}

impl Gate {
    fn patched(self) -> &'static [u8] {
        match self {
            Gate::Arm64(_) => &[0x22, 0x00, 0x80, 0x52],
            Gate::X64Long(_) | Gate::X64Backend(_) => &[0x90, 0x90, 0x90, 0x90],
        }
    }

    fn offset(self) -> usize {
        match self {
            Gate::Arm64(offset) | Gate::X64Long(offset) | Gate::X64Backend(offset) => offset,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Gate::Arm64(_) => "arm64",
            Gate::X64Long(_) => "x86_64",
            Gate::X64Backend(_) => "x86_64-backend",
        }
    }
}

const ARM64_STOCK: &[u8] = &[0x02, 0x20, 0x40, 0x39];
const ARM64_REG0: [u8; 8] = [0x01, 0x21, 0x41, 0x61, 0x81, 0xA1, 0xC1, 0xE1];
const ARM64_REG4: [u8; 8] = [0x00, 0x20, 0x40, 0x60, 0x80, 0xA0, 0xC0, 0xE0];

fn find_all(data: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut start = 0;
    while start + needle.len() <= data.len() {
        let Some(position) = data[start..]
            .windows(needle.len())
            .position(|window| window == needle)
        else {
            break;
        };
        let absolute = start + position;
        found.push(absolute);
        start = absolute + 1;
    }
    found
}

fn known_gate(data: &[u8]) -> Option<Gate> {
    let p12 = [0x02, 0x22, 0x42, 0x62, 0x82, 0xA2, 0xC2, 0xE2];
    for position in find_all(data, ARM64_STOCK) {
        if position < 8 || position + 12 > data.len() {
            continue;
        }
        let start = position - 8;
        let valid = ARM64_REG0.contains(&data[start])
            && data[start + 3] == 0xB5
            && ARM64_REG4.contains(&data[start + 4])
            && data[start + 7] == 0xB4
            && p12.contains(&data[position + 4])
            && data[position + 6] < 8
            && data[position + 7] == 0x37
            && (0x94..=0x97).contains(&data[position + 11]);
        if valid {
            return Some(Gate::Arm64(position));
        }
    }
    let long = [0x48, 0x85, 0xC0, 0x0F, 0x84];
    for position in find_all(data, &long) {
        let start = position + 9;
        if data.get(start..start + 4) == Some(&[0x80, 0x78, 0x08, 0x00])
            && data.get(start + 4..start + 6) == Some(&[0x0F, 0x85])
        {
            return Some(Gate::X64Long(start));
        }
    }
    let backend = [0x48, 0x85, 0xC0, 0x0F, 0x85];
    // CLI 1.5.28 added a consumer-plan gate ahead of the login gate. Both share
    // this error/nil/flag prefix; only the login gate moves the auth result to
    // RAX before calling the ineligibility helper, so prefer that candidate and
    // keep the first match only when no such candidate exists.
    let mut fallback = None;
    for position in find_all(data, &backend) {
        let start = position + 18;
        if data.get(start..start + 4) == Some(&[0x80, 0x79, 0x08, 0x00])
            && data.get(start + 4..start + 6) == Some(&[0x0F, 0x85])
        {
            if data.get(start + 10..start + 13) == Some(&[0x48, 0x89, 0xC8]) {
                return Some(Gate::X64Backend(start));
            }
            fallback.get_or_insert(Gate::X64Backend(start));
        }
    }
    fallback
}

fn patched_gate(data: &[u8]) -> bool {
    for position in find_all(data, &[0x22, 0x00, 0x80, 0x52]) {
        if position >= 8
            && ARM64_REG0.contains(&data[position - 8])
            && data[position - 5] == 0xB5
            && ARM64_REG4.contains(&data[position - 4])
            && data[position - 1] == 0xB4
        {
            return true;
        }
    }
    for position in find_all(data, &[0x90, 0x90, 0x90, 0x90, 0x0F, 0x85]) {
        if position < 9 {
            continue;
        }
        let prefix = &data[position - 9..position - 4];
        let login = data.get(position + 10..position + 13) == Some(&[0x48, 0x89, 0xC8]);
        if prefix == &[0x48, 0x85, 0xC0, 0x0F, 0x84][..]
            || (prefix == &[0x48, 0x85, 0xC9, 0x0F, 0x84][..] && login)
        {
            return true;
        }
    }
    false
}

/// Reads the binary and reports which signature matches.
pub(crate) fn state() -> Result<State, String> {
    let agy = crate::provider::detect_agy()?;
    state_at(&agy.path)
}

/// Same, for one copy among several installations.
pub(crate) fn state_at(path: &Path) -> Result<State, String> {
    let data =
        std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    // A patched login gate wins over a stock gate that is still present: newer
    // CLIs carry a second (plan) gate that chai does not patch.
    Ok(if patched_gate(&data) {
        State::Patched
    } else if known_gate(&data).is_some() {
        State::Stock
    } else {
        State::Unsupported
    })
}

/// Patches the eligibility flag, keeping a verified backup of the original.
pub(crate) fn apply() -> Result<Applied, String> {
    let agy = crate::provider::detect_agy()?;
    apply_at(&agy)
}

/// Patches one `agy` copy, whichever installation it belongs to.
pub(crate) fn apply_at(agy: &crate::provider::Agy) -> Result<Applied, String> {
    let data = std::fs::read(&agy.path)
        .map_err(|error| format!("cannot read {}: {error}", agy.path.display()))?;
    if patched_gate(&data) {
        return Err(format!("{} is already patched", agy.path.display()));
    }
    let Some(gate) = known_gate(&data) else {
        return Err(format!(
            "no verified byte signature for agy v{} at {}: the eligibility gate stays \
             in place, so the CLI keeps refusing. Run `chai update` — a new \
             signature ships with a release — or `chai patch backup` and report \
             the version.",
            agy.version,
            agy.path.display()
        ));
    };
    // Close the CLI before its bytes are rewritten: a running copy would keep
    // the old code in memory and, on Windows, keep the file locked.
    stop_agy();
    let backup = write_backup(&agy.path, &agy.version, agy.size)?;
    let mut patched = data;
    let offset = gate.offset();
    let fix = gate.patched();
    if offset + fix.len() > patched.len() {
        return Err("signature offset is out of range".to_owned());
    }
    patched[offset..offset + fix.len()].copy_from_slice(fix);
    write_atomically(&agy.path, &patched)?;
    if crate::provider::has_cmd("codesign") {
        // The absolute path: an elevated run must not resolve `codesign` from
        // the current directory.
        let signed = std::process::Command::new(CODESIGN)
            .args(["--force", "--sign", "-"])
            .arg(&agy.path)
            .status();
        if !signed.is_ok_and(|state| state.success()) {
            let _ = std::fs::copy(&backup.path, &agy.path);
            return Err("codesign failed; the original binary was restored".to_owned());
        }
    }
    Ok(Applied {
        version: agy.version.clone(),
        signature: gate.name(),
        backup: backup.path,
    })
}

/// Stops `agy` so the write is not blocked and the old build is not kept alive.
fn stop_agy() {
    #[cfg(windows)]
    {
        let _ = crate::provider::system_command("taskkill")
            .args(["/F", "/IM", "agy.exe"])
            .output();
    }
    #[cfg(not(windows))]
    {
        let _ = crate::provider::system_command("pkill")
            .args(["-x", "agy"])
            .output();
    }
}

fn write_atomically(path: &Path, data: &[u8]) -> Result<(), String> {
    let temporary = path.with_extension("chai-new");
    std::fs::write(&temporary, data)
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&temporary, path)
        .map_err(|error| format!("cannot replace {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The login gate of Antigravity CLI 1.5.30 on Apple Silicon: CBNZ X1 (error),
    /// CBZ X0 (nil result), LDRB W2,[X0,#8], TBZ W2,#0 (eligible), BL.
    const ARM64_LOGIN: [u8; 20] = [
        0x41, 0x18, 0x00, 0xB5, 0xA0, 0x0B, 0x00, 0xB4, 0x02, 0x20, 0x40, 0x39, 0x62, 0x0B, 0x00,
        0x37, 0x38, 0xCC, 0xFE, 0x97,
    ];

    #[test]
    fn the_arm64_login_gate_is_found() {
        let mut data = vec![0u8; 8];
        data.extend_from_slice(&ARM64_LOGIN);
        assert_eq!(known_gate(&data), Some(Gate::Arm64(16)));
    }

    /// The shared error/nil/flag prefix of the x64 backend gates, followed by
    /// `tail` where the two gates differ.
    fn x64_backend(tail: &[u8]) -> Vec<u8> {
        let mut data = vec![
            0x48, 0x85, 0xC0, 0x0F, 0x85, 0x00, 0x00, 0x00, 0x00, 0x48, 0x85, 0xC9, 0x0F, 0x84,
            0x00, 0x00, 0x00, 0x00, 0x80, 0x79, 0x08, 0x00, 0x0F, 0x85, 0x00, 0x00, 0x00, 0x00,
        ];
        data.extend_from_slice(tail);
        data
    }

    #[test]
    fn the_x64_login_gate_wins_over_the_plan_gate() {
        let mut data = x64_backend(&[0x48, 0x8B, 0x94, 0x24]);
        let start = data.len();
        data.extend_from_slice(&x64_backend(&[0x48, 0x89, 0xC8, 0xE8]));
        assert_eq!(known_gate(&data), Some(Gate::X64Backend(start + 18)));
    }

    #[test]
    fn a_plan_only_backend_gate_is_the_fallback() {
        assert_eq!(
            known_gate(&x64_backend(&[0x48, 0x8B, 0x94, 0x24])),
            Some(Gate::X64Backend(18))
        );
    }

    #[test]
    fn a_patched_x64_login_gate_is_recognized() {
        let mut data = x64_backend(&[]);
        data[18..22].copy_from_slice(&[0x90, 0x90, 0x90, 0x90]);
        data.extend_from_slice(&[0x48, 0x89, 0xC8]);
        assert!(patched_gate(&data));
    }
}
