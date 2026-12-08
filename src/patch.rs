//! Safe bookkeeping for the `agy` binary: status, backup and restore.
//!
//! Byte patching is intentionally not automated. Applying a patch without a
//! verified signature for the exact `agy` version could brick a working
//! install, so `apply` refuses until a signature table exists.

use std::path::{Path, PathBuf};

use crate::config;
use crate::sha256;

/// Metadata stored next to a backup.
#[derive(Debug, Clone)]
pub(crate) struct Backup {
    pub(crate) path: PathBuf,
    pub(crate) version: String,
    pub(crate) hash: String,
}

/// The observed state of the installed `agy`.
#[derive(Debug)]
pub(crate) struct Status {
    pub(crate) path: PathBuf,
    pub(crate) version: String,
    pub(crate) size: u64,
    pub(crate) hash: Option<String>,
    pub(crate) backups: Vec<Backup>,
}

fn backup_dir() -> PathBuf {
    config::data_dir().join("agy")
}

fn read_meta(path: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut version = String::new();
    let mut hash = String::new();
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("version=") {
            value.trim().clone_into(&mut version);
        } else if let Some(value) = line.strip_prefix("sha256=") {
            value.trim().clone_into(&mut hash);
        }
    }
    Some((version, hash))
}

/// Lists backups recorded on disk.
pub(crate) fn backups() -> Vec<Backup> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(backup_dir()) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("bak") {
            continue;
        }
        let meta = path.with_extension("bak.meta");
        if let Some((version, hash)) = read_meta(&meta) {
            found.push(Backup {
                path,
                version,
                hash,
            });
        }
    }
    found.sort_by(|left, right| left.path.cmp(&right.path));
    found
}

/// Inspects the installed binary without changing anything.
pub(crate) fn status() -> Result<Status, String> {
    let agy = crate::provider::detect_agy()?;
    let metadata = std::fs::metadata(&agy.path)
        .map_err(|error| format!("cannot read {}: {error}", agy.path.display()))?;
    let hash = sha256::file_hex(&agy.path).ok();
    Ok(Status {
        path: agy.path,
        version: agy.version,
        size: metadata.len(),
        hash,
        backups: backups(),
    })
}

/// Copies the current binary into the backup directory with metadata.
pub(crate) fn backup() -> Result<Backup, String> {
    let status = status()?;
    let hash = status
        .hash
        .clone()
        .ok_or_else(|| "cannot hash the current binary".to_owned())?;
    let dir = backup_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let short = &hash[..12.min(hash.len())];
    let path = dir.join(format!("agy-{}-{short}.bak", status.version));
    let meta = path.with_extension("bak.meta");
    std::fs::copy(&status.path, &path)
        .map_err(|error| format!("cannot copy {}: {error}", status.path.display()))?;
    let contents = format!(
        "version={}\nsize={}\nsha256={}\nsource={}\n",
        status.version,
        status.size,
        hash,
        status.path.display()
    );
    std::fs::write(&meta, contents).map_err(|error| format!("cannot write metadata: {error}"))?;

    Ok(Backup {
        path,
        version: status.version,
        hash,
    })
}

/// Restores a backup, verifying its recorded hash first.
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
    let agy = crate::provider::detect_agy()?;
    std::fs::copy(&backup.path, &agy.path)
        .map_err(|error| format!("cannot restore {}: {error}", agy.path.display()))?;
    Ok(())
}

/// Explains why automatic patching is not available yet.
pub(crate) fn apply() -> Result<(), String> {
    Err(
        "automatic patching is not implemented: no verified byte signature for this agy version. \
         Use `chai patch backup` to keep a copy, and the existing bypass to patch."
            .to_owned(),
    )
}
