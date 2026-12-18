//! Backups and restore planning for the IDE tier gate.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{Target, scan_bytes};
use crate::config;
use crate::sha256;

/// One remembered original archive or script.
#[derive(Debug, Clone)]
pub(crate) struct Backup {
    pub(crate) path: PathBuf,
    pub(crate) source: PathBuf,
    pub(crate) version: String,
    pub(crate) hash: String,
}

fn backup_dir() -> PathBuf {
    config::data_dir().join("ide-gate")
}

fn backup_dirs() -> Vec<PathBuf> {
    let current = backup_dir();
    let mut dirs = vec![current.clone()];
    if !config::system_mode() {
        let system = config::system_data_dir().join("ide-gate");
        if system != current {
            dirs.push(system);
        }
    }
    dirs
}

/// Reads a backup metadata record.
fn fields(meta: &Path) -> Option<(String, String, String)> {
    let text = std::fs::read_to_string(meta).ok()?;
    let mut version = String::new();
    let mut hash = String::new();
    let mut source = String::new();
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("version=") {
            value.trim().clone_into(&mut version);
        } else if let Some(value) = line.strip_prefix("sha256=") {
            value.trim().clone_into(&mut hash);
        } else if let Some(value) = line.strip_prefix("source=") {
            value.trim().clone_into(&mut source);
        }
    }
    Some((version, hash, source))
}

/// Copies one stock file next to the backups and records where it came from.
pub(super) fn remember(target: &Target, data: &[u8]) -> Result<PathBuf, String> {
    let dir = backup_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let mut hasher = sha256::Sha256::new();
    hasher.update(data);
    let hash = sha256::hex(&hasher.finalize());
    let short = &hash[..12.min(hash.len())];
    let stem = target
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("ide-gate");
    let parent = target.path.parent().map_or_else(
        || "ide".to_owned(),
        |parent| {
            parent
                .to_str()
                .unwrap_or("ide")
                .replace(['\\', '/', ':'], "_")
        },
    );
    let path = dir.join(format!("{stem}-{parent}-{short}.bak"));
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

/// Copies one copy without changing it; a patched copy cannot be the original.
pub(crate) fn backup(target: &Target) -> Result<PathBuf, String> {
    let data = std::fs::read(&target.path)
        .map_err(|error| format!("cannot read {}: {error}", target.path.display()))?;
    let scan = scan_bytes(&target.path, &data)?;
    if scan.existing > 0 {
        return Err(format!(
            "{} already carries a patched IDE gate; a backup must come from the stock copy",
            target.path.display()
        ));
    }
    if scan.spans.is_empty() {
        return Err(format!(
            "{} has no stock IDE gate to back up",
            target.path.display()
        ));
    }
    remember(target, &data)
}

/// Lists every recorded backup across the user and service data roots.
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
            let Some((version, hash, source)) = fields(&path.with_extension("bak.meta")) else {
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

/// True when the recorded file is a stock original containing the gate.
fn is_stock_backup(path: &Path, source: &Path) -> bool {
    let Ok(data) = std::fs::read(path) else {
        return false;
    };
    scan_bytes(source, &data).is_ok_and(|scan| !scan.spans.is_empty() && scan.existing == 0)
}

/// Newest stock backup per source, preferring one that still matches the gate.
pub(super) fn newest_stock_backups() -> Vec<Backup> {
    let mut chosen: Vec<(String, SystemTime, Backup)> = Vec::new();
    for backup in backups() {
        if !is_stock_backup(&backup.path, &backup.source) {
            continue;
        }
        let key = backup.source.to_string_lossy().into_owned();
        let modified = std::fs::metadata(&backup.path)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(UNIX_EPOCH);
        match chosen.iter_mut().find(|(existing, _, _)| *existing == key) {
            Some((_, time, current)) if (modified, &backup.path) > (*time, &current.path) => {
                *time = modified;
                *current = backup;
            }
            Some(_) => {}
            None => chosen.push((key, modified, backup)),
        }
    }
    chosen.sort_by(|left, right| left.2.path.cmp(&right.2.path));
    chosen.into_iter().map(|(_, _, backup)| backup).collect()
}

/// A stock backup for this source path, if one is recorded.
pub(super) fn stock_backup_for(source: &Path) -> Option<Backup> {
    newest_stock_backups()
        .into_iter()
        .find(|backup| backup.source == source)
}

/// Backups for copies that still carry a patched IDE gate.
pub(crate) fn restore_plan() -> Vec<Backup> {
    newest_stock_backups()
        .into_iter()
        .filter(|backup| super::has_patched(&backup.source))
        .collect()
}
