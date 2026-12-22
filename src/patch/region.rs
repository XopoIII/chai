//! Semantic CLI eligibility gate analysis for Go binaries.
//!
//! The fixed CLI signatures pin stack and register layouts, so they stop
//! matching when a new `agy` build reallocates the frame. This analyzer uses
//! the Go symbol table to find the CLI auth gates and
//! `backend.IneligibilityFromResult`, then verifies each gate by its control
//! flow: the nil check and the `hasValidAuth` check must jump to the same
//! eligible branch and the failure path must call the ineligibility builder.
//! Registers and stack offsets are free to change.
//!
//! - x64: `test reg,reg; je eligible; cmp byte [reg+8],0; jne eligible;
//!   ...; call IneligibilityFromResult`. The `cmp` is replaced with NOPs, so
//!   the flags from `test reg,reg` (non-zero) keep `jne` taken.
//! - arm64: `cbz xB,eligible; ldrb wF,[xB,#8]; tbnz wF,#0,eligible;
//!   ...; bl IneligibilityFromResult`. `ldrb` becomes `mov wF,#1`.
//!
//! The login handler calls the ineligibility builder right after checking the
//! flag. `checkConsumerPlanEligibility` added in CLI 1.6.2 runs a callback and
//! a second flag check between the flag test and that call, so the call may sit
//! inside a bounded instruction window instead of the immediately next
//! instruction.

use crate::gopclntab::{Arch, FuncRange};

#[cfg(test)]
#[path = "region_tests.rs"]
mod tests;

/// One stock gate the caller can flip in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) offset: usize,
    pub(crate) bytes: Vec<u8>,
    pub(crate) label: &'static str,
}

/// Everything the analyzer learned about one binary.
#[derive(Debug, Default)]
pub(crate) struct Analysis {
    pub(crate) stock: Vec<Finding>,
    pub(crate) patched: Vec<usize>,
    /// A slice carried a gate shape that could not be classified safely.
    pub(crate) blocked: bool,
}

enum Outcome {
    Stock(Finding),
    Patched(usize),
    Missing,
    Ambiguous,
}

const INELIGIBLE: &[&str] = &["backend.IneligibilityFromResult"];

/// Go functions that carry a flag-checked eligibility gate.
const GATE_FUNCTIONS: &[&str] = &[
    "backend.(*ServerBackend).handleAuthResult.func1",
    "backend.(*ServerBackend).checkConsumerPlanEligibility",
];

/// Farthest the ineligibility call may sit after the flag branch.
///
/// The login gate calls it immediately (or after `mov rax,reg`); the consumer
/// plan gate runs a callback and one more check first.
const CALL_WINDOW: usize = 64;

/// Analyzes every container slice that carries a CLI auth gate.
pub(crate) fn analyze(data: &[u8]) -> Analysis {
    let handlers = crate::gopclntab::find_functions(data, GATE_FUNCTIONS);
    let callees = crate::gopclntab::find_functions(data, INELIGIBLE);
    let mut analysis = Analysis::default();
    if handlers.is_empty() {
        return analysis;
    }
    let mut slices: Vec<(usize, Arch)> = Vec::new();
    for func in &handlers {
        let key = (func.slice, func.arch);
        if !slices.contains(&key) {
            slices.push(key);
        }
    }
    for (slice, arch) in slices {
        let group: Vec<&FuncRange> = handlers
            .iter()
            .filter(|func| func.slice == slice && func.arch == arch)
            .collect();
        let Some(callee) = callees
            .iter()
            .find(|func| func.slice == slice && func.arch == arch)
        else {
            continue;
        };
        for func in &group {
            let outcome = match arch {
                Arch::X64 => analyze_x64(data, func, callee.start),
                Arch::Arm64 => analyze_arm64(data, func, callee.start),
                Arch::Unknown => Outcome::Missing,
            };
            match outcome {
                Outcome::Ambiguous => {
                    analysis.blocked = true;
                    return analysis;
                }
                Outcome::Missing => {}
                Outcome::Stock(finding) => analysis.stock.push(finding),
                Outcome::Patched(offset) => analysis.patched.push(offset),
            }
        }
    }
    analysis
}

fn gate_label(func: &FuncRange, arch: Arch) -> &'static str {
    let consumer = func.name.ends_with("checkConsumerPlanEligibility");
    match (arch, consumer) {
        (Arch::X64, false) => "x86_64-region",
        (Arch::X64, true) => "x86_64-consumer-plan",
        (Arch::Arm64, false) => "arm64-region",
        (Arch::Arm64, true) => "arm64-consumer-plan",
        (Arch::Unknown, _) => "region",
    }
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn add_signed(base: usize, delta: isize) -> Option<usize> {
    usize::try_from(base as isize + delta).ok()
}

fn sign_extend(value: u32, bits: u32) -> isize {
    let shift = 32 - bits;
    ((value << shift) as i32 >> shift) as isize
}

