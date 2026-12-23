//! The inlined CLI unified sign-in checks in Antigravity CLI 1.6+.
//!
//! Besides `authclient.unifiedLoginEnabled`, the CLI asks
//! `cli/env/env.IsOnOrDefault("AGY_UNIFIED_LOGIN", true)` at each call site.
//! Forcing only the helper function to return false leaves those inlined sites
//! active. This analyzer finds every call that passes the 17-byte literal to
//! `env.IsOnOrDefault` and flips its default to false in place. Registers and
//! stack offsets are free to change; an unrecognized or mixed shape is refused
//! instead of guessed.

use crate::gopclntab::{Arch, FuncRange};

mod arm64;

#[cfg(test)]
#[path = "unified_cli_tests.rs"]
mod tests;

const ENV_SYMBOL: &str = "env.IsOnOrDefault";
const UNIFIED_SYMBOL: &str = "authclient.unifiedLoginEnabled";
const ENV_LITERAL: &[u8] = b"AGY_UNIFIED_LOGIN";

const X64_NEEDLE: [u8; 5] = [0xBB, 17, 0, 0, 0];
const X64_PATCH: [u8; 5] = [0xB9, 0, 0, 0, 0];

/// One stock site the caller can flip in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Site {
    pub(crate) offset: usize,
    pub(crate) bytes: Vec<u8>,
    pub(crate) label: &'static str,
}

/// Everything the analyzer learned about one binary.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Analysis {
    pub(crate) stock: Vec<Site>,
    pub(crate) patched: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Stock,
    Patched,
}

struct Match {
    state: State,
    offset: usize,
    bytes: Vec<u8>,
    label: &'static str,
}

/// Analyzes every executable slice that carries the inlined CLI unified gate.
pub(crate) fn analyze(data: &[u8]) -> Result<Analysis, String> {
    let funcs = crate::gopclntab::find_functions(data, &[ENV_SYMBOL, UNIFIED_SYMBOL]);
    let env: Vec<&FuncRange> = funcs
        .iter()
        .filter(|func| name_matches(&func.name, ENV_SYMBOL))
        .collect();
    if env.is_empty() {
        return Ok(Analysis::default());
    }
    if env.len() > 1 {
        return Err("env.IsOnOrDefault is not unique in the Go symbol table".to_owned());
    }
    let env = env[0];
    let unified_bounds = funcs
        .iter()
        .find(|func| {
            func.slice == env.slice
                && func.arch == env.arch
                && name_matches(&func.name, UNIFIED_SYMBOL)
        })
        .map(|func| (func.start, func.end));
    let literal_vas = literal_vas(data, ENV_LITERAL);
    if literal_vas.is_empty() {
        return Ok(Analysis::default());
    }
    let matches = match env.arch {
        Arch::X64 => analyze_x64(data, env, &literal_vas, unified_bounds)?,
        Arch::Arm64 => arm64::analyze(data, env, &literal_vas, unified_bounds)?,
        Arch::Unknown => {
            return Err("env.IsOnOrDefault has an unknown architecture".to_owned());
        }
    };
    finalize(matches)
}

fn name_matches(name: &str, symbol: &str) -> bool {
    name == symbol
        || name
            .strip_suffix(symbol)
            .is_some_and(|prefix| prefix.ends_with('/'))
}

fn literal_vas(data: &[u8], literal: &[u8]) -> Vec<u64> {
    let mut found = Vec::new();
    let mut pos = 0usize;
    while let Some(relative) = data[pos..]
        .windows(literal.len())
        .position(|window| window == literal)
    {
        let absolute = pos + relative;
        if let Some(va) = crate::gopclntab::offset_to_va(data, absolute)
            && !found.contains(&va)
        {
            found.push(va);
        }
        pos = absolute + 1;
    }
    found
}

fn inside(bounds: Option<(usize, usize)>, offset: usize) -> bool {
    bounds.is_some_and(|(start, end)| offset >= start && offset < end)
}

