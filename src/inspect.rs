//! Persistent cache of file inspection verdicts keyed by size and mtime.
//!
//! Inspecting a large binary or asking the OS to verify a signature is slow.
//! A verdict is reused only while the file keeps the same size and modification
//! time and has not changed for a few seconds, so a write in progress is never
//! remembered and an updated build is inspected again.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A file modified more recently than this is not trusted to be settled.
const SETTLE: Duration = Duration::from_secs(5);
/// Upper bound on remembered verdicts.
const MAX_ENTRIES: usize = 64;
const HEADER: &str = "# chai inspect cache v1";

static SAVE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    size: u64,
    secs: u64,
    nanos: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    stamp: Stamp,
    verdict: String,
}

type Key = (String, String);
type Entries = BTreeMap<Key, Entry>;

fn cache_path() -> PathBuf {
    crate::config::data_dir().join("inspect-cache.tsv")
}

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?;
    let age = SystemTime::now().duration_since(modified).ok()?;
    if age < SETTLE {
        return None;
    }
    let since = modified.duration_since(UNIX_EPOCH).ok()?;
    Some(Stamp {
        size: metadata.len(),
        secs: since.as_secs(),
        nanos: since.subsec_nanos(),
    })
}

fn cacheable(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

fn key_of(kind: &str, path: &Path) -> Option<Key> {
    let path = path.to_str()?;
    (cacheable(kind) && cacheable(path)).then(|| (kind.to_owned(), path.to_owned()))
}

fn parse_line(line: &str) -> Option<(Key, Entry)> {
    let mut fields = line.split('\t');
    let kind = fields.next()?;
    let path = fields.next()?;
    let verdict = fields.next()?;
    let size = fields.next()?.parse().ok()?;
    let secs = fields.next()?.parse().ok()?;
    let nanos = fields.next()?.parse().ok()?;
    if fields.next().is_some() || !cacheable(verdict) {
        return None;
    }
    Some((
        (kind.to_owned(), path.to_owned()),
        Entry {
            stamp: Stamp { size, secs, nanos },
            verdict: verdict.to_owned(),
        },
    ))
}

fn parse_entries(text: &str) -> Entries {
    let mut entries = Entries::new();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, entry)) = parse_line(line) {
            entries.insert(key, entry);
        }
    }
    entries
}

fn load(file: &Path) -> Entries {
    std::fs::read_to_string(file).map_or_else(|_| Entries::new(), |text| parse_entries(&text))
}

fn save(file: &Path, entries: &Entries) {
    let Some(parent) = file.parent() else {
        return;
    };
    let _ = crate::config::private_dir(parent);
    let mut text = String::from(HEADER);
    text.push('\n');
    for ((kind, path), entry) in entries {
        let _ = writeln!(
            text,
            "{kind}\t{path}\t{}\t{}\t{}\t{}",
            entry.verdict, entry.stamp.size, entry.stamp.secs, entry.stamp.nanos
        );
    }
    let name = file.file_name().map_or_else(
        || "inspect-cache.tsv".into(),
        |name| name.to_string_lossy().into_owned(),
    );
    let temporary = file.with_file_name(format!("{name}.{}.tmp", std::process::id()));
    if std::fs::write(&temporary, text).is_ok() && std::fs::rename(&temporary, file).is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
}

fn prune(entries: &mut Entries) {
    if entries.len() <= MAX_ENTRIES {
        return;
    }
    entries.retain(|(_, path), _| Path::new(path).exists());
    while entries.len() > MAX_ENTRIES {
        let Some(first) = entries.keys().next().cloned() else {
            break;
        };
        entries.remove(&first);
    }
}

/// Returns a remembered verdict, or computes and stores it for a settled file.
pub(crate) fn cached(
    kind: &str,
    path: &Path,
    compute: impl FnOnce() -> Result<String, String>,
) -> Result<String, String> {
    cached_at(&cache_path(), kind, path, compute)
}

fn cached_at(
    file: &Path,
    kind: &str,
    path: &Path,
    compute: impl FnOnce() -> Result<String, String>,
) -> Result<String, String> {
    let current = stamp(path);
    let key = key_of(kind, path);
    if let (Some(current), Some(key)) = (&current, &key) {
        let entries = load(file);
        if let Some(entry) = entries.get(key)
            && entry.stamp == *current
        {
            return Ok(entry.verdict.clone());
        }
    }
    let verdict = compute()?;
    if let (Some(current), Some(key)) = (current, key)
        && cacheable(&verdict)
    {
        let _guard = SAVE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut entries = load(file);
        entries.insert(
            key,
            Entry {
                stamp: current,
                verdict: verdict.clone(),
            },
        );
        prune(&mut entries);
        save(file, &entries);
    }
    Ok(verdict)
}

#[cfg(test)]
#[path = "inspect_tests.rs"]
mod tests;
