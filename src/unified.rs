//! The unified sign-in gate in Antigravity 2.40+ and CLI 1.6+.
//!
//! The newer client asks the server for a plan right after OAuth and refuses
//! an account before the classic validator runs. `authclient.unifiedLoginEnabled`
//! decides whether that flow is used: it reads `AGY_UNIFIED_LOGIN` through
//! `os.Getenv`, `strings.TrimSpace` and `strings.ToLower`. Forcing the entry to
//! return false routes the built-in sign-in back to the classic path that the
//! other gates already handle.
//!
//! The function is located through the Go symbol table and validated by its
//! entry prologue, stack-check branch, call chain and environment literal. A
//! build without the symbol is an older client and is not an error; a symbol
//! with an unexpected shape is refused instead of patched by guesswork.

use crate::gopclntab::{Arch, FuncRange};

/// The function that decides whether the unified sign-in flow is used.
const SYMBOL: &str = "authclient.unifiedLoginEnabled";
const GETENV: &str = "os.Getenv";
const TRIM: &str = "strings.TrimSpace";
const LOWER: &str = "strings.ToLower";
const ENV_LITERAL: &[u8] = b"AGY_UNIFIED_LOGIN";

/// x64 stock prologue: `cmp rsp, [r14+0x10]`.
const X64_STOCK: [u8; 4] = [0x49, 0x3b, 0x66, 0x10];
/// x64 patch: `xor eax, eax; ret; nop`.
const X64_PATCH: [u8; 4] = [0x31, 0xc0, 0xc3, 0x90];
/// arm64 stock prologue: `ldr x16, [x28, #16]; cmp sp, x16`.
const ARM64_STOCK: [u8; 8] = [0x90, 0x0b, 0x40, 0xf9, 0xff, 0x63, 0x30, 0xeb];
/// arm64 patch: `mov w0, #0; ret`.
const ARM64_PATCH: [u8; 8] = [0x00, 0x00, 0x80, 0x52, 0xc0, 0x03, 0x5f, 0xd6];

/// What the binary carries for the unified sign-in gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    /// The build predates the unified sign-in gate.
    Absent,
    /// The gate is stock.
    Stock,
    /// The entry already returns false.
    Patched,
}

/// The located gate and its current state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) state: State,
    pub(crate) offset: usize,
    pub(crate) arch: Arch,
}

/// The bytes that force `unifiedLoginEnabled` to return false.
pub(crate) fn patch_bytes(arch: Arch) -> Option<&'static [u8]> {
    match arch {
        Arch::X64 => Some(&X64_PATCH),
        Arch::Arm64 => Some(&ARM64_PATCH),
        Arch::Unknown => None,
    }
}

/// The original entry bytes, for restoring a copy without a backup.
pub(crate) fn stock_bytes(arch: Arch) -> Option<&'static [u8]> {
    match arch {
        Arch::X64 => Some(&X64_STOCK),
        Arch::Arm64 => Some(&ARM64_STOCK),
        Arch::Unknown => None,
    }
}

