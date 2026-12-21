//! Backups and restore for the patched language servers.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{PAIRS, Target, count_in, counts, resign, stop_holders, unified_finding, write_signed};
use crate::config;
use crate::sha256;

/// One remembered backup.
#[derive(Debug, Clone)]
pub(crate) struct Backup {
    pub(crate) path: PathBuf,
    pub(crate) source: PathBuf,
    pub(crate) version: String,
    pub(crate) hash: String,
}

fn backup_dir() -> PathBuf {
    config::data_dir().join("ide")
}

/// Every backup directory a restore can see, merging the service root for a
/// user command so a copy the running service patched stays restorable.
fn backup_dirs() -> Vec<PathBuf> {
    let current = backup_dir();
    let mut dirs = vec![current.clone()];
    if !config::system_mode() {
        let system = config::system_data_dir().join("ide");
        if system != current {
            dirs.push(system);
        }
    }
    dirs
}

fn renamed_count(data: &[u8]) -> usize {
    PAIRS.iter().map(|pair| count_in(data, pair.to)).sum()
}

/// Copies one copy next to the backups without changing it.
///
/// A copy that already carries a renamed literal is not a stock original: a
/// backup of it would put the patch back on restore, so it is refused.
pub(crate) fn backup(target: &Target) -> Result<PathBuf, String> {
    let data = std::fs::read(&target.path)
        .map_err(|error| format!("cannot read {}: {error}", target.path.display()))?;
    if renamed_count(&data) > 0 {
        return Err(format!(
            "{} already carries a renamed gate literal; a backup must come from the stock copy",
            target.path.display()
        ));
    }
    remember(target, &data)
}

/// Copies the binary next to the backups and records where it came from.
pub(super) fn remember(target: &Target, data: &[u8]) -> Result<PathBuf, String> {
    let dir = backup_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let mut hasher = sha256::Sha256::new();
    hasher.update(data);
    let hash = sha256::hex(&hasher.finalize());
    let short = &hash[..12.min(hash.len())];
    let stem = target.path.file_stem().map_or("language_server", |name| {
        name.to_str().unwrap_or("language_server")
    });
    let marked = format!(
        "{stem}-{}-{short}.bak",
        target.path.parent().map_or_else(
            || "bin".to_owned(),
            |parent| parent
                .to_str()
                .unwrap_or("bin")
                .replace(['\\', '/', ':'], "_"),
        )
    );
    let path = dir.join(marked);
    crate::atomic::write_atomic(&path, data)?;
    let meta = path.with_extension("bak.meta");
    let contents = format!(
        "version={}\nsize={}\nsha256={}\nsource={}\n",
        target.version,
        data.len(),
        hash,
        target.path.display()
    );
    crate::atomic::write_atomic(&meta, contents.as_bytes())
        .map_err(|error| format!("cannot write metadata: {error}"))?;
    Ok(path)
}

/// Lists backups recorded on disk.
pub(crate) fn backups() -> Vec<Backup> {
    let mut found = Vec::new();
    for dir in backup_dirs() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("bak") {
                continue;
            }
            let meta = path.with_extension("bak.meta");
            let Some((version, hash, source)) = super::meta::fields(&meta, &path) else {
                continue;
            };
            if source.is_empty() || hash.is_empty() {
                continue;
            }
            found.push(Backup {
                path,
                source: PathBuf::from(source),
                version,
                hash,
            });
        }
    }
    found.sort_by(|left, right| left.path.cmp(&right.path));
    found
}

/// True when the bytes are a stock original: gate literals present and none
/// renamed yet. A backup taken after a patch has renamed literals and is not.
fn is_stock_file(path: &Path) -> bool {
    counts(path).is_ok_and(|(stock, patched)| stock > 0 && patched == 0)
}

/// True when the copy still carries at least one renamed gate literal.
fn has_patched(path: &Path) -> bool {
    counts(path).is_ok_and(|(_, patched)| patched > 0)
}

/// True when both paths name the same file, resolving case and symlinks.
pub(crate) fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (
        crate::path_resolve::canonicalize(left),
        crate::path_resolve::canonicalize(right),
    ) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

/// The newest stock backup for every source path, skipping backups that carry
/// renamed literals: restoring one of those would put patched bytes back.
pub(crate) fn stock_backups() -> Vec<Backup> {
    select_stock(backups())
}

