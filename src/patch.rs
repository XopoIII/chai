//! Bookkeeping and the optional eligibility patch for the `agy` binary.
//!
//! The patch flips the single client-side eligibility flag that the CLI reads
//! after sign-in. It is applied only when a known byte signature matches (the
//! login gate wins when a second, unpatched gate shares its prefix), the
//! original is backed up first, and the result is re-signed ad hoc.
//! `chai patch restore` puts the original bytes back.

use std::path::{Path, PathBuf};

use crate::sha256;

mod backup;
mod freetier;
mod region;
mod state;
pub(crate) use backup::{Backup, backup, backups, restore, stock_backup};
pub(crate) use state::{State, state, state_at};

/// The observed state of the installed `agy`.
#[derive(Debug)]
pub(crate) struct Status {
    pub(crate) path: PathBuf,
    pub(crate) version: String,
    pub(crate) size: u64,
    pub(crate) hash: Option<String>,
    pub(crate) backups: Vec<Backup>,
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

/// Writes `data` to `target` atomically, re-signing the staged copy first.
fn install_signed(target: &Path, tag: &str, data: &[u8]) -> Result<(), String> {
    let temporary = crate::atomic::write_staged(target, tag, data)?;
    if let Err(error) = crate::lspatch::resign::sign_staged(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    crate::atomic::install(&temporary, target)
}

/// Result of a successful patch.
#[derive(Debug)]
pub(crate) struct Applied {
    pub(crate) version: String,
    pub(crate) signature: String,
    pub(crate) backup: Option<PathBuf>,
}

/// A gate located by instruction analysis rather than a fixed signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BranchPatch {
    offset: usize,
    len: u8,
    bytes: [u8; 6],
    label: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// arm64: the flag load `LDRB W2,[X0,#8]` becomes `MOV W2,#1`.
    Arm64(usize),
    /// `x86_64`: the flag comparison is replaced with four NOPs.
    X64Long(usize),
    /// `x86_64` with the flag checked in a backend helper.
    X64Backend(usize),
    /// A branch found by the adaptive free-tier analyzer.
    Adaptive(BranchPatch),
    /// The entry of `authclient.unifiedLoginEnabled` forced to return false.
    UnifiedLogin {
        offset: usize,
        arch: crate::gopclntab::Arch,
    },
}

impl Gate {
    fn patched(self) -> ([u8; 8], usize) {
        match self {
            Gate::Arm64(_) => ([0x22, 0x00, 0x80, 0x52, 0, 0, 0, 0], 4),
            Gate::X64Long(_) | Gate::X64Backend(_) => ([0x90, 0x90, 0x90, 0x90, 0, 0, 0, 0], 4),
            Gate::Adaptive(patch) => {
                let mut bytes = [0u8; 8];
                let len = usize::from(patch.len).min(6);
                bytes[..len].copy_from_slice(&patch.bytes[..len]);
                (bytes, len)
            }
            Gate::UnifiedLogin { arch, .. } => {
                let source = crate::unified::patch_bytes(arch).unwrap_or(&[]);
                let mut bytes = [0u8; 8];
                let len = source.len().min(8);
                bytes[..len].copy_from_slice(&source[..len]);
                (bytes, len)
            }
        }
    }

