//! Gate locators on top of the x86-64 decoder.

use super::{
    Branch, Candidate, FREE_TIE, LABEL_FREE, LABEL_SELECTED, add_signed, branch_dest, byte,
    decode_jne_or_jmp, decode_tail_branch, finalize, is_early_return_nil, mismatch_trampoline_end,
    rel32, skip_nops,
};
use crate::gopclntab::FuncRange;
use crate::patch::freetier::Outcome;

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// The two symbols the free-tier gate lives under across Go builds.
fn is_check_free_tier(name: &str) -> bool {
    name.ends_with(".checkFreeTierEligibility") || name.ends_with("/checkFreeTierEligibility")
}

/// On some builds the stock branch skips the literal with a forward jump and
/// closes the loop from the far side, so the regular back-jump analysis sees
/// no candidate. Recognise that shape in `checkFreeTierEligibility` and return
/// the smallest exit from the loop body; the selected-tier convergence gate
/// sits right after it.
#[expect(
    clippy::cognitive_complexity,
    reason = "x86-64 control-flow analysis mirrors the reference analyzer"
)]
fn forward_loop_exit(
    buf: &[u8],
    func: &FuncRange,
    p: usize,
    after_branch: usize,
    free_idx: usize,
    branch: &Branch,
) -> Option<usize> {
    if branch.patched || !is_check_free_tier(&func.name) {
        return None;
    }
    let fn_start = func.start;
    let fn_end = func.end.min(buf.len());
    let max_fwd_target = (p + 0x60).min(fn_end.saturating_sub(2));
    if branch.target <= after_branch || branch.target > max_fwd_target {
        return None;
    }
    let fwd_target = branch.target;
    let mut loop_back: Option<usize> = None;
    let mut loop_after: Option<usize> = None;
    let limit = fn_end.saturating_sub(6).min(fwd_target);
    let mut q = free_idx + 8;
    while q < limit {
        let next_q = if byte(buf, q) == Some(0x80)
            && byte(buf, q + 1).is_some_and(|v| (v & 0xf8) == 0x78)
            && byte(buf, q + 2) == Some(0x08)
            && byte(buf, q + 3) == Some(0x72)
        {
            Some(q + 4)
        } else if byte(buf, q) == Some(0x80)
            && byte(buf, q + 1) == Some(0x7c)
            && byte(buf, q + 3) == Some(0x08)
            && byte(buf, q + 4) == Some(0x72)
        {
            Some(q + 5)
        } else {
            None
        };
        let Some(next_q) = next_q else {
            q += 1;
            continue;
        };
        if next_q + 2 > fn_end {
            q += 1;
            continue;
        }
        let br_q = skip_nops(buf, next_q, fn_end.min(fwd_target));
        if br_q + 2 > fn_end {
            q += 1;
            continue;
        }
        let (je_target, jne_target) = match decode_tail_branch(buf, br_q, fn_end) {
            Some((target, _end, true)) => (Some(target), None),
            Some((target, _end, false)) => (None, Some(target)),
            None => (None, None),
        };
        let max_r = (fwd_target + 0x18).min(fn_end.saturating_sub(2));
        let mut r = fwd_target;
        while r <= max_r {
            let backward = if byte(buf, r) == Some(0xe9) && r + 5 <= fn_end {
                rel32(buf, r + 1)
                    .and_then(|delta| add_signed(r + 5, delta))
                    .map(|target| (target, r + 5))
            } else if byte(buf, r) == Some(0xeb) && r + 2 <= fn_end {
                byte(buf, r + 1)
                    .and_then(|value| add_signed(r + 2, isize::from(value as i8)))
                    .map(|target| (target, r + 2))
            } else {
                None
            };
            if let Some((target, end)) = backward {
                let closes_je = je_target.is_some_and(|t| t >= fn_start && t < p && target == t);
                let closes_jne = jne_target == Some(fwd_target) && target >= fn_start && target < p;
                if closes_je || closes_jne {
                    loop_back = Some(target);
                    loop_after = Some(end);
                    break;
                }
            }
            r += 1;
        }
        if loop_back.is_some() {
            break;
        }
        q += 1;
    }
    let loop_back = loop_back?;
    let loop_after = loop_after?;
    let scan_end = p.min(loop_back.saturating_add(0x48));
    let mut min_exit: Option<usize> = None;
    let mut r = loop_back;
    while r + 2 < scan_end {
        if let Some(dest) = branch_dest(buf, r, fn_end)
            && dest >= loop_after
            && dest < fn_end
            && min_exit.is_none_or(|min| dest < min)
        {
            min_exit = Some(dest);
        }
        r += 1;
    }
    min_exit
}

