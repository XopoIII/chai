//! What each relay answered across runs.
//!
//! A probe sees one moment. A relay that failed twice this morning is a worse
//! candidate than one that answered every time, even when both answer now, so
//! the counters persist next to the other state and only reorder the addresses
//! the user already has. An untested relay keeps its place: chai never demotes
//! an address it has not tried.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Upper bound on remembered addresses; this is state, not a log.
const MAX_ENTRIES: usize = 32;

/// How one relay behaved so far.
#[derive(Debug, Clone, Default)]
struct Entry {
    ok: u32,
    fail: u32,
    last_ms: u64,
    last_error: String,
}

/// The state file, next to the Smart DNS cache and the quarantine list.
fn path() -> PathBuf {
    crate::config::data_dir().join("relay-stats")
}

/// Records a batch, so a plan that probes eight relays writes the file once.
pub(crate) fn record_all(probes: &[(String, bool, u128)]) {
    record_in(&path(), probes);
}

/// Reorders relays: the ones that never failed keep their place, the rest go
/// after them, worst first.
pub(crate) fn rank(relays: &[String]) -> Vec<String> {
    rank_in(&path(), relays)
}

/// Human summary for one relay, or `None` when it was never probed.
pub(crate) fn describe(relay: &str) -> Option<String> {
    let entries = load(&path());
    let entry = entries.get(relay)?;
    let mut text = format!("{} ok · {} fail", entry.ok, entry.fail);
    if entry.last_ms > 0 {
        let _ = write!(text, " · {} ms", entry.last_ms);
    }
    if !entry.last_error.is_empty() {
        let _ = write!(text, " · {}", entry.last_error);
    }
    Some(text)
}

/// Every relay with counters, ordered by address, for the support report.
pub(crate) fn entries() -> Vec<(String, u32, u32, u64)> {
    load(&path())
        .into_iter()
        .map(|(relay, entry)| (relay, entry.ok, entry.fail, entry.last_ms))
        .collect()
}

fn record_in(path: &Path, probes: &[(String, bool, u128)]) {
    if probes.is_empty() {
        return;
    }
    let mut entries = load(path);
    for (relay, ok, latency_ms) in probes {
        let entry = entries.entry(relay.clone()).or_default();
        if *ok {
            entry.ok = entry.ok.saturating_add(1);
            // One success cancels one earlier failure: the order follows what
            // the relay did recently, not what it did a week ago.
            entry.fail = entry.fail.saturating_sub(1);
            entry.last_ms = (*latency_ms).min(u128::from(u64::MAX)) as u64;
            entry.last_error.clear();
        } else {
            entry.fail = entry.fail.saturating_add(1);
            "did not answer".clone_into(&mut entry.last_error);
        }
    }
    trim(&mut entries);
    save(path, &entries);
}

fn rank_in(path: &Path, relays: &[String]) -> Vec<String> {
    let entries = load(path);
    let mut ordered = relays.to_vec();
    ordered.sort_by_key(|relay| match entries.get(relay) {
        Some(entry) if entry.fail > 0 => (1_u8, entry.fail, entry.last_ms),
        _ => (0, 0, 0),
    });
    ordered
}

/// Loads the counters; a missing or broken file is empty state.
fn load(path: &Path) -> BTreeMap<String, Entry> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let mut entries = BTreeMap::new();
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        let mut parts = line.split('\t');
        let (Some(relay), Some(ok), Some(fail), Some(last_ms)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (Ok(ok), Ok(fail), Ok(last_ms)) = (ok.parse(), fail.parse(), last_ms.parse()) else {
            continue;
        };
        let last_error = parts.next().unwrap_or_default().replace('\t', " ");
        entries.insert(
            relay.to_owned(),
            Entry {
                ok,
                fail,
                last_ms,
                last_error,
            },
        );
    }
    entries
}

/// Writes the counters atomically; failures are ignored on purpose.
fn save(path: &Path, entries: &BTreeMap<String, Entry>) {
    let Some(parent) = path.parent() else {
        return;
    };
    if crate::config::private_dir(parent).is_err() {
        return;
    }
    let mut text = String::from("# chai relay counters\n");
    for (relay, entry) in entries {
        let _ = writeln!(
            text,
            "{relay}\t{}\t{}\t{}\t{}",
            entry.ok, entry.fail, entry.last_ms, entry.last_error
        );
    }
    let temporary = path.with_extension("stats.tmp");
    if std::fs::write(&temporary, text).is_ok() {
        let _ = std::fs::rename(&temporary, path);
    }
}

/// Keeps the file bounded, dropping the least used addresses first.
fn trim(entries: &mut BTreeMap<String, Entry>) {
    while entries.len() > MAX_ENTRIES {
        let Some(least) = entries
            .iter()
            .min_by_key(|(_, entry)| entry.ok.saturating_add(entry.fail))
            .map(|(relay, _)| relay.clone())
        else {
            break;
        };
        entries.remove(&least);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQUENCE: AtomicU64 = AtomicU64::new(1);
        let unique = std::process::id() as u64;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.subsec_nanos());
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("chai-stats-{unique}-{nanos}-{sequence}"))
    }

    #[test]
    fn a_relay_that_failed_goes_last() {
        let path = temporary();
        record_in(
            &path,
            &[
                ("1.1.1.1".to_owned(), true, 100),
                ("2.2.2.2".to_owned(), false, 0),
            ],
        );
        let relays = vec![
            "2.2.2.2".to_owned(),
            "1.1.1.1".to_owned(),
            "3.3.3.3".to_owned(),
        ];
        let ranked = rank_in(&path, &relays);
        assert_eq!(
            ranked,
            vec![
                "1.1.1.1".to_owned(),
                "3.3.3.3".to_owned(),
                "2.2.2.2".to_owned()
            ]
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_recovered_relay_returns_to_its_place() {
        let path = temporary();
        record_in(&path, &[("1.1.1.1".to_owned(), false, 0)]);
        record_in(&path, &[("1.1.1.1".to_owned(), true, 90)]);
        let ranked = rank_in(&path, &["1.1.1.1".to_owned(), "2.2.2.2".to_owned()]);
        assert_eq!(ranked, vec!["1.1.1.1".to_owned(), "2.2.2.2".to_owned()]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn counters_are_readable_and_summarised() {
        let path = temporary();
        record_in(
            &path,
            &[
                ("1.1.1.1".to_owned(), true, 120),
                ("1.1.1.1".to_owned(), true, 80),
            ],
        );
        let entries = load(&path);
        let entry = entries.get("1.1.1.1");
        assert!(entry.is_some_and(|entry| entry.ok == 2 && entry.last_ms == 80));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_file_stays_bounded() {
        let mut entries = BTreeMap::new();
        for index in 0..(MAX_ENTRIES + 3) {
            entries.insert(
                format!("10.0.0.{index}"),
                Entry {
                    ok: 1,
                    fail: index as u32,
                    last_ms: 1,
                    last_error: String::new(),
                },
            );
        }
        trim(&mut entries);
        assert_eq!(entries.len(), MAX_ENTRIES);
        assert!(!entries.contains_key("10.0.0.0"));
    }
}
