//! ARM64 instruction analysis for the free-tier eligibility gate.

use crate::gopclntab::FuncRange;
use crate::patch::freetier::Outcome;

const LABEL_FREE: &str = "arm64-free-tier";
const LABEL_SELECTED: &str = "arm64-selected-tier";

fn u32_at(buf: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn add_signed(base: usize, delta: isize) -> Option<usize> {
    usize::try_from(base as isize + delta).ok()
}

fn sign_extend(value: u32, bits: u32) -> isize {
    let shift = 32 - bits;
    ((value << shift) as i32 >> shift) as isize
}

fn decode_bne(w: u32, offset: usize) -> Option<usize> {
    if (w & 0xff00_001f) != 0x5400_0001 {
        return None;
    }
    let imm = sign_extend((w >> 5) & 0x7_ffff, 19);
    add_signed(offset, imm * 4)
}

fn decode_cond_branch(w: u32, offset: usize) -> Option<usize> {
    if (w & 0xff00_0010) != 0x5400_0000 {
        return None;
    }
    let imm = sign_extend((w >> 5) & 0x7_ffff, 19);
    add_signed(offset, imm * 4)
}

fn decode_uncond(w: u32, offset: usize) -> Option<usize> {
    if (w & 0xfc00_0000) != 0x1400_0000 {
        return None;
    }
    let imm = sign_extend(w & 0x03ff_ffff, 26);
    add_signed(offset, imm * 4)
}

fn is_early_return_nil(buf: &[u8], start: usize, fn_end: usize) -> bool {
    if start + 4 > fn_end {
        return false;
    }
    let mut pos = start;
    if let Some(word) = u32_at(buf, start)
        && let Some(target) = decode_uncond(word, start)
        && target + 4 <= fn_end
    {
        pos = target;
    }
    let limit = pos.saturating_add(0x28).min(fn_end);
    let mut has_zero_x0 = false;
    let mut off = pos;
    while off + 4 <= limit {
        let Some(word) = u32_at(buf, off) else {
            return false;
        };
        if (word & 0xfc00_0000) == 0x9400_0000 || (word & 0xffff_fc1f) == 0xd63f_0000 {
            return false;
        }
        if matches!(word, 0xaa1f_03e0 | 0x2a1f_03e0 | 0xd280_0000 | 0x5280_0000) {
            has_zero_x0 = true;
        }
        if word == 0xd65f_03c0 {
            return has_zero_x0;
        }
        off += 4;
    }
    false
}

struct Candidate {
    j_off: usize,
    patched: bool,
    bytes: Vec<u8>,
    has_match_body: bool,
    is_allowed_exit: bool,
}

fn finalize(candidates: Vec<Candidate>) -> Outcome {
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
            label: LABEL_FREE,
        }
    }
}

