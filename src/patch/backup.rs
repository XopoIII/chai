//! Backups and restore for the `agy` binary.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{State, install_signed, state, state_at, stop_agy};
use crate::config;
use crate::sha256;

/// Metadata stored next to a backup.
#[derive(Debug, Clone)]
pub(crate) struct Backup {
    pub(crate) path: PathBuf,
    pub(crate) source: PathBuf,
    pub(crate) version: String,
    pub(crate) hash: String,
}

fn backup_dir() -> PathBuf {
    config::data_dir().join("agy")
}

/// Every backup directory a restore can see.
///
/// The running Windows service saves under `%ProgramData%`; a later user
/// command looks in its own state root, so both roots are merged there.
fn backup_dirs() -> Vec<PathBuf> {
    let current = backup_dir();
    let mut dirs = vec![current.clone()];
    if !config::system_mode() {
        let system = config::system_data_dir().join("agy");
        if system != current {
            dirs.push(system);
        }
    }
    dirs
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
            if let Some((version, hash)) = read_meta(&meta) {
                let source = std::fs::read_to_string(&meta)
                    .ok()
                    .and_then(|text| {
                        text.lines()
                            .find_map(|line| line.strip_prefix("source="))
                            .map(|value| PathBuf::from(value.trim()))
                    })
                    .unwrap_or_default();
                found.push(Backup {
                    path,
                    source,
                    version,
                    hash,
                });
            }
        }
    }
    found.sort_by(|left, right| left.path.cmp(&right.path));
    found
}

/// Copies the current binary into the backup directory with metadata.
pub(crate) fn backup() -> Result<Backup, String> {
    let status = super::status()?;
    if matches!(state_at(&status.path), Ok(State::Patched | State::Partial)) {
        return Err(format!(
            "{} already carries a patched gate; a backup must come from the stock binary",
            status.path.display()
        ));
    }
    write_backup(&status.path, &status.version, status.size)
}

/// Backs up one `agy` copy, whichever installation it belongs to.
pub(super) fn write_backup(source: &Path, version: &str, size: u64) -> Result<Backup, String> {
    let data = std::fs::read(source)
        .map_err(|error| format!("cannot read {}: {error}", source.display()))?;
    let mut hasher = sha256::Sha256::new();
    hasher.update(&data);
    let hash = sha256::hex(&hasher.finalize());
    let dir = backup_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let short = &hash[..12.min(hash.len())];
    let path = dir.join(format!("agy-{version}-{short}.bak"));
    let meta = path.with_extension("bak.meta");
    crate::atomic::write_atomic(&path, &data)?;
    let contents = format!(
        "version={version}\nsize={size}\nsha256={hash}\nsource={}\n",
        source.display()
    );
    crate::atomic::write_atomic(&meta, contents.as_bytes())
        .map_err(|error| format!("cannot write metadata: {error}"))?;

    Ok(Backup {
        path,
        source: source.to_path_buf(),
        version: version.to_owned(),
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
    if matches!(state_at(&backup.path), Ok(State::Patched | State::Partial)) {
        return Err(format!(
            "backup {} is not a stock original: it carries a patched gate",
            backup.path.display()
        ));
    }
    let target = if backup.source.as_os_str().is_empty() {
        crate::provider::detect_agy()?.path
    } else {
        backup.source.clone()
    };
    let data = std::fs::read(&backup.path)
        .map_err(|error| format!("cannot read {}: {error}", backup.path.display()))?;
    stop_agy(&target);
    install_signed(&target, "patch-restore", &data)?;
    if matches!(state_at(&target), Ok(State::Patched | State::Partial)) {
        return Err(format!(
            "restored-still-patched: {} still carries a patched gate after restore",
            target.display()
        ));
    }
    Ok(())
}

/// The newest stock backup recorded for one source copy at one version.
///
/// A partially patched binary must not write a backup of its own bytes: that
/// copy already carries a patched gate and cannot be restored as an original.
/// A backup from an older version is skipped too: restoring it would downgrade
/// the installed `agy` after an update.
pub(super) fn stock_backup_for(source: &Path, version: &str) -> Option<Backup> {
    let mut best: Option<(SystemTime, Backup)> = None;
    for backup in backups() {
        if !backup_applies(&backup, source, version) {
            continue;
        }
        if !matches!(state_at(&backup.path), Ok(State::Stock)) {
            continue;
        }
        let modified = std::fs::metadata(&backup.path)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(UNIX_EPOCH);
        if best
            .as_ref()
            .is_none_or(|(best_modified, _)| modified > *best_modified)
        {
            best = Some((modified, backup));
        }
    }
    best.map(|(_, backup)| backup)
}

/// The newest stock backup for the installed `agy`, when it is patched.
///
/// A backup taken from an already patched (or partially patched) binary carries
/// patched bytes and is skipped: restoring it would put the patch back instead
/// of removing it. Backups of other installations rank below the current one.
pub(crate) fn stock_backup() -> Option<Backup> {
    if !matches!(state(), Ok(State::Patched | State::Partial)) {
        return None;
    }
    let current = crate::provider::detect_agy().ok();
    let current_path = current.as_ref().map(|agy| agy.path.as_path());
    let current_version = current.as_ref().map(|agy| agy.version.as_str());
    let mut best: Option<(bool, SystemTime, Backup)> = None;
    for backup in backups() {
        if !matches!(state_at(&backup.path), Ok(State::Stock)) {
            continue;
        }
        if current_version.is_some_and(|version| backup.version != version) {
            continue;
        }
        let preferred = backup.source.as_os_str().is_empty()
            || current_path.is_none_or(|path| same_path(&backup.source, path));
        let modified = std::fs::metadata(&backup.path)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(UNIX_EPOCH);
        let replace = match &best {
            None => true,
            Some((best_preferred, best_modified, best_backup)) => {
                (preferred && !*best_preferred)
                    || (preferred == *best_preferred
                        && (modified, &backup.path) > (*best_modified, &best_backup.path))
            }
        };
        if replace {
            best = Some((preferred, modified, backup));
        }
    }
    best.map(|(_, _, backup)| backup)
}

fn backup_applies(backup: &Backup, source: &Path, version: &str) -> bool {
    backup.version == version && same_path(&backup.source, source)
}

fn same_path(left: &Path, right: &Path) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn backup(source: &str, version: &str) -> Backup {
        Backup {
            path: PathBuf::from("/tmp/agy.bak"),
            source: PathBuf::from(source),
            version: version.to_owned(),
            hash: "0".repeat(64),
        }
    }

    #[test]
    fn a_backup_from_another_version_does_not_apply() {
        let source = Path::new("/usr/local/bin/agy");
        assert!(backup_applies(
            &backup("/usr/local/bin/agy", "1.6.7"),
            source,
            "1.6.7"
        ));
        assert!(!backup_applies(
            &backup("/usr/local/bin/agy", "1.6.6"),
            source,
            "1.6.7"
        ));
        assert!(!backup_applies(
            &backup("/opt/agy", "1.6.7"),
            source,
            "1.6.7"
        ));
    }
}