#[expect(
    clippy::cognitive_complexity,
    clippy::excessive_nesting,
    clippy::too_many_lines,
    reason = "x86-64 control-flow analysis mirrors the reference analyzer"
)]
pub(in crate::patch::freetier) fn analyze_free_tier(buf: &[u8], func: &FuncRange) -> Outcome {
    let fn_start = func.start;
    let fn_end = func.end.min(buf.len());
    if fn_start >= fn_end || fn_end.saturating_sub(fn_start) < 25 {
        return Outcome::Missing;
    }
    let mut candidates = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    let mut forward_exits: Vec<usize> = Vec::new();
    let mut p = fn_start;
    while p.saturating_add(24) < fn_end {
        let cmp_len = if matches!(byte(buf, p), Some(0x48) | Some(0x49))
            && byte(buf, p + 1) == Some(0x83)
            && byte(buf, p + 2).is_some_and(|v| (v & 0xf8) == 0xf8)
            && byte(buf, p + 3) == Some(0x09)
        {
            4
        } else if byte(buf, p) == Some(0x83)
            && byte(buf, p + 1).is_some_and(|v| (v & 0xf8) == 0xf8)
            && byte(buf, p + 2) == Some(0x09)
            && !(p > fn_start && matches!(byte(buf, p - 1), Some(0x48) | Some(0x49)))
        {
            3
        } else {
            p += 1;
            continue;
        };
        let j_off = p + cmp_len;
        if seen.contains(&j_off) {
            p += 1;
            continue;
        }
        let Some(branch) = decode_jne_or_jmp(buf, j_off, fn_end) else {
            p += 1;
            continue;
        };
        let after_branch = j_off + branch.length;
        let search_end = after_branch.saturating_add(24).min(fn_end);
        let Some(rel_free) = find_subslice(
            buf.get(after_branch..search_end).unwrap_or_default(),
            FREE_TIE,
        ) else {
            p += 1;
            continue;
        };
        if rel_free > 16 {
            p += 1;
            continue;
        }
        let free_idx = after_branch + rel_free;
        let mut note_forward = || {
            if let Some(exit) = forward_loop_exit(buf, func, p, after_branch, free_idx, &branch) {
                seen.push(j_off);
                forward_exits.push(exit);
            }
        };
        let mut tail_end: Option<usize> = None;
        let mut loop_top: Option<usize> = None;
        let mut tail_is_je = false;
        let mut tail_cmp_pos: Option<usize> = None;
        let tail_scan_end = free_idx.saturating_add(0x30).min(fn_end.saturating_sub(6));
        let mut q = free_idx + 8;
        while q < tail_scan_end {
            let next_q = if byte(buf, q) == Some(0x80)
                && byte(buf, q + 1).is_some_and(|v| (v & 0xf8) == 0x78)
                && byte(buf, q + 2) == Some(0x08)
                && byte(buf, q + 3) == Some(0x72)
            {
                Some(q + 4)
            } else if byte(buf, q) == Some(0x80)
                && byte(buf, q + 1) == Some(0x7c)
                && byte(buf, q + 3) == Some(0x08)
                && byte(buf, q + 4) == Some(0x72)
            {
                Some(q + 5)
            } else {
                None
            };
            let Some(next_q) = next_q else {
                q += 1;
                continue;
            };
            if next_q + 2 > fn_end {
                q += 1;
                continue;
            }
            let limit = next_q.saturating_add(16).min(fn_end);
            let br_q = skip_nops(buf, next_q, limit);
            if br_q + 2 > fn_end {
                q += 1;
                continue;
            }
            if let Some((target, end, is_je)) = decode_tail_branch(buf, br_q, fn_end)
                && target >= fn_start
                && target < p
            {
                loop_top = Some(target);
                tail_end = Some(end);
                tail_is_je = is_je;
                tail_cmp_pos = Some(q);
                break;
            }
            q += 1;
        }
        let (Some(tail_end), Some(loop_top)) = (tail_end, loop_top) else {
            note_forward();
            p += 1;
            continue;
        };
        let mut is_allowed_exit = false;
        let mut has_match_body = false;
        if tail_is_je {
            let tramp_lim = tail_end.saturating_add(0x20).min(fn_end);
            if branch.target < tail_end || branch.target >= tramp_lim {
                note_forward();
                p += 1;
                continue;
            }
            let cmp_pos = tail_cmp_pos.unwrap_or(free_idx);
            let mut has_inter_jne = false;
            for m in free_idx + 8..cmp_pos {
                if byte(buf, m) == Some(0x75)
                    && m + 2 <= cmp_pos
                    && byte(buf, m + 1).and_then(|v| add_signed(m + 2, isize::from(v as i8)))
                        == Some(branch.target)
                {
                    has_inter_jne = true;
                    break;
                }
                if byte(buf, m) == Some(0x0f)
                    && byte(buf, m + 1) == Some(0x85)
                    && m + 6 <= cmp_pos
                    && rel32(buf, m + 2).and_then(|delta| add_signed(m + 6, delta))
                        == Some(branch.target)
                {
                    has_inter_jne = true;
                    break;
                }
            }
            if !has_inter_jne {
                note_forward();
                p += 1;
                continue;
            }
            let Some(trampoline_end) =
                mismatch_trampoline_end(buf, branch.target, loop_top, fn_end)
            else {
                note_forward();
                p += 1;
                continue;
            };
            let loop_scan_end = loop_top.saturating_add(0x48).min(p);
            let mut has_exit = false;
            let mut r = loop_top;
            while r + 2 < loop_scan_end {
                if let Some(dest) = branch_dest(buf, r, fn_end)
                    && dest >= trampoline_end
                    && dest < fn_end
                {
                    has_exit = true;
                    break;
                }
                r += 1;
            }
            if !has_exit || is_early_return_nil(buf, branch.target, fn_end) {
                note_forward();
                p += 1;
                continue;
            }
            has_match_body = true;
        } else {
            let loop_scan_end = loop_top.saturating_add(0x48).min(p);
            let mut exit_dests = Vec::new();
            let mut r = loop_top;
            while r + 2 < loop_scan_end {
                if let Some(dest) = branch_dest(buf, r, fn_end)
                    && dest >= tail_end
                    && dest < fn_end
                {
                    exit_dests.push(dest);
                }
                r += 1;
            }
            if exit_dests.is_empty() {
                p += 1;
                continue;
            }
            let imm_break = if tail_end + 2 <= fn_end && byte(buf, tail_end) == Some(0xeb) {
                byte(buf, tail_end + 1).and_then(|v| add_signed(tail_end + 2, isize::from(v as i8)))
            } else if tail_end + 5 <= fn_end && byte(buf, tail_end) == Some(0xe9) {
                rel32(buf, tail_end + 1).and_then(|delta| add_signed(tail_end + 5, delta))
            } else {
                None
            };
            let is_break_only = imm_break.is_some_and(|target| exit_dests.contains(&target));
            let check_pos = imm_break.unwrap_or(tail_end);
            let is_early_ret = !is_break_only && is_early_return_nil(buf, check_pos, fn_end);
            is_allowed_exit = is_break_only || is_early_ret;
            if !is_allowed_exit && branch.target == loop_top {
                for dest in exit_dests {
                    if dest > tail_end + 0x10 {
                        has_match_body = true;
                        break;
                    }
                }
            }
        }
        seen.push(j_off);
        candidates.push(Candidate {
            j_off,
            patched: branch.patched,
            bytes: branch.bytes,
            has_match_body,
            is_allowed_exit,
        });
        p += 1;
    }
    let result = finalize(candidates, LABEL_FREE);
    if matches!(result, Outcome::Missing)
        && !forward_exits.is_empty()
        && is_check_free_tier(&func.name)
    {
        if forward_exits.len() > 1 {
            return Outcome::Ambiguous;
        }
        let Some(&loop_end) = forward_exits.first() else {
            return result;
        };
        let scoped_end = fn_end.min(loop_end.saturating_add(0x120));
        let scoped = FuncRange {
            name: func.name.clone(),
            start: loop_end,
            end: scoped_end,
            arch: func.arch,
            slice: func.slice,
        };
        return analyze_selected_tier(buf, &scoped);
    }
    result
}