#[expect(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    reason = "ARM64 control-flow analysis mirrors the reference analyzer"
)]
pub(super) fn analyze_free_tier(buf: &[u8], func: &FuncRange) -> Outcome {
    let fn_start = func.start;
    let fn_end = func.end.min(buf.len());
    if fn_start >= fn_end {
        return Outcome::Missing;
    }
    let mut candidates = Vec::new();
    let mut p = fn_start;
    while p.saturating_add(20) <= fn_end {
        let Some(w0) = u32_at(buf, p) else {
            break;
        };
        if (w0 & 0x7fff_fc1f) != 0x7100_241f {
            p += 4;
            continue;
        }
        let Some(w1) = u32_at(buf, p + 4) else {
            break;
        };
        let (patched, target) = if let Some(target) = decode_bne(w1, p + 4) {
            (false, target)
        } else if let Some(target) = decode_uncond(w1, p + 4) {
            (true, target)
        } else {
            p += 4;
            continue;
        };
        let delta = target as isize - (p + 4) as isize;
        if delta % 4 != 0 {
            p += 4;
            continue;
        }
        let off26 = delta / 4;
        if !(-(1isize << 25)..(1isize << 25)).contains(&off26) {
            p += 4;
            continue;
        }
        let patched_word = 0x1400_0000 | ((off26 & 0x03ff_ffff) as u32);
        let bytes = patched_word.to_le_bytes().to_vec();

        if target >= fn_start && target < p {
            let lim = p.saturating_add(0x48).min(fn_end.saturating_sub(8));
            let mut tail_end: Option<usize> = None;
            let mut inter_bne = 0usize;
            let mut q = p + 8;
            while q <= lim {
                let (Some(wq0), Some(wq1)) = (u32_at(buf, q), u32_at(buf, q + 4)) else {
                    break;
                };
                if (wq0 & 0x7fff_fc1f) == 0x7101_c81f && decode_bne(wq1, q + 4) == Some(target) {
                    tail_end = Some(q + 8);
                    break;
                }
                if decode_bne(wq0, q) == Some(target) {
                    inter_bne += 1;
                }
                q += 4;
            }
            let Some(tail_end) = tail_end else {
                p += 4;
                continue;
            };
            if inter_bne < 1 {
                p += 4;
                continue;
            }
            let scan_end = target.saturating_add(0x30).min(p);
            let mut exit_dests = Vec::new();
            let mut r = target;
            while r < scan_end {
                if let Some(word) = u32_at(buf, r)
                    && let Some(dest) = decode_cond_branch(word, r)
                    && dest >= tail_end
                {
                    exit_dests.push(dest);
                }
                r += 4;
            }
            if exit_dests.is_empty() {
                p += 4;
                continue;
            }
            let is_break_only = exit_dests.iter().all(|dest| *dest == tail_end);
            let is_early_ret = !is_break_only && is_early_return_nil(buf, tail_end, fn_end);
            let is_allowed = is_break_only || is_early_ret;
            let has_match = !is_allowed && exit_dests.iter().any(|dest| *dest > tail_end);
            candidates.push(Candidate {
                j_off: p + 4,
                patched,
                bytes,
                has_match_body: has_match,
                is_allowed_exit: is_allowed,
            });
            p += 4;
            continue;
        }

        let tramp_max = p.saturating_add(0x50).min(fn_end);
        if target <= p + 4 || target >= tramp_max {
            p += 4;
            continue;
        }
        let lim = p.saturating_add(0x48).min(fn_end.saturating_sub(8));
        let mut tail_end: Option<usize> = None;
        let mut loop_top: Option<usize> = None;
        let mut inter_bne = 0usize;
        let mut q = p + 8;
        while q <= lim {
            let (Some(wq0), Some(wq1)) = (u32_at(buf, q), u32_at(buf, q + 4)) else {
                break;
            };
            if (wq0 & 0x7fff_fc1f) == 0x7101_c81f && (wq1 & 0xff00_001f) == 0x5400_0000 {
                let imm = sign_extend((wq1 >> 5) & 0x7_ffff, 19);
                if let Some(beq_target) = add_signed(q + 4, imm * 4)
                    && beq_target >= fn_start
                    && beq_target < p
                {
                    loop_top = Some(beq_target);
                    tail_end = Some(q + 8);
                    break;
                }
            }
            if decode_bne(wq0, q) == Some(target) {
                inter_bne += 1;
            }
            q += 4;
        }
        let (Some(tail_end), Some(loop_top)) = (tail_end, loop_top) else {
            p += 4;
            continue;
        };
        if inter_bne < 1 {
            p += 4;
            continue;
        }
        let tail_lim = tail_end.saturating_add(0x18).min(fn_end);
        if target < tail_end || target >= tail_lim {
            p += 4;
            continue;
        }
        let t_lim = target.saturating_add(0x18).min(fn_end.saturating_sub(4));
        let mut trampoline_end: Option<usize> = None;
        let mut off = target;
        while off <= t_lim {
            let Some(word) = u32_at(buf, off) else {
                break;
            };
            if (word & 0xfc00_0000) == 0x9400_0000
                || (word & 0xffff_fc1f) == 0xd63f_0000
                || word == 0xd65f_03c0
            {
                break;
            }
            if decode_uncond(word, off) == Some(loop_top) {
                trampoline_end = Some(off + 4);
                break;
            }
            off += 4;
        }
        let Some(trampoline_end) = trampoline_end else {
            p += 4;
            continue;
        };
        let scan_end = loop_top.saturating_add(0x48).min(p);
        let mut has_exit = false;
        let mut r = loop_top;
        while r < scan_end {
            if let Some(word) = u32_at(buf, r)
                && let Some(dest) = decode_cond_branch(word, r)
                && dest >= trampoline_end
                && dest < fn_end
            {
                has_exit = true;
                break;
            }
            r += 4;
        }
        if !has_exit {
            p += 4;
            continue;
        }
        candidates.push(Candidate {
            j_off: p + 4,
            patched,
            bytes,
            has_match_body: true,
            is_allowed_exit: false,
        });
        p += 4;
    }
    finalize(candidates)
}

#[expect(
    clippy::excessive_nesting,
    reason = "ARM64 control-flow analysis mirrors the reference analyzer"
)]
pub(super) fn analyze_selected_tier(buf: &[u8], func: &FuncRange) -> Outcome {
    let fn_start = func.start;
    let fn_end = func.end.min(buf.len());
    if fn_start >= fn_end {
        return Outcome::Missing;
    }
    let mut cbz_hits: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut branch_hits: Vec<usize> = Vec::new();
    let mut p = fn_start;
    while p + 4 <= fn_end {
        let Some(word) = u32_at(buf, p) else {
            break;
        };
        if (word & 0x7f00_0000) == 0x3400_0000 {
            let imm = sign_extend((word >> 5) & 0x7_ffff, 19);
            if let Some(target) = add_signed(p, imm * 4)
                && target > p
                && target < fn_end
                && is_early_return_nil(buf, target, fn_end)
            {
                let delta = target as isize - p as isize;
                if delta % 4 == 0 {
                    let off26 = delta / 4;
                    if (-(1isize << 25)..(1isize << 25)).contains(&off26) {
                        let patched = 0x1400_0000 | ((off26 & 0x03ff_ffff) as u32);
                        cbz_hits.push((p, patched.to_le_bytes().to_vec()));
                    }
                }
            }
            p += 4;
            continue;
        }
        if let Some(target) = decode_uncond(word, p)
            && target > p
            && target < fn_end
            && is_early_return_nil(buf, target, fn_end)
        {
            branch_hits.push(p);
        }
        p += 4;
    }
    if cbz_hits.len() > 1 {
        return Outcome::Ambiguous;
    }
    if let Some((offset, patch)) = cbz_hits.pop() {
        return Outcome::Stock {
            offset,
            patch,
            label: LABEL_SELECTED,
        };
    }
    if branch_hits.len() > 1 {
        return Outcome::Ambiguous;
    }
    match branch_hits.pop() {
        Some(offset) => Outcome::Patched { offset },
        None => Outcome::Missing,
    }
}