/// Locates and classifies the unified sign-in gate in one binary.
///
/// Returns `Ok(Finding { state: State::Absent, .. })` when the symbol is not
/// present. An error means the symbol exists but the function does not match
/// the known shape; the caller must leave the binary untouched.
pub(crate) fn detect(data: &[u8]) -> Result<Finding, String> {
    let funcs = crate::gopclntab::find_functions(data, &[SYMBOL, GETENV, TRIM, LOWER]);
    let targets: Vec<&FuncRange> = funcs
        .iter()
        .filter(|func| name_matches(&func.name, SYMBOL))
        .collect();
    if targets.is_empty() {
        return Ok(Finding {
            state: State::Absent,
            offset: 0,
            arch: Arch::Unknown,
        });
    }
    if targets.len() > 1 {
        return Err(
            "authclient.unifiedLoginEnabled is not unique in the Go symbol table".to_owned(),
        );
    }
    let target = targets[0];
    let helper = |name: &str| -> Result<&FuncRange, String> {
        let found: Vec<&FuncRange> = funcs
            .iter()
            .filter(|func| {
                func.slice == target.slice
                    && func.arch == target.arch
                    && name_matches(&func.name, name)
            })
            .collect();
        if found.len() == 1 {
            Ok(found[0])
        } else {
            Err(format!(
                "authclient.unifiedLoginEnabled helper {name} was not found uniquely"
            ))
        }
    };
    let getenv = helper(GETENV)?;
    let trim = helper(TRIM)?;
    let lower = helper(LOWER)?;
    let code = data
        .get(target.start..target.end)
        .ok_or_else(|| "authclient.unifiedLoginEnabled is outside the binary".to_owned())?;
    let (stock, patch) = match target.arch {
        Arch::X64 => (&X64_STOCK[..], &X64_PATCH[..]),
        Arch::Arm64 => (&ARM64_STOCK[..], &ARM64_PATCH[..]),
        Arch::Unknown => {
            return Err("authclient.unifiedLoginEnabled has an unknown architecture".to_owned());
        }
    };
    if code.len() < if target.arch == Arch::X64 { 24 } else { 32 } {
        return Err("authclient.unifiedLoginEnabled function is too small".to_owned());
    }
    let state = if code.starts_with(patch) {
        State::Patched
    } else if code.starts_with(stock) {
        State::Stock
    } else {
        return Err("authclient.unifiedLoginEnabled entry prologue does not match".to_owned());
    };
    let body = match target.arch {
        Arch::X64 => x64_stack_check(code)?,
        Arch::Arm64 => arm64_stack_check(code)?,
        Arch::Unknown => {
            return Err("authclient.unifiedLoginEnabled has an unknown architecture".to_owned());
        }
    };
    let calls = match target.arch {
        Arch::X64 => x64_call_chain(code, body, target, getenv, trim, lower)?,
        Arch::Arm64 => arm64_call_chain(code, body, target, getenv, trim, lower)?,
        Arch::Unknown => {
            return Err("authclient.unifiedLoginEnabled has an unknown architecture".to_owned());
        }
    };
    if !has_env_literal(data, target, code, calls) {
        return Err("authclient.unifiedLoginEnabled does not load AGY_UNIFIED_LOGIN".to_owned());
    }
    Ok(Finding {
        state,
        offset: target.start,
        arch: target.arch,
    })
}

fn name_matches(name: &str, symbol: &str) -> bool {
    name == symbol
        || name
            .strip_suffix(symbol)
            .is_some_and(|prefix| prefix.ends_with('/'))
}

/// Reads the x64 stack-check branch at offset 4 and returns the body start.
///
/// The branch jumps forward to the morestack slow path at the end of the
/// function, so the body begins right after the branch, not at its target.
fn x64_stack_check(code: &[u8]) -> Result<usize, String> {
    let opcode = *code
        .get(4)
        .ok_or_else(|| "unifiedLoginEnabled x64 stack check is missing".to_owned())?;
    let (length, target) = if opcode == 0x76 {
        let relative =
            i64::from(*code.get(5).ok_or_else(|| {
                "unifiedLoginEnabled x64 short stack check is truncated".to_owned()
            })? as i8);
        (2i64, 6 + relative)
    } else if opcode == 0x0f && code.get(5) == Some(&0x86) {
        let bytes: [u8; 4] = code
            .get(6..10)
            .ok_or_else(|| "unifiedLoginEnabled x64 stack check is truncated".to_owned())?
            .try_into()
            .map_err(|_| "unifiedLoginEnabled x64 stack check is truncated".to_owned())?;
        (6i64, 10 + i64::from(i32::from_le_bytes(bytes)))
    } else {
        return Err("unifiedLoginEnabled x64 stack-check branch does not match".to_owned());
    };
    let target = usize::try_from(target)
        .map_err(|_| "unifiedLoginEnabled x64 stack-check target is out of range".to_owned())?;
    if target <= 4 + usize::try_from(length).unwrap_or(0) || target >= code.len() {
        return Err("unifiedLoginEnabled x64 stack-check target is out of range".to_owned());
    }
    usize::try_from(4 + length)
        .map_err(|_| "unifiedLoginEnabled x64 stack check is out of range".to_owned())
}