/// `test r64,r64`: returns `(length, register)`.
fn x64_test_reg(data: &[u8], pos: usize) -> Option<(usize, u8)> {
    let rex = *data.get(pos)?;
    if (rex & 0xF8) != 0x48 || *data.get(pos + 1)? != 0x85 {
        return None;
    }
    let modrm = *data.get(pos + 2)?;
    if (modrm & 0xC0) != 0xC0 {
        return None;
    }
    let reg = ((modrm >> 3) & 7) | ((rex & 4) << 1);
    let rm = (modrm & 7) | ((rex & 1) << 3);
    (reg == rm).then_some((3, reg))
}

/// `je rel32`: returns `(length, target)`.
fn x64_je(data: &[u8], pos: usize) -> Option<(usize, usize)> {
    if data.get(pos..pos + 2)? != [0x0F, 0x84] {
        return None;
    }
    let rel = u32_at(data, pos + 2)? as i32 as isize;
    Some((6, add_signed(pos + 6, rel)?))
}

/// `jne rel32`: returns `(length, target)`.
fn x64_jne(data: &[u8], pos: usize) -> Option<(usize, usize)> {
    if data.get(pos..pos + 2)? != [0x0F, 0x85] {
        return None;
    }
    let rel = u32_at(data, pos + 2)? as i32 as isize;
    Some((6, add_signed(pos + 6, rel)?))
}

/// `cmp byte ptr [reg+8],0`: returns `(length, register)`.
fn x64_cmp_flag(data: &[u8], pos: usize) -> Option<(usize, u8)> {
    let mut at = pos;
    let mut extension = 0u8;
    if data.get(at) == Some(&0x41) {
        extension = 8;
        at += 1;
    }
    if data.get(at) != Some(&0x80) {
        return None;
    }
    let modrm = *data.get(at + 1)?;
    if (modrm & 0xF8) != 0x78 {
        return None;
    }
    let rm = modrm & 7;
    if rm == 4 {
        return None;
    }
    if data.get(at + 2) != Some(&0x08) || data.get(at + 3) != Some(&0x00) {
        return None;
    }
    Some((at + 4 - pos, rm | extension))
}

/// Finds a `call` to `callee` within `limit` bytes starting at `pos`.
fn x64_calls_callee(data: &[u8], pos: usize, limit: usize, callee: usize) -> bool {
    let end = pos.saturating_add(limit).min(data.len().saturating_sub(4));
    let mut at = pos;
    while at < end {
        if data.get(at) == Some(&0xE8)
            && let Some(rel) = u32_at(data, at + 1).map(|value| value as i32 as isize)
            && add_signed(at + 5, rel) == Some(callee)
        {
            return true;
        }
        at += 1;
    }
    false
}

fn analyze_x64(data: &[u8], func: &FuncRange, callee: usize) -> Outcome {
    let start = func.start;
    let end = func.end.min(data.len());
    if start >= end {
        return Outcome::Missing;
    }
    let mut hits: Vec<Outcome> = Vec::new();
    let mut pos = start;
    while pos + 3 <= end {
        let Some((test_len, reg)) = x64_test_reg(data, pos) else {
            pos += 1;
            continue;
        };
        let je_pos = pos + test_len;
        let Some((_, eligible)) = x64_je(data, je_pos) else {
            pos += 1;
            continue;
        };
        let flag_pos = je_pos + 6;
        if flag_pos >= end {
            pos += 1;
            continue;
        }
        if let Some((cmp_len, cmp_reg)) = x64_cmp_flag(data, flag_pos) {
            if cmp_reg != reg {
                pos += 1;
                continue;
            }
            let jne_pos = flag_pos + cmp_len;
            if let Some((_, other)) = x64_jne(data, jne_pos)
                && other == eligible
                && x64_calls_callee(data, jne_pos + 6, CALL_WINDOW, callee)
            {
                hits.push(Outcome::Stock(Finding {
                    offset: flag_pos,
                    bytes: vec![0x90; cmp_len],
                    label: gate_label(func, Arch::X64),
                }));
            }
            pos += 1;
            continue;
        }
        let mut nop_len = 0usize;
        if data.get(flag_pos..flag_pos + 4) == Some(&[0x90, 0x90, 0x90, 0x90])
            && data.get(flag_pos + 4..flag_pos + 6) == Some(&[0x0F, 0x85])
        {
            nop_len = 4;
        } else if data.get(flag_pos..flag_pos + 5) == Some(&[0x90, 0x90, 0x90, 0x90, 0x90])
            && data.get(flag_pos + 5..flag_pos + 7) == Some(&[0x0F, 0x85])
        {
            nop_len = 5;
        }
        if nop_len > 0 {
            let jne_pos = flag_pos + nop_len;
            if let Some((_, other)) = x64_jne(data, jne_pos)
                && other == eligible
                && x64_calls_callee(data, jne_pos + 6, CALL_WINDOW, callee)
            {
                hits.push(Outcome::Patched(flag_pos));
            }
        }
        pos += 1;
    }
    finish(hits)
}