fn finalize(matches: Vec<Match>) -> Result<Analysis, String> {
    if matches.is_empty() {
        return Ok(Analysis::default());
    }
    let first = matches[0].state;
    if matches.iter().any(|entry| entry.state != first) {
        return Err("mixed patched and unpatched CLI AGY_UNIFIED_LOGIN sites".to_owned());
    }
    match first {
        State::Stock => Ok(Analysis {
            stock: matches
                .into_iter()
                .map(|entry| Site {
                    offset: entry.offset,
                    bytes: entry.bytes,
                    label: entry.label,
                })
                .collect(),
            patched: Vec::new(),
        }),
        State::Patched => Ok(Analysis {
            stock: Vec::new(),
            patched: matches.into_iter().map(|entry| entry.offset).collect(),
        }),
    }
}

fn analyze_x64(
    data: &[u8],
    env: &FuncRange,
    literal_vas: &[u64],
    unified_bounds: Option<(usize, usize)>,
) -> Result<Vec<Match>, String> {
    let mut matches = Vec::new();
    for (start, end) in crate::gopclntab::executable_ranges(data) {
        let mut pos = start;
        while let Some(relative) = data[pos..end]
            .windows(X64_NEEDLE.len())
            .position(|window| window == X64_NEEDLE)
        {
            let idx = pos + relative;
            pos = idx + 1;
            if idx < start + 7 || data.get(idx - 7..idx - 4) != Some(&[0x48, 0x8D, 0x05]) {
                continue;
            }
            let p0 = idx - 7;
            if inside(unified_bounds, p0) {
                continue;
            }
            let Some(va) = crate::gopclntab::offset_to_va(data, p0) else {
                continue;
            };
            let disp = i32::from_le_bytes([data[p0 + 3], data[p0 + 4], data[p0 + 5], data[p0 + 6]]);
            let target = va.wrapping_add(7).wrapping_add(i64::from(disp) as u64);
            if !literal_vas.contains(&target) {
                continue;
            }
            let snippet = p0 + 12;
            let end = end.min(data.len()).min(snippet.saturating_add(48));
            let Some(snip) = data.get(snippet..end) else {
                continue;
            };
            if let Some(matched) = x64_site(snip, snippet, env.start) {
                matches.push(matched);
                continue;
            }
            if calls_target(snip, snippet, env.start) {
                return Err("CLI unified-login x64 defaultVal encoding mismatch".to_owned());
            }
        }
    }
    Ok(matches)
}

fn x64_site(snip: &[u8], offset: usize, env: usize) -> Option<Match> {
    if snip.len() < 10 || snip[0] != 0xB9 || snip[1] > 1 || snip[2..5] != [0, 0, 0] {
        return None;
    }
    let call = skip_x64_nops(snip, 5);
    if snip.get(call) != Some(&0xE8) || call + 5 > snip.len() {
        return None;
    }
    let disp = i32::from_le_bytes([
        snip[call + 1],
        snip[call + 2],
        snip[call + 3],
        snip[call + 4],
    ]);
    let target = offset.checked_add(call + 5)?;
    let target = target.checked_add_signed(isize::try_from(disp).ok()?)?;
    if target != env {
        return None;
    }
    Some(Match {
        state: if snip[1] == 1 {
            State::Stock
        } else {
            State::Patched
        },
        offset,
        bytes: X64_PATCH.to_vec(),
        label: "x86_64-cli-unified-env",
    })
}

fn calls_target(snip: &[u8], offset: usize, env: usize) -> bool {
    snip.windows(5).enumerate().any(|(index, window)| {
        if window[0] != 0xE8 {
            return false;
        }
        let disp = i32::from_le_bytes([window[1], window[2], window[3], window[4]]);
        offset
            .checked_add(index + 5)
            .and_then(|target| target.checked_add_signed(isize::try_from(disp).ok()?))
            == Some(env)
    })
}

fn skip_x64_nops(data: &[u8], mut pos: usize) -> usize {
    loop {
        if data.get(pos) == Some(&0x90) {
            pos += 1;
        } else if data.get(pos..pos + 2) == Some(&[0x66, 0x90]) {
            pos += 2;
        } else if data.get(pos) == Some(&0x0F) && data.get(pos + 1) == Some(&0x1F) {
            let Some(&modrm) = data.get(pos + 2) else {
                break;
            };
            let mut length = 3;
            let mode = modrm >> 6;
            if mode != 3 && (modrm & 7) == 4 {
                length += 1;
            }
            length += match mode {
                1 => 1,
                2 => 4,
                _ => 0,
            };
            pos += length;
        } else {
            break;
        }
    }
    pos
}
