//! Journal of changed files, used by `chipai revert`.

use std::fmt::Write as _;
use std::path::PathBuf;

use crate::config;

/// One recorded file change.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub(crate) original: PathBuf,
    pub(crate) backup: PathBuf,
}

fn journal_path() -> PathBuf {
    config::data_dir().join("journal.tsv")
}

/// Loads journal entries from disk.
pub(crate) fn load() -> Vec<Entry> {
    let Ok(text) = std::fs::read_to_string(journal_path()) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for line in text.lines() {
        let Some((original, backup)) = line.split_once('\t') else {
            continue;
        };
        if original.trim().is_empty() || backup.trim().is_empty() {
            continue;
        }
        entries.push(Entry {
            original: PathBuf::from(original),
            backup: PathBuf::from(backup),
        });
    }
    entries
}

/// Writes journal entries atomically.
pub(crate) fn save(entries: &[Entry]) -> std::io::Result<()> {
    std::fs::create_dir_all(config::data_dir())?;
    let path = journal_path();
    let temporary = path.with_extension("tsv.tmp");
    let mut text = String::new();
    for entry in entries {
        let _ = writeln!(
            text,
            "{}\t{}",
            entry.original.display(),
            entry.backup.display()
        );
    }
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, &path)?;
    Ok(())
}

/// Returns true when the journal still has entries.
pub(crate) fn is_dirty() -> bool {
    !load().is_empty()
}

/// Restores every recorded file and clears the journal.
pub(crate) fn restore_all() -> std::io::Result<Vec<String>> {
    let entries = load();
    let mut restored = Vec::new();
    let mut remaining = Vec::new();
    for entry in entries {
        if entry.backup.exists() {
            std::fs::copy(&entry.backup, &entry.original)?;
            let _ = std::fs::remove_file(&entry.backup);
            restored.push(entry.original.display().to_string());
        } else {
            remaining.push(entry);
        }
    }
    save(&remaining)?;
    Ok(restored)
}
