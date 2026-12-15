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

/// State of the known eligibility signatures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Stock,
    /// Some gates are patched and at least one is still stock. This can happen
    /// when a build carries both the login gate and the consumer-plan gate.
    Partial,
    Patched,
    Unsupported,
}

/// Result of a successful patch.
#[derive(Debug)]
pub(crate) struct Applied {
    pub(crate) version: String,
    pub(crate) signature: String,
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

    fn name(self, data: &[u8]) -> &'static str {
        match self {
            Gate::Arm64(_) => "arm64",
            Gate::X64Long(_) => "x86_64",
            Gate::X64Backend(offset) => {
                // The login helper moves the auth result to RAX before the
                // call; the consumer-plan helper (CLI 1.5.28+) has other bytes
                // after the branch. Both need patching.
                if data.get(offset + 10..offset + 13) == Some(&[0x48, 0x89, 0xC8]) {
                    "x86_64-backend"
                } else {
                    "x86_64-plan"
                }
            }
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

/// Go functions that carry the CLI eligibility gates.
const REGION_FUNCTIONS: &[&str] = &[
    "checkFreeTierEligibility",
    "ValidateAndOnboardAccount",
    "checkConsumerPlanEligibility",
];

/// Every gate still present in its original form, in file order.
///
/// The whole-file scan is tried first. When a newer build moves the byte
/// layout, the Go symbol table narrows the search to the functions that own
/// the gates instead of giving up on the binary.
fn stock_gates(data: &[u8]) -> Vec<Gate> {
    let gates = stock_gates_range(data, 0, data.len());
    if !gates.is_empty() {
        return gates;
    }
    let mut scoped = Vec::new();
    for function in crate::gopclntab::find_functions(data, REGION_FUNCTIONS) {
        let mut found = stock_gates_range(data, function.start, function.end);
        scoped.append(&mut found);
    }
    scoped.sort_by_key(|gate| gate.offset());
    scoped.dedup_by_key(|gate| gate.offset());
    scoped
}

fn stock_gates_range(data: &[u8], from: usize, to: usize) -> Vec<Gate> {
    let to = to.min(data.len());
    let mut gates = Vec::new();
    if from >= to {
        return gates;
    }
    let p12 = [0x02, 0x22, 0x42, 0x62, 0x82, 0xA2, 0xC2, 0xE2];
    for position in find_all_range(data, ARM64_STOCK, from, to) {
        if position < from + 8 || position + 12 > to {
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
            gates.push(Gate::Arm64(position));
        }
    }
    let long = [0x48, 0x85, 0xC0, 0x0F, 0x84];
    for position in find_all_range(data, &long, from, to) {
        let start = position + 9;
        if start + 6 <= to
            && data.get(start..start + 4) == Some(&[0x80, 0x78, 0x08, 0x00])
            && data.get(start + 4..start + 6) == Some(&[0x0F, 0x85])
        {
            gates.push(Gate::X64Long(start));
        }
    }
    let backend = [0x48, 0x85, 0xC0, 0x0F, 0x85];
    // CLI 1.5.28 added a consumer-plan gate ahead of the login gate. Both share
    // this error/nil/flag prefix, so collect every candidate instead of
    // stopping at the first one.
    for position in find_all_range(data, &backend, from, to) {
        let start = position + 18;
        if start + 6 <= to
            && data.get(start..start + 4) == Some(&[0x80, 0x79, 0x08, 0x00])
            && data.get(start + 4..start + 6) == Some(&[0x0F, 0x85])
        {
            gates.push(Gate::X64Backend(start));
        }
    }
    gates.sort_by_key(|gate| gate.offset());
    gates.dedup_by_key(|gate| gate.offset());
    gates
}

fn find_all_range(data: &[u8], needle: &[u8], from: usize, to: usize) -> Vec<usize> {
    let mut found = Vec::new();
    if needle.is_empty() || from >= to || to > data.len() {
        return found;
    }
    let mut start = from;
    let last = to.saturating_sub(needle.len());
    while start <= last {
        let Some(offset) = data[start..=last]
            .windows(needle.len())
            .position(|window| window == needle)
        else {
            break;
        };
        let absolute = start + offset;
        found.push(absolute);
        start = absolute + 1;
    }
    found
}

/// Every gate that is already patched, in file order.
fn patched_gates(data: &[u8]) -> Vec<Gate> {
    let mut gates = Vec::new();
    for position in find_all(data, &[0x22, 0x00, 0x80, 0x52]) {
        if position >= 8
            && ARM64_REG0.contains(&data[position - 8])
            && data[position - 5] == 0xB5
            && ARM64_REG4.contains(&data[position - 4])
            && data[position - 1] == 0xB4
        {
            gates.push(Gate::Arm64(position));
        }
    }
    for position in find_all(data, &[0x90, 0x90, 0x90, 0x90, 0x0F, 0x85]) {
        if position < 9 {
            continue;
        }
        let prefix = &data[position - 9..position - 4];
        if prefix == [0x48, 0x85, 0xC0, 0x0F, 0x84] {
            gates.push(Gate::X64Long(position));
        } else if prefix == [0x48, 0x85, 0xC9, 0x0F, 0x84] {
            gates.push(Gate::X64Backend(position));
        }
    }
    gates.sort_by_key(|gate| gate.offset());
    gates.dedup_by_key(|gate| gate.offset());
    gates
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
    let stock = stock_gates(&data);
    let patched = patched_gates(&data);
    Ok(if !stock.is_empty() && !patched.is_empty() {
        State::Partial
    } else if !stock.is_empty() {
        State::Stock
    } else if !patched.is_empty() {
        State::Patched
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
    let _lock = crate::atomic::Lock::acquire(&agy.path)?;
    let data = std::fs::read(&agy.path)
        .map_err(|error| format!("cannot read {}: {error}", agy.path.display()))?;
    let gates = stock_gates(&data);
    let already = patched_gates(&data);
    if gates.is_empty() {
        if !already.is_empty() {
            return Err(format!("{} is already patched", agy.path.display()));
        }
        return Err(format!(
            "no verified byte signature for agy v{} at {}: the eligibility gate stays \
             in place, so the CLI keeps refusing. Run `chai update` - a new \
             signature ships with a release - or `chai patch backup` and report \
             the version.",
            agy.version,
            agy.path.display()
        ));
    }
    // Close the CLI before its bytes are rewritten: a running copy would keep
    // the old code in memory and, on Windows, keep the file locked.
    stop_agy();
    let backup = write_backup(&agy.path, &agy.version, agy.size)?;
    let mut names: Vec<&str> = Vec::new();
    for gate in &gates {
        let name = gate.name(&data);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let mut patched = data;
    for gate in &gates {
        let offset = gate.offset();
        let fix = gate.patched();
        if offset + fix.len() > patched.len() {
            return Err("signature offset is out of range".to_owned());
        }
        patched[offset..offset + fix.len()].copy_from_slice(fix);
    }
    crate::pe::fixup_if_pe(&mut patched);
    let temporary = crate::atomic::write_staged(&agy.path, "patch", &patched)?;
    if let Err(error) = crate::lspatch::resign::sign_staged(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    crate::atomic::install(&temporary, &agy.path)?;
    Ok(Applied {
        version: agy.version.clone(),
        signature: names.join("+"),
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

#[cfg(test)]
#[path = "patch_tests.rs"]
mod tests;