    fn offset(self) -> usize {
        match self {
            Gate::Arm64(offset)
            | Gate::X64Long(offset)
            | Gate::X64Backend(offset)
            | Gate::UnifiedLogin { offset, .. } => offset,
            Gate::Adaptive(patch) => patch.offset,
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
            Gate::Adaptive(patch) => patch.label,
            Gate::UnifiedLogin { arch, .. } => match arch {
                crate::gopclntab::Arch::X64 => "x86_64-unified-login",
                crate::gopclntab::Arch::Arm64 => "arm64-unified-login",
                crate::gopclntab::Arch::Unknown => "unified-login",
            },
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

/// The stock and patched gate state of one binary.
struct GateSet {
    stock: Vec<Gate>,
    patched: bool,
    blocked: bool,
}

/// Collects every gate the fixed signatures and the adaptive analyzer know.
///
/// The fixed scan covers the login and consumer-plan gates. The adaptive
/// analyzer adds the free-tier branch inside `checkFreeTierEligibility`, which
/// no fixed signature addresses, and keeps working when a newer build moves
/// the instructions. A blocked analyzer (ambiguous or partially patched
/// shape) contributes nothing so the fixed gates still work.
fn collect_gates(data: &[u8]) -> GateSet {
    let mut stock = fixed_stock_gates(data);
    let fixed_patched = !patched_gates(data).is_empty();
    let analysis = freetier::analyze(data);
    let semantic = region::analyze(data);
    if !analysis.blocked {
        stock.extend(adaptive_gates(analysis.stock));
    }
    if !semantic.blocked {
        stock.extend(semantic_gates(semantic.stock));
    }
    let unified = crate::unified::detect(data);
    let unified_patched = matches!(
        &unified,
        Ok(finding) if finding.state == crate::unified::State::Patched
    );
    if let Ok(finding) = &unified
        && finding.state == crate::unified::State::Stock
    {
        stock.push(Gate::UnifiedLogin {
            offset: finding.offset,
            arch: finding.arch,
        });
    }
    stock.sort_by_key(|gate| gate.offset());
    stock.dedup_by_key(|gate| gate.offset());
    let patched = fixed_patched
        || unified_patched
        || (!analysis.blocked && !analysis.patched.is_empty())
        || (!semantic.blocked && !semantic.patched.is_empty());
    GateSet {
        stock,
        patched,
        blocked: analysis.blocked || semantic.blocked,
    }
}

#[cfg(test)]
fn stock_gates(data: &[u8]) -> Vec<Gate> {
    collect_gates(data).stock
}

fn fixed_stock_gates(data: &[u8]) -> Vec<Gate> {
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

fn adaptive_gates(findings: Vec<freetier::Finding>) -> Vec<Gate> {
    findings
        .into_iter()
        .map(|finding| adaptive_gate(finding.offset, &finding.bytes, finding.label))
        .collect()
}

fn semantic_gates(findings: Vec<region::Finding>) -> Vec<Gate> {
    findings
        .into_iter()
        .map(|finding| adaptive_gate(finding.offset, &finding.bytes, finding.label))
        .collect()
}

fn adaptive_gate(offset: usize, bytes_in: &[u8], label: &'static str) -> Gate {
    let mut bytes = [0u8; 6];
    let len = bytes_in.len().min(bytes.len());
    bytes[..len].copy_from_slice(&bytes_in[..len]);
    Gate::Adaptive(BranchPatch {
        offset,
        len: len as u8,
        bytes,
        label,
    })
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

fn classify_state(data: &[u8]) -> State {
    let fixed_stock = fixed_stock_gates(data);
    let fixed_patched = !patched_gates(data).is_empty();
    let unified = crate::unified::detect(data);
    if unified.is_err() {
        return State::Unsupported;
    }
    let unified_stock = matches!(
        &unified,
        Ok(finding) if finding.state == crate::unified::State::Stock
    );
    let unified_patched = matches!(
        &unified,
        Ok(finding) if finding.state == crate::unified::State::Patched
    );
    let semantic = region::analyze(data);
    let semantic_stock = !semantic.blocked && !semantic.stock.is_empty();
    let semantic_patched = !semantic.blocked && !semantic.patched.is_empty();
    if !fixed_stock.is_empty() || semantic_stock || unified_stock {
        let analysis = freetier::analyze(data);
        let adaptive_patched = !analysis.blocked && !analysis.patched.is_empty();
        return classify_flags(
            true,
            fixed_patched || semantic_patched || unified_patched || adaptive_patched,
        );
    }
    let analysis = freetier::analyze(data);
    if analysis.blocked {
        return classify_flags(false, fixed_patched || semantic_patched || unified_patched);
    }
    classify_flags(
        !analysis.stock.is_empty(),
        fixed_patched || semantic_patched || unified_patched || !analysis.patched.is_empty(),
    )
}

fn classify_flags(stock: bool, patched: bool) -> State {
    if stock && patched {
        State::Partial
    } else if stock {
        State::Stock
    } else if patched {
        State::Patched
    } else {
        State::Unsupported
    }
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
    if let Err(error) = crate::unified::detect(&data) {
        return Err(format!(
            "unrecognized unified sign-in gate in agy v{} at {}: {error}; left untouched so the \
             binary is not corrupted",
            agy.version,
            agy.path.display()
        ));
    }
    let set = collect_gates(&data);
    let was_partial = set.patched;
    let blocked = set.blocked;
    let gates = set.stock;
    if gates.is_empty() {
        if was_partial {
            return Err(format!("{} is already patched", agy.path.display()));
        }
        if blocked {
            return Err(format!(
                "ambiguous eligibility gate shape in agy v{} at {}: left untouched so the \
                 binary is not corrupted; report the version.",
                agy.version,
                agy.path.display()
            ));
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
    if !was_partial {
        crate::vendor::verify(&agy.path, &data)?;
    }
    // Close the CLI before its bytes are rewritten: a running copy would keep
    // the old code in memory and, on Windows, keep the file locked.
    stop_agy(&agy.path);
    crate::atomic::verify_unchanged(&agy.path, &data)?;
    let backup = if was_partial {
        backup::stock_backup_for(&agy.path).map(|found| found.path)
    } else {
        let written = backup::write_backup(&agy.path, &agy.version, agy.size)?;
        let mut hasher = sha256::Sha256::new();
        hasher.update(&data);
        if written.hash != sha256::hex(&hasher.finalize()) {
            return Err(format!(
                "backup {} does not match the binary that was read; nothing was written",
                written.path.display()
            ));
        }
        Some(written.path)
    };
    let mut names: Vec<&str> = Vec::new();
    for gate in &gates {
        let name = gate.name(&data);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let patched = apply_gates(&data, &gates)?;
    install_signed(&agy.path, "patch", &patched)?;
    let verified = matches!(state_at(&agy.path), Ok(State::Patched));
    if !verified {
        let rolled_back = install_signed(&agy.path, "patch-rollback", &data).is_ok();
        return Err(format!(
            "verify-failed: {} did not read back as patched{}",
            agy.path.display(),
            if rolled_back {
                "; the original was restored"
            } else {
                "; rollback failed, restore from the backup"
            }
        ));
    }
    Ok(Applied {
        version: agy.version.clone(),
        signature: names.join("+"),
        backup,
    })
}

/// Writes every gate into a copy of `data` and fixes the PE headers.
fn apply_gates(data: &[u8], gates: &[Gate]) -> Result<Vec<u8>, String> {
    let mut patched = data.to_vec();
    for gate in gates {
        let offset = gate.offset();
        let (bytes, len) = gate.patched();
        let Some(slot) = offset
            .checked_add(len)
            .and_then(|end| patched.get_mut(offset..end))
        else {
            return Err("signature offset is out of range".to_owned());
        };
        slot.copy_from_slice(&bytes[..len]);
    }
    crate::pe::fixup_if_pe(&mut patched);
    Ok(patched)
}

/// Stops `agy` so the write is not blocked and the old build is not kept alive.
fn stop_agy(path: &Path) {
    crate::process::stop_path(path);
}

#[cfg(test)]
#[path = "patch_tests.rs"]
mod tests;
