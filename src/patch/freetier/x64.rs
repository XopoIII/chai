//! x86-64 instruction analysis for the free-tier eligibility gate.

use super::Outcome;

mod gate;
pub(super) use gate::{analyze_free_tier, analyze_selected_tier};

const FREE_TIE: &[u8] = b"free-tie";
const LABEL_FREE: &str = "x86_64-free-tier";
const LABEL_SELECTED: &str = "x86_64-selected-tier";

fn byte(buf: &[u8], offset: usize) -> Option<u8> {
    buf.get(offset).copied()
}

fn u32_at(buf: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn add_signed(base: usize, delta: isize) -> Option<usize> {
    let value = base as isize + delta;
    usize::try_from(value).ok()
}

fn rel32(buf: &[u8], offset: usize) -> Option<isize> {
    u32_at(buf, offset).map(|value| value as i32 as isize)
}

struct Branch {
    length: usize,
    patched: bool,
    target: usize,
    bytes: Vec<u8>,
}

fn decode_jne_or_jmp(buf: &[u8], off: usize, fn_end: usize) -> Option<Branch> {
    if off.checked_add(2)? > fn_end {
        return None;
    }
    let first = byte(buf, off)?;
    let second = byte(buf, off + 1)?;
    if first == 0x0f && second == 0x85 && off + 6 <= fn_end {
        let delta = rel32(buf, off + 2)?;
        let mut bytes = vec![0x90, 0xe9];
        bytes.extend_from_slice(buf.get(off + 2..off + 6)?);
        return Some(Branch {
            length: 6,
            patched: false,
            target: add_signed(off + 6, delta)?,
            bytes,
        });
    }
    if first == 0x90 && second == 0xe9 && off + 6 <= fn_end {
        let delta = rel32(buf, off + 2)?;
        return Some(Branch {
            length: 6,
            patched: true,
            target: add_signed(off + 6, delta)?,
            bytes: buf.get(off..off + 6)?.to_vec(),
        });
    }
    if first == 0xe9 && off + 6 <= fn_end && byte(buf, off + 5) == Some(0x90) {
        let delta = rel32(buf, off + 1)?;
        return Some(Branch {
            length: 6,
            patched: true,
            target: add_signed(off + 5, delta)?,
            bytes: buf.get(off..off + 6)?.to_vec(),
        });
    }
    if first == 0x75 {
        let delta = isize::from(second as i8);
        return Some(Branch {
            length: 2,
            patched: false,
            target: add_signed(off + 2, delta)?,
            bytes: vec![0xeb, second],
        });
    }
    if first == 0xeb {
        let delta = isize::from(second as i8);
        return Some(Branch {
            length: 2,
            patched: true,
            target: add_signed(off + 2, delta)?,
            bytes: buf.get(off..off + 2)?.to_vec(),
        });
    }
    None
}

fn modrm_len(buf: &[u8], off: usize, end: usize) -> Option<usize> {
    if off >= end {
        return None;
    }
    let modrm = byte(buf, off)?;
    let mode = (modrm >> 6) & 3;
    let rm = modrm & 7;
    if mode == 3 {
        return Some(1);
    }
    let mut length = 1usize;
    let mut base = rm;
    if rm == 4 {
        if off + 1 >= end {
            return None;
        }
        base = byte(buf, off + 1)? & 7;
        length += 1;
    }
    match mode {
        0 => {
            if base == 5 {
                length += 4;
            }
        }
        1 => length += 1,
        2 => length += 4,
        _ => {}
    }
    if off + length > end {
        return None;
    }
    Some(length)
}

#[expect(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    reason = "x86-64 instruction decoder mirrors the reference analyzer"
)]
fn is_early_return_nil(buf: &[u8], pos: usize, fn_end: usize) -> bool {
    if pos >= fn_end {
        return false;
    }
    let mut cur = pos;
    let mut has_zero_eax = false;
    let mut jumps = 0usize;
    for _ in 0..16 {
        if cur >= fn_end {
            break;
        }
        let mut ptr = cur;
        if byte(buf, ptr) == Some(0x66) && ptr + 1 < fn_end {
            ptr += 1;
        }
        let mut rex = 0u8;
        if let Some(prefix) = byte(buf, ptr)
            && (0x40..=0x4f).contains(&prefix)
        {
            rex = prefix;
            ptr += 1;
            if ptr >= fn_end {
                return false;
            }
        }
        let Some(op) = byte(buf, ptr) else {
            return false;
        };
        if op == 0xc3 && rex == 0 {
            return has_zero_eax;
        }
        if op == 0x90 || op == 0xc9 || (0x58..=0x5f).contains(&op) {
            cur = ptr + 1;
            continue;
        }
        if op == 0x0f && byte(buf, ptr + 1) == Some(0x1f) {
            let Some(length) = modrm_len(buf, ptr + 2, fn_end) else {
                return false;
            };
            cur = ptr + 2 + length;
            continue;
        }
        if op == 0xe8 {
            return false;
        }
        if op == 0xeb && rex == 0 && ptr + 2 <= fn_end && jumps < 2 {
            let Some(delta) = byte(buf, ptr + 1).map(|value| isize::from(value as i8)) else {
                return false;
            };
            let Some(target) = add_signed(ptr + 2, delta) else {
                return false;
            };
            if target >= fn_end {
                return false;
            }
            jumps += 1;
            cur = target;
            continue;
        }
        if op == 0xe9 && rex == 0 && ptr + 5 <= fn_end && jumps < 2 {
            let Some(delta) = rel32(buf, ptr + 1) else {
                return false;
            };
            let Some(target) = add_signed(ptr + 5, delta) else {
                return false;
            };
            if target >= fn_end {
                return false;
            }
            jumps += 1;
            cur = target;
            continue;
        }
        if (op == 0x31 || op == 0x33) && ptr + 1 < fn_end {
            let Some(modrm) = byte(buf, ptr + 1) else {
                return false;
            };
            let Some(length) = modrm_len(buf, ptr + 1, fn_end) else {
                return false;
            };
            if ((modrm >> 6) & 3) == 3 {
                let mut reg = (modrm >> 3) & 7;
                if rex & 4 != 0 {
                    reg |= 8;
                }
                let mut rm = modrm & 7;
                if rex & 1 != 0 {
                    rm |= 8;
                }
                if reg == 0 && rm == 0 {
                    has_zero_eax = true;
                }
            }
            cur = ptr + 1 + length;
            continue;
        }
        if (0xb8..=0xbf).contains(&op) {
            let immediate = if rex & 8 != 0 { 8 } else { 4 };
            if ptr + 1 + immediate > fn_end {
                return false;
            }
            let Some(imm) = buf.get(ptr + 1..ptr + 1 + immediate) else {
                return false;
            };
            let mut reg = op - 0xb8;
            if rex & 1 != 0 {
                reg |= 8;
            }
            if reg == 0 {
                has_zero_eax = imm.iter().all(|value| *value == 0);
            }
            cur = ptr + 1 + immediate;
            continue;
        }
        if op == 0xc7 && byte(buf, ptr + 1).is_some_and(|m| (m & 0x38) == 0) {
            let Some(modrm) = byte(buf, ptr + 1) else {
                return false;
            };
            let Some(length) = modrm_len(buf, ptr + 1, fn_end) else {
                return false;
            };
            if ptr + 1 + length + 4 > fn_end {
                return false;
            }
            let mut rm = modrm & 7;
            if rex & 1 != 0 {
                rm |= 8;
            }
            if ((modrm >> 6) & 3) == 3 && rm == 0 {
                has_zero_eax = u32_at(buf, ptr + 1 + length) == Some(0);
            }
            cur = ptr + 1 + length + 4;
            continue;
        }
        if op == 0x83 {
            let Some(length) = modrm_len(buf, ptr + 1, fn_end) else {
                return false;
            };
            if ptr + 1 + length + 1 > fn_end {
                return false;
            }
            cur = ptr + 1 + length + 1;
            continue;
        }
        if op == 0x81 {
            let Some(length) = modrm_len(buf, ptr + 1, fn_end) else {
                return false;
            };
            if ptr + 1 + length + 4 > fn_end {
                return false;
            }
            cur = ptr + 1 + length + 4;
            continue;
        }
        if op == 0x89 || op == 0x8b || op == 0x8d {
            let Some(length) = modrm_len(buf, ptr + 1, fn_end) else {
                return false;
            };
            cur = ptr + 1 + length;
            continue;
        }
        return false;
    }
    false
}