struct SelectedHit {
    offset: usize,
    patched: bool,
    bytes: Vec<u8>,
}

pub(in crate::patch::freetier) fn analyze_selected_tier(buf: &[u8], func: &FuncRange) -> Outcome {
    let fn_start = func.start;
    let fn_end = func.end.min(buf.len());
    if fn_start >= fn_end || fn_end.saturating_sub(fn_start) < 6 {
        return Outcome::Missing;
    }
    let mut hits: Vec<SelectedHit> = Vec::new();
    let mut p = fn_start;
    while p + 6 <= fn_end {
        let Some(bytes) = buf.get(p..p + 6) else {
            break;
        };
        let (target, patched, patch) = if bytes[0] == 0x0f && bytes[1] == 0x84 {
            let delta = rel32(buf, p + 2).unwrap_or(0);
            let patch = vec![0x90, 0xe9, bytes[2], bytes[3], bytes[4], bytes[5]];
            (add_signed(p + 6, delta), false, patch)
        } else if bytes[0] == 0x90 && bytes[1] == 0xe9 {
            let delta = rel32(buf, p + 2).unwrap_or(0);
            (add_signed(p + 6, delta), true, bytes.to_vec())
        } else if bytes[0] == 0xe9 && bytes[5] == 0x90 {
            let delta = rel32(buf, p + 1).unwrap_or(0);
            (add_signed(p + 5, delta), true, bytes.to_vec())
        } else {
            p += 1;
            continue;
        };
        let Some(target) = target else {
            p += 1;
            continue;
        };
        if target > p + 6 && target < fn_end && is_early_return_nil(buf, target, fn_end) {
            hits.push(SelectedHit {
                offset: p,
                patched,
                bytes: patch,
            });
            p += 6;
            continue;
        }
        p += 1;
    }
    if hits.is_empty() {
        return Outcome::Missing;
    }
    if hits.len() > 1 {
        return Outcome::Ambiguous;
    }
    let Some(hit) = hits.pop() else {
        return Outcome::Missing;
    };
    if hit.patched {
        Outcome::Patched { offset: hit.offset }
    } else {
        Outcome::Stock {
            offset: hit.offset,
            patch: hit.bytes,
            label: LABEL_SELECTED,
        }
    }
}