/// Reads the arm64 `b.ls morestack` at offset 8 and returns the body start.
///
/// The branch jumps forward to the morestack slow path, so the body begins at
/// the next instruction.
fn arm64_stack_check(code: &[u8]) -> Result<usize, String> {
    let bytes: [u8; 4] = code
        .get(8..12)
        .ok_or_else(|| "unifiedLoginEnabled arm64 stack check is missing".to_owned())?
        .try_into()
        .map_err(|_| "unifiedLoginEnabled arm64 stack check is missing".to_owned())?;
    let instruction = u32::from_le_bytes(bytes);
    if (instruction & 0xFF00_001F) != 0x5400_0009 {
        return Err("unifiedLoginEnabled arm64 stack-check branch does not match".to_owned());
    }
    let relative = sign_extend(u64::from((instruction >> 5) & 0x7FFFF), 19) * 4;
    let target = 8 + relative;
    let target = usize::try_from(target)
        .map_err(|_| "unifiedLoginEnabled arm64 stack-check target is out of range".to_owned())?;
    if target < 12 || target >= code.len() {
        return Err("unifiedLoginEnabled arm64 stack-check target is out of range".to_owned());
    }
    Ok(12)
}

/// Scans x64 calls after the stack check for `Getenv`, `TrimSpace` and `ToLower`.
fn x64_call_chain(
    code: &[u8],
    body: usize,
    target: &FuncRange,
    getenv: &FuncRange,
    trim: &FuncRange,
    lower: &FuncRange,
) -> Result<usize, String> {
    let mut getenv_pos = None;
    let mut trim_pos = None;
    let mut lower_pos = None;
    for pos in body..code.len().saturating_sub(4) {
        if code[pos] != 0xE8 {
            continue;
        }
        let bytes: [u8; 4] = match code
            .get(pos + 1..pos + 5)
            .and_then(|slice| slice.try_into().ok())
        {
            Some(bytes) => bytes,
            None => continue,
        };
        let destination = i64::try_from(target.start).unwrap_or(0)
            + i64::try_from(pos).unwrap_or(0)
            + 5
            + i64::from(i32::from_le_bytes(bytes));
        if destination == i64::try_from(getenv.start).unwrap_or(-1) && getenv_pos.is_none() {
            getenv_pos = Some(pos);
        } else if destination == i64::try_from(trim.start).unwrap_or(-1)
            && getenv_pos.is_some()
            && trim_pos.is_none()
        {
            trim_pos = Some(pos);
        } else if destination == i64::try_from(lower.start).unwrap_or(-1)
            && trim_pos.is_some()
            && lower_pos.is_none()
        {
            lower_pos = Some(pos);
        }
    }
    match (getenv_pos, trim_pos, lower_pos) {
        (Some(getenv_pos), Some(_), Some(_)) => Ok(getenv_pos),
        _ => Err("unifiedLoginEnabled x64 call chain does not match".to_owned()),
    }
}

