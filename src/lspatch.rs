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

mod discover;
mod meta;
pub(crate) mod resign;
mod store;
pub(crate) use discover::{local_targets, targets, wsl_targets};
pub(crate) use store::{backup, backups, restore, restore_in_place, restore_plan};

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

/// State of the known literal in one copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Stock,
    /// Some literals are renamed and at least one stock literal remains.
    Partial,
    Patched,
    /// Neither the literal nor its replacement: a build this version does not
    /// recognise. It is left alone and reported instead of touched.
    Unsupported,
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

fn label_state(state: State) -> &'static str {
    match state {
        State::Stock => "stock",
        State::Partial => "partial",
        State::Patched => "patched",
        State::Unsupported => "unsupported",
    }
}

fn parse_state(label: &str) -> Option<State> {
    match label {
        "stock" => Some(State::Stock),
        "partial" => Some(State::Partial),
        "patched" => Some(State::Patched),
        "unsupported" => Some(State::Unsupported),
        _ => None,
    }
}

/// Counts every literal, streaming so a 220 MB copy does not need 220 MB of
/// memory just to be classified.
pub(crate) fn state(path: &Path) -> Result<State, String> {
    let cached = crate::inspect::cached("lspatch", path, || {
        let (stock, patched) = counts(path)?;
        let state = if stock > 0 || patched == 0 {
            classify(stock, patched)
        } else {
            match unified_finding(path) {
                Ok(finding) if finding.state == crate::unified::State::Stock => State::Partial,
                Ok(_) | Err(_) => State::Patched,
            }
        };
        Ok(label_state(state).to_owned())
    })?;
    parse_state(&cached).ok_or_else(|| format!("unknown cached language server state: {cached}"))
}

/// Runs the unified sign-in gate detector on one copy.
fn unified_finding(path: &Path) -> Result<crate::unified::Finding, String> {
    let data =
        std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    crate::unified::detect(&data)
}

/// True when the literals are renamed and the unified gate is absent or patched.
fn verify_patched(path: &Path) -> bool {
    if !counts(path).is_ok_and(|(stock, patched)| stock == 0 && patched > 0) {
        return false;
    }
    match unified_finding(path) {
        Ok(finding) => matches!(
            finding.state,
            crate::unified::State::Absent | crate::unified::State::Patched
        ),
        Err(_) => false,
    }
}

fn classify(stock: usize, patched: usize) -> State {
    match (stock > 0, patched > 0) {
        (true, true) => State::Partial,
        (true, false) => State::Stock,
        (false, true) => State::Patched,
        (false, false) => State::Unsupported,
    }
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

/// Renames every occurrence, keeps a verified backup and writes atomically.
pub(crate) fn apply(target: &Target) -> Result<Applied, String> {
    crate::path_resolve::reject_readonly_snap(&target.path)?;
    let _lock = crate::atomic::Lock::acquire(&target.path)?;
    let data = std::fs::read(&target.path)
        .map_err(|error| format!("cannot read {}: {error}", target.path.display()))?;
    let occurrences: usize = PAIRS.iter().map(|pair| count_in(&data, pair.from)).sum();
    let already: usize = PAIRS.iter().map(|pair| count_in(&data, pair.to)).sum();
    let unified = crate::unified::detect(&data).map_err(|error| {
        format!(
            "{}: unrecognized unified sign-in gate: {error}; left untouched",
            target.path.display()
        )
    })?;
    let unified_stock = unified.state == crate::unified::State::Stock;
    if occurrences == 0 && already > 0 && !unified_stock {
        return Err(format!("{} is already patched", target.path.display()));
    }
    if occurrences == 0 && already == 0 {
        return Err(format!(
            "{} has no verified gate literal: this build is not \
             recognised and was left untouched",
            target.path.display()
        ));
    }
    if already == 0 {
        crate::vendor::verify(&target.path, &data)?;
    }
    resign::preflight(&target.path)?;
    // A running copy holds the file on Windows and would keep the old bytes in
    // memory everywhere. Stop it; the app starts a new one from the patched file.
    stop_holders(&target.path);
    crate::atomic::verify_unchanged(&target.path, &data)?;
    let backup = store::remember(target, &data)?;
    let mut replaced = if occurrences > 0 {
        replace_all(&data)
    } else {
        data.clone()
    };
    let mut patched_unified = false;
    if unified_stock {
        let bytes = crate::unified::patch_bytes(unified.arch).ok_or_else(|| {
            format!(
                "{}: unified sign-in gate has an unknown architecture",
                target.path.display()
            )
        })?;
        let Some(slot) = unified
            .offset
            .checked_add(bytes.len())
            .and_then(|end| replaced.get_mut(unified.offset..end))
        else {
            return Err(format!(
                "{}: unified sign-in gate is outside the binary",
                target.path.display()
            ));
        };
        slot.copy_from_slice(bytes);
        patched_unified = true;
    }
    if occurrences > 0 || patched_unified {
        crate::pe::fixup_if_pe(&mut replaced);
    }
    write_signed(&target.path, "ide", &replaced)?;
    resign::after_patch(&target.path, &backup)?;
    let verified = verify_patched(&target.path);
    if !verified {
        let rolled_back = write_signed(&target.path, "ide-rollback", &data).is_ok();
        if rolled_back {
            resign::after_restore(&target.path);
        }
        return Err(format!(
            "verify-failed: {} did not read back as patched{}",
            target.path.display(),
            if rolled_back {
                "; the original was restored"
            } else {
                "; rollback failed, restore from the backup"
            }
        ));
    }
    Ok(Applied {
        path: target.path.clone(),
        version: target.version.clone(),
        backup,
        occurrences: occurrences + usize::from(patched_unified),
    })
}

/// Writes `data` to `path` atomically, re-signing the staged copy first.
fn write_signed(path: &Path, tag: &str, data: &[u8]) -> Result<(), String> {
    let temporary = crate::atomic::write_staged(path, tag, data)?;
    if let Err(error) = resign::sign_staged(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    install_staged(&temporary, path)
}

/// Renames the staged file into place and restores WSL execute permissions.
fn install_staged(temporary: &Path, target: &Path) -> Result<(), String> {
    crate::atomic::install(temporary, target)?;
    make_executable(target);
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
        let pattern = crate::process::match_pattern(Path::new(&inside));
        let _ = crate::provider::system_command("wsl.exe")
            .args(["-d", &distro, "-u", "root", "pkill", "-f", &pattern])
            .output();
        return;
    }
    crate::process::stop_path(path);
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
#[path = "lspatch_tests.rs"]
mod tests;
