//! The IDE main-process tier gate in JavaScript and `app.asar`.
//!
//! The IDE's electron-main script checks
//! `resetIsTierGCPTos() , this.isGoogleInternal`. Replacing the expression
//! after the call with `true` and trailing spaces keeps the file and archive
//! length unchanged. The original is backed up first, and restore puts the
//! recorded stock bytes back.
//!
//! Windows and Linux installs live in a plain app folder. macOS keeps the
//! archive inside `Contents/Resources`, so every write re-signs the enclosing
//! `.app` bundle after the resource changes.

use std::path::{Path, PathBuf};

mod cache;
mod discover;
mod js;
mod store;

pub(crate) use discover::targets;
pub(crate) use store::{Backup, backup, backups, restore_plan};

/// One discovered IDE script or archive.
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

/// State of the known tier gate in one copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Stock,
    Partial,
    Patched,
    Unsupported,
}

/// A short label for a version: `v2.10.0`, or `ide` when unknown.
pub(crate) fn label(version: &str) -> String {
    if version.is_empty() || version == "unknown" {
        "ide".to_owned()
    } else {
        format!("v{version}")
    }
}

fn is_asar_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("asar"))
}

/// One scan over a script or over the IDE entries of an archive.
pub(crate) struct Scan {
    pub(crate) spans: Vec<std::ops::Range<usize>>,
    pub(crate) existing: usize,
}

/// Finds the stock gate spans in a plain script or its ASAR entry slices.
pub(crate) fn scan_bytes(path: &Path, data: &[u8]) -> Result<Scan, String> {
    if is_asar_path(path) {
        return scan_archive(data);
    }
    let found = js::scan(data);
    Ok(Scan {
        spans: found.spans,
        existing: found.existing,
    })
}

fn scan_archive(data: &[u8]) -> Result<Scan, String> {
    let scripts = crate::asar::ide_scripts(data)?;
    let mut spans = Vec::new();
    let mut existing = 0;
    for script in scripts {
        let Some(slice) = data.get(script.range.clone()) else {
            return Err("ASAR script range is outside the archive".to_owned());
        };
        let found = js::scan(slice);
        if !found.spans.is_empty() && script.integrity {
            return Err(format!(
                "{} carries integrity metadata; this archive is not patched and was left untouched",
                script.name
            ));
        }
        let base = script.range.start;
        spans.extend(
            found
                .spans
                .into_iter()
                .map(|range| base + range.start..base + range.end),
        );
        existing += found.existing;
    }
    Ok(Scan { spans, existing })
}

