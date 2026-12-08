use std::path::PathBuf;

use crate::config;

#[derive(Clone)]
pub struct Entry {
    pub original: PathBuf,
    pub backup: PathBuf,
}

fn journal_path() -> PathBuf {
    config::data_dir().join("journal.tsv")
}

pub fn load() -> Vec<Entry> {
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

pub fn save(entries: &[Entry]) -> std::io::Result<()> {
    std::fs::create_dir_all(config::data_dir())?;
    let path = journal_path();
    let tmp = path.with_extension("tsv.tmp");
    let mut text = String::new();
    for e in entries {
        text.push_str(&format!(
            "{}\t{}\n",
            e.original.display(),
            e.backup.display()
        ));
    }
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn is_dirty() -> bool {
    !load().is_empty()
}

pub fn restore_all() -> std::io::Result<Vec<String>> {
    let entries = load();
    let mut restored = Vec::new();
    let mut left = Vec::new();
    for e in entries {
        if e.backup.exists() {
            std::fs::copy(&e.backup, &e.original)?;
            let _ = std::fs::remove_file(&e.backup);
            restored.push(e.original.display().to_string());
        } else {
            left.push(e);
        }
    }
    save(&left)?;
    Ok(restored)
}