/// Scans arm64 `bl` instructions for `Getenv`, `TrimSpace` and `ToLower`.
fn arm64_call_chain(
    code: &[u8],
    body: usize,
    target: &FuncRange,
    getenv: &FuncRange,
    trim: &FuncRange,
    lower: &FuncRange,
) -> Result<usize, String> {
    let mut getenv_pos = None;
    let mut trim_pos = None;
    let mut lower_pos = None;
    let mut pos = body;
    while pos + 4 <= code.len() {
        let bytes: [u8; 4] = match code
            .get(pos..pos + 4)
            .and_then(|slice| slice.try_into().ok())
        {
            Some(bytes) => bytes,
            None => break,
        };
        let instruction = u32::from_le_bytes(bytes);
        if (instruction & 0xFC00_0000) == 0x9400_0000 {
            let relative = sign_extend(u64::from(instruction & 0x03FF_FFFF), 26) * 4;
            let destination = i64::try_from(target.start).unwrap_or(0)
                + i64::try_from(pos).unwrap_or(0)
                + relative;
            if destination == i64::try_from(getenv.start).unwrap_or(-1) && getenv_pos.is_none() {
                getenv_pos = Some(pos);
            } else if destination == i64::try_from(trim.start).unwrap_or(-1)
                && getenv_pos.is_some()
                && trim_pos.is_none()
            {
                trim_pos = Some(pos);
            } else if destination == i64::try_from(lower.start).unwrap_or(-1)
                && trim_pos.is_some()
                && lower_pos.is_none()
            {
                lower_pos = Some(pos);
            }
        }
        pos += 4;
    }
    match (getenv_pos, trim_pos, lower_pos) {
        (Some(getenv_pos), Some(_), Some(_)) => Ok(getenv_pos),
        _ => Err("unifiedLoginEnabled arm64 call chain does not match".to_owned()),
    }
}

/// True when an instruction before the Getenv call references the env literal.
fn has_env_literal(data: &[u8], target: &FuncRange, code: &[u8], limit: usize) -> bool {
    let Some(func_va) = crate::gopclntab::offset_to_va(data, target.start) else {
        return false;
    };
    match target.arch {
        Arch::X64 => {
            for pos in 0..limit.min(code.len()).saturating_sub(6) {
                if !matches!(code[pos], 0x48 | 0x4C)
                    || code[pos + 1] != 0x8D
                    || (code[pos + 2] & 0xC7) != 0x05
                {
                    continue;
                }
                let disp = i32::from_le_bytes([
                    code[pos + 3],
                    code[pos + 4],
                    code[pos + 5],
                    code[pos + 6],
                ]);
                let next_va = func_va.wrapping_add(u64::try_from(pos + 7).unwrap_or(0));
                let destination = next_va.wrapping_add(i64::from(disp) as u64);
                if points_to_literal(data, destination) {
                    return true;
                }
            }
            false
        }
        Arch::Arm64 => {
            let mut pages = [0u64; 32];
            let mut known = [false; 32];
            let mut pos = 0usize;
            while pos + 4 <= limit.min(code.len()) {
                let Ok(bytes) = <[u8; 4]>::try_from(&code[pos..pos + 4]) else {
                    break;
                };
                let instruction = u32::from_le_bytes(bytes);
                let rd = (instruction & 0x1F) as usize;
                if (instruction & 0x9F00_0000) == 0x9000_0000 {
                    let imm = u64::from(
                        (((instruction >> 5) & 0x7FFFF) << 2) | ((instruction >> 29) & 0x3),
                    );
                    let page = ((func_va.wrapping_add(u64::try_from(pos).unwrap_or(0))) & !0xFFF)
                        .wrapping_add((sign_extend(imm, 21) as u64) << 12);
                    pages[rd] = page;
                    known[rd] = true;
                } else if (instruction & 0xFFC0_0000) == 0x9100_0000 {
                    let rn = ((instruction >> 5) & 0x1F) as usize;
                    let destination =
                        pages[rn].wrapping_add(u64::from((instruction >> 10) & 0xFFF));
                    if known[rn] && points_to_literal(data, destination) {
                        return true;
                    }
                }
                pos += 4;
            }
            false
        }
        Arch::Unknown => false,
    }
}

fn points_to_literal(data: &[u8], va: u64) -> bool {
    crate::gopclntab::va_to_offset(data, va)
        .is_some_and(|offset| data.get(offset..offset + ENV_LITERAL.len()) == Some(ENV_LITERAL))
}

fn sign_extend(value: u64, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((value << shift) as i64) >> shift
}

#[cfg(test)]
#[path = "unified_tests.rs"]
mod tests;