fn classify(scan: &Scan) -> State {
    match (!scan.spans.is_empty(), scan.existing > 0) {
        (true, true) => State::Partial,
        (true, false) => State::Stock,
        (false, true) => State::Patched,
        (false, false) => State::Unsupported,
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

/// Reads one copy and reports its gate state.
pub(crate) fn state(path: &Path) -> Result<State, String> {
    let cached = crate::inspect::cached("idepatch", path, || {
        let data = std::fs::read(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let scan = scan_bytes(path, &data)?;
        Ok(label_state(classify(&scan)).to_owned())
    })?;
    parse_state(&cached).ok_or_else(|| format!("unknown cached IDE gate state: {cached}"))
}

/// True when the copy already carries at least one patched expression.
pub(crate) fn has_patched(path: &Path) -> bool {
    matches!(state(path), Ok(State::Patched | State::Partial))
}

fn write_bytes(path: &Path, data: &[u8]) -> Result<(), String> {
    let temporary = crate::atomic::write_staged(path, "ide-gate", data)?;
    crate::atomic::install(&temporary, path)?;
    Ok(())
}

/// Writes the patched bytes and re-signs the enclosing bundle when there is one.
fn apply_spans(mut data: Vec<u8>, spans: &[std::ops::Range<usize>]) -> Result<Vec<u8>, String> {
    for span in spans {
        if data.get(span.clone()).is_none() {
            return Err("IDE gate span is outside the file".to_owned());
        }
    }
    js::apply(&mut data, spans);
    Ok(data)
}

/// True when the app owning `path` (an Antigravity install root) is running.
pub(crate) fn owner_running(path: &Path) -> bool {
    discover::install_root_of(path).is_some_and(|root| crate::process::running_under(&root))
}

/// Stops the app process that holds `path`, when it belongs to an app root.
fn stop_owner_of(path: &Path) {
    if let Some(root) = discover::install_root_of(path) {
        crate::process::stop_under(&root);
    }
}

/// Patches every stock IDE gate in one script or archive.
pub(crate) fn apply(target: &Target) -> Result<Applied, String> {
    apply_with(target, false)
}

/// Patches like `apply`, first closing the Antigravity app that holds the file.
pub(crate) fn apply_stopping(target: &Target) -> Result<Applied, String> {
    apply_with(target, true)
}

fn apply_with(target: &Target, close_owner: bool) -> Result<Applied, String> {
    crate::path_resolve::reject_readonly_snap(&target.path)?;
    let _lock = crate::atomic::Lock::acquire(&target.path)?;
    let data = std::fs::read(&target.path)
        .map_err(|error| format!("cannot read {}: {error}", target.path.display()))?;
    let scan = scan_bytes(&target.path, &data)?;
    if scan.spans.is_empty() {
        if scan.existing > 0 {
            return Err(format!("{} is already patched", target.path.display()));
        }
        return Err(format!(
            "{} has no verified IDE tier gate; this build was left untouched",
            target.path.display()
        ));
    }
    crate::lspatch::resign::preflight(&target.path)?;
    let backup = if scan.existing > 0 {
        store::stock_backup_for(&target.path)
            .ok_or_else(|| {
                format!(
                    "{} is partially patched but has no stock backup; update or reinstall the IDE",
                    target.path.display()
                )
            })?
            .path
    } else {
        store::remember(target, &data)?
    };
    let occurrences = scan.spans.len();
    let patched = apply_spans(data.clone(), &scan.spans)?;
    if close_owner {
        stop_owner_of(&target.path);
    }
    crate::atomic::verify_unchanged(&target.path, &data)?;
    write_bytes(&target.path, &patched)?;
    crate::lspatch::resign::after_patch(&target.path, &backup)?;
    let verified = matches!(state(&target.path), Ok(State::Patched));
    if !verified {
        let rolled_back = write_bytes(&target.path, &data).is_ok();
        if rolled_back {
            crate::lspatch::resign::after_resource_restore(&target.path);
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
    cache::clear();
    Ok(Applied {
        path: target.path.clone(),
        version: target.version.clone(),
        backup,
        occurrences,
    })
}

/// Puts a recorded stock script or archive back after checking its hash.
pub(crate) fn restore(backup: &Backup) -> Result<(), String> {
    if !backup.path.exists() {
        return Err(format!("backup missing: {}", backup.path.display()));
    }
    let actual = crate::sha256::file_hex(&backup.path)
        .map_err(|error| format!("cannot hash backup: {error}"))?;
    if actual != backup.hash {
        return Err(format!(
            "backup is corrupt: expected {}, got {actual}",
            backup.hash
        ));
    }
    let data = std::fs::read(&backup.path)
        .map_err(|error| format!("cannot read {}: {error}", backup.path.display()))?;
    let scan = scan_bytes(&backup.source, &data)?;
    if scan.spans.is_empty() || scan.existing > 0 {
        return Err(format!(
            "backup {} is not a stock original: it does not contain an unpatched IDE gate",
            backup.path.display()
        ));
    }
    let _lock = crate::atomic::Lock::acquire(&backup.source)?;
    stop_owner_of(&backup.source);
    write_bytes(&backup.source, &data)?;
    crate::lspatch::resign::after_resource_restore(&backup.source);
    let restored = std::fs::read(&backup.source)
        .ok()
        .and_then(|bytes| scan_bytes(&backup.source, &bytes).ok())
        .is_some_and(|scan| scan.existing == 0 && !scan.spans.is_empty());
    if !restored {
        return Err(format!(
            "restored-still-patched: {} still carries a patched IDE gate",
            backup.source.display()
        ));
    }
    cache::clear();
    Ok(())
}

#[cfg(test)]
#[path = "idepatch_tests.rs"]
mod tests;