fn skip_nops(buf: &[u8], off: usize, limit: usize) -> usize {
    let mut cur = off;
    while cur < limit {
        if byte(buf, cur) == Some(0x90) {
            cur += 1;
            continue;
        }
        if byte(buf, cur) == Some(0x66) && byte(buf, cur + 1) == Some(0x90) {
            cur += 2;
            continue;
        }
        let mut ptr = cur;
        if byte(buf, ptr) == Some(0x66) && ptr + 1 < limit {
            ptr += 1;
        }
        if byte(buf, ptr) == Some(0x0f)
            && byte(buf, ptr + 1) == Some(0x1f)
            && let Some(length) = modrm_len(buf, ptr + 2, limit)
            && length > 0
        {
            cur = ptr + 2 + length;
            continue;
        }
        break;
    }
    cur
}

#[expect(
    clippy::cognitive_complexity,
    reason = "x86-64 instruction decoder mirrors the reference analyzer"
)]
fn mismatch_trampoline_end(
    buf: &[u8],
    start: usize,
    expected_loop_top: usize,
    fn_end: usize,
) -> Option<usize> {
    let limit = start.saturating_add(0x20).min(fn_end);
    let mut cur = start;
    for _ in 0..8 {
        if cur < start || cur >= limit {
            break;
        }
        let mut ptr = cur;
        if byte(buf, ptr) == Some(0x66) && ptr + 1 < limit {
            ptr += 1;
        }
        let mut rex = 0u8;
        if let Some(prefix) = byte(buf, ptr)
            && (0x40..=0x4f).contains(&prefix)
        {
            rex = prefix;
            ptr += 1;
            if ptr >= limit {
                return None;
            }
        }
        let op = byte(buf, ptr)?;
        if op == 0x90 {
            cur = ptr + 1;
            continue;
        }
        if op == 0x0f && byte(buf, ptr + 1) == Some(0x1f) {
            let length = modrm_len(buf, ptr + 2, limit)?;
            cur = ptr + 2 + length;
            continue;
        }
        if op == 0xeb && rex == 0 && ptr + 2 <= fn_end {
            let dst = add_signed(ptr + 2, isize::from(byte(buf, ptr + 1)? as i8))?;
            return (dst == expected_loop_top).then_some(ptr + 2);
        }
        if op == 0xe9 && rex == 0 && ptr + 5 <= fn_end {
            let dst = add_signed(ptr + 5, rel32(buf, ptr + 1)?)?;
            return (dst == expected_loop_top).then_some(ptr + 5);
        }
        if matches!(op, 0x89 | 0x8b | 0x8d | 0x31 | 0x33) {
            let length = modrm_len(buf, ptr + 1, limit)?;
            cur = ptr + 1 + length;
            continue;
        }
        if (0xb8..=0xbf).contains(&op) {
            let immediate = if rex & 8 != 0 { 8 } else { 4 };
            if ptr + 1 + immediate > limit {
                return None;
            }
            cur = ptr + 1 + immediate;
            continue;
        }
        if op == 0xc7 && byte(buf, ptr + 1).is_some_and(|m| (m & 0x38) == 0) {
            let length = modrm_len(buf, ptr + 1, limit)?;
            if ptr + 1 + length + 4 > limit {
                return None;
            }
            cur = ptr + 1 + length + 4;
            continue;
        }
        return None;
    }
    None
}