pub(super) fn select_stock(candidates: Vec<Backup>) -> Vec<Backup> {
    let mut newest: Vec<(String, SystemTime, Backup)> = Vec::new();
    for backup in candidates {
        if !is_stock_file(&backup.path) {
            continue;
        }
        let key = backup.source.to_string_lossy().into_owned();
        let modified = std::fs::metadata(&backup.path)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(UNIX_EPOCH);
        match newest.iter_mut().find(|(existing, _, _)| *existing == key) {
            Some((_, time, current)) if (modified, &backup.path) > (*time, &current.path) => {
                *time = modified;
                *current = backup;
            }
            Some(_) => {}
            None => newest.push((key, modified, backup)),
        }
    }
    newest.sort_by(|left, right| left.2.path.cmp(&right.2.path));
    newest.into_iter().map(|(_, _, backup)| backup).collect()
}

/// What `chai patch restore` can revert for the language servers.
pub(crate) struct RestorePlan {
    /// Stock backups for copies that still carry renamed literals.
    pub(crate) backups: Vec<Backup>,
    /// Patched copies without a stock backup: they are reverted in place.
    pub(crate) inverse: Vec<Target>,
}

pub(crate) fn restore_plan() -> RestorePlan {
    let mut backups = stock_backups();
    backups.retain(|backup| has_patched(&backup.source));
    let inverse = super::targets()
        .into_iter()
        .filter(|target| has_patched(&target.path))
        .filter(|target| {
            !backups
                .iter()
                .any(|backup| same_path(&backup.source, &target.path))
        })
        .collect();
    RestorePlan { backups, inverse }
}

/// The inverse rename for a copy whose backup is gone.
pub(crate) fn restore_in_place(path: &Path) -> Result<(), String> {
    let _lock = crate::atomic::Lock::acquire(path)?;
    let data =
        std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let renamed: usize = PAIRS.iter().map(|pair| count_in(&data, pair.to)).sum();
    let unified = crate::unified::detect(&data).map_err(|error| {
        format!(
            "{}: unrecognized unified sign-in gate: {error}",
            path.display()
        )
    })?;
    let unified_patched = unified.state == crate::unified::State::Patched;
    if renamed == 0 && !unified_patched {
        return Err(format!("{} is not patched", path.display()));
    }
    stop_holders(path);
    let mut restored = if renamed > 0 {
        super::unreplace_all(&data)
    } else {
        data.clone()
    };
    if unified_patched {
        let bytes = crate::unified::stock_bytes(unified.arch).ok_or_else(|| {
            format!(
                "{}: unified sign-in gate has an unknown architecture",
                path.display()
            )
        })?;
        let Some(slot) = unified
            .offset
            .checked_add(bytes.len())
            .and_then(|end| restored.get_mut(unified.offset..end))
        else {
            return Err(format!(
                "{}: unified sign-in gate is outside the binary",
                path.display()
            ));
        };
        slot.copy_from_slice(bytes);
    }
    if renamed > 0 || unified_patched {
        crate::pe::fixup_if_pe(&mut restored);
    }
    write_signed(path, "ide-restore", &restored)?;
    resign::after_restore(path);
    if !counts(path).is_ok_and(|(_, patched)| patched == 0) {
        return Err(format!(
            "restored-still-patched: {} still carries a renamed literal after restore",
            path.display()
        ));
    }
    match unified_finding(path) {
        Ok(finding)
            if matches!(
                finding.state,
                crate::unified::State::Absent | crate::unified::State::Stock
            ) =>
        {
            Ok(())
        }
        Ok(_) | Err(_) => Err(format!(
            "restored-still-patched: {} still carries a unified sign-in patch",
            path.display()
        )),
    }
}

/// Puts a recorded backup back, after checking its hash.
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
    if !is_stock_file(&backup.path) {
        return Err(format!(
            "backup {} is not a stock original: it carries a renamed gate literal",
            backup.path.display()
        ));
    }
    let _lock = crate::atomic::Lock::acquire(&backup.source)?;
    let data = std::fs::read(&backup.path)
        .map_err(|error| format!("cannot read {}: {error}", backup.path.display()))?;
    stop_holders(&backup.source);
    write_signed(&backup.source, "ide-restore", &data)?;
    resign::after_restore(&backup.source);
    if !counts(&backup.source).is_ok_and(|(_, patched)| patched == 0) {
        return Err(format!(
            "restored-still-patched: {} still carries a renamed literal after restore",
            backup.source.display()
        ));
    }
    Ok(())
}