/// `cbz xB, target` (64-bit): returns `(target, register)`.
fn arm64_cbz(word: u32, pos: usize) -> Option<(usize, u8)> {
    if (word & 0xFF00_0000) != 0xB400_0000 {
        return None;
    }
    let imm = sign_extend((word >> 5) & 0x7_ffff, 19);
    Some((add_signed(pos, imm * 4)?, (word & 0x1f) as u8))
}

/// `ldrb wF,[xB,#8]`: returns `(F, B)`.
fn arm64_ldrb_flag(word: u32) -> Option<(u8, u8)> {
    if (word & 0xFFFF_FC00) != 0x3940_2000 {
        return None;
    }
    Some(((word & 0x1f) as u8, ((word >> 5) & 0x1f) as u8))
}

/// `tbnz wF,#0,target`: returns `(target, F)`.
fn arm64_tbnz_bit0(word: u32, pos: usize) -> Option<(usize, u8)> {
    if (word & 0xFF00_0000) != 0x3700_0000 {
        return None;
    }
    let bit = ((word >> 19) & 0x1f) | (((word >> 31) & 1) << 5);
    if bit != 0 {
        return None;
    }
    let imm = sign_extend((word >> 5) & 0x3fff, 14);
    Some((add_signed(pos, imm * 4)?, (word & 0x1f) as u8))
}

fn arm64_mov_flag_one(word: u32) -> Option<u8> {
    if (word & 0xFFFF_FFE0) != 0x5280_0020 {
        return None;
    }
    let reg = (word & 0x1f) as u8;
    (reg != 31).then_some(reg)
}

fn arm64_bl_to(data: &[u8], pos: usize, callee: usize) -> bool {
    let Some(word) = u32_at(data, pos) else {
        return false;
    };
    if (word & 0xFC00_0000) != 0x9400_0000 {
        return false;
    }
    let imm = sign_extend(word & 0x03ff_ffff, 26);
    add_signed(pos, imm * 4) == Some(callee)
}

/// Accepts a `bl callee` within the bounded window after the flag branch.
///
/// The login gate calls the builder right after the check; the consumer plan
/// gate runs a callback and one more flag test first. Both still resolve to
/// the same ineligibility builder inside the window.
fn arm64_calls_callee(data: &[u8], pos: usize, callee: usize) -> bool {
    let end = pos.saturating_add(CALL_WINDOW).min(data.len());
    let mut at = pos;
    while at.saturating_add(4) <= end {
        if arm64_bl_to(data, at, callee) {
            return true;
        }
        at = at.saturating_add(4);
    }
    false
}

fn analyze_arm64(data: &[u8], func: &FuncRange, callee: usize) -> Outcome {
    let start = func.start;
    let end = func.end.min(data.len());
    if start + 8 > end {
        return Outcome::Missing;
    }
    let mut hits: Vec<Outcome> = Vec::new();
    let mut pos = start + 4;
    while pos + 8 <= end {
        let Some(word) = u32_at(data, pos) else {
            break;
        };
        if let Some((flag_reg, base_reg)) = arm64_ldrb_flag(word) {
            let Some((eligible, cbz_reg)) =
                u32_at(data, pos - 4).and_then(|prev| arm64_cbz(prev, pos - 4))
            else {
                pos += 4;
                continue;
            };
            let Some((tbnz_target, tbnz_reg)) =
                u32_at(data, pos + 4).and_then(|next| arm64_tbnz_bit0(next, pos + 4))
            else {
                pos += 4;
                continue;
            };
            if cbz_reg == base_reg
                && tbnz_reg == flag_reg
                && tbnz_target == eligible
                && arm64_calls_callee(data, pos + 8, callee)
            {
                let patched = 0x5280_0020 | u32::from(flag_reg);
                hits.push(Outcome::Stock(Finding {
                    offset: pos,
                    bytes: patched.to_le_bytes().to_vec(),
                    label: gate_label(func, Arch::Arm64),
                }));
            }
            pos += 4;
            continue;
        }
        if let Some(flag_reg) = arm64_mov_flag_one(word) {
            let Some((eligible, _cbz_reg)) =
                u32_at(data, pos - 4).and_then(|prev| arm64_cbz(prev, pos - 4))
            else {
                pos += 4;
                continue;
            };
            let Some((tbnz_target, tbnz_reg)) =
                u32_at(data, pos + 4).and_then(|next| arm64_tbnz_bit0(next, pos + 4))
            else {
                pos += 4;
                continue;
            };
            if tbnz_reg == flag_reg
                && tbnz_target == eligible
                && arm64_calls_callee(data, pos + 8, callee)
            {
                hits.push(Outcome::Patched(pos));
            }
        }
        pos += 4;
    }
    finish(hits)
}

fn finish(mut hits: Vec<Outcome>) -> Outcome {
    match hits.len() {
        0 => Outcome::Missing,
        1 => hits.remove(0),
        _ => Outcome::Ambiguous,
    }
}