struct Candidate {
    j_off: usize,
    patched: bool,
    bytes: Vec<u8>,
    has_match_body: bool,
    is_allowed_exit: bool,
}

fn finalize(candidates: Vec<Candidate>, label: &'static str) -> Outcome {
    let mut ineligible = Vec::new();
    let mut allowed = Vec::new();
    for candidate in candidates {
        if candidate.has_match_body {
            ineligible.push(candidate);
        } else if candidate.is_allowed_exit {
            allowed.push(candidate);
        }
    }
    if ineligible.is_empty() {
        return Outcome::Missing;
    }
    if ineligible.len() > 1 {
        return Outcome::Ambiguous;
    }
    if allowed.iter().any(|item| item.patched) {
        return Outcome::Corrupted;
    }
    let Some(hit) = ineligible.into_iter().next() else {
        return Outcome::Missing;
    };
    if hit.patched {
        Outcome::Patched { offset: hit.j_off }
    } else {
        Outcome::Stock {
            offset: hit.j_off,
            patch: hit.bytes,
            label,
        }
    }
}

fn decode_tail_branch(buf: &[u8], br_q: usize, fn_end: usize) -> Option<(usize, usize, bool)> {
    let first = byte(buf, br_q)?;
    let second = byte(buf, br_q + 1)?;
    if first == 0x0f && second == 0x85 && br_q + 6 <= fn_end {
        let target = add_signed(br_q + 6, rel32(buf, br_q + 2)?)?;
        return Some((target, br_q + 6, false));
    }
    if first == 0x75 {
        let target = add_signed(br_q + 2, isize::from(second as i8))?;
        return Some((target, br_q + 2, false));
    }
    if first == 0x0f && second == 0x84 && br_q + 6 <= fn_end {
        let target = add_signed(br_q + 6, rel32(buf, br_q + 2)?)?;
        return Some((target, br_q + 6, true));
    }
    if first == 0x74 {
        let target = add_signed(br_q + 2, isize::from(second as i8))?;
        return Some((target, br_q + 2, true));
    }
    None
}

fn branch_dest(buf: &[u8], at: usize, fn_end: usize) -> Option<usize> {
    let first = byte(buf, at)?;
    let second = byte(buf, at + 1)?;
    if first == 0x0f && (0x80..=0x8f).contains(&second) && at + 6 <= fn_end {
        return add_signed(at + 6, rel32(buf, at + 2)?);
    }
    if (0x70..=0x7f).contains(&first) {
        return add_signed(at + 2, isize::from(second as i8));
    }
    None
}
