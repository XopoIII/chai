//! Relays set aside after the server rejected them by region.
//!
//! A relay can pass every TLS check and still be useless: Google answers from
//! its exit address with `400 User location is not supported`, because the API
//! does not serve the country the relay leaves from. The live check sees that
//! answer once, the address is set aside, and the next plan starts from another
//! relay instead of repeating the same failure.
//!
//! Entries expire on their own. The file is plain text and lives in the state
//! directory, so `chai uninstall` removes it with everything else.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// How long an address stays set aside after a region rejection.
const BLOCK_SECS: u64 = 1800;

/// Upper bound on remembered addresses: this is state, not a log.
const MAX_ENTRIES: usize = 16;

/// One set-aside relay.
#[derive(Debug, Clone)]
struct Entry {
    until: u64,
    reason: String,
}

/// The state file, next to the Smart DNS cache.
fn path() -> PathBuf {
    crate::config::data_dir().join("relay-quarantine")
}

/// Seconds since the Unix epoch, or zero when the clock is before it.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

/// Sets a relay aside for the default period.
pub(crate) fn block(relay: &str, reason: &str) {
    block_for(relay, reason, BLOCK_SECS);
}

/// Sets a relay aside until `now + seconds`.
pub(crate) fn block_for(relay: &str, reason: &str, seconds: u64) {
    let path = path();
    let mut entries = load(&path);
    prune(&mut entries);
    entries.insert(
        relay.to_owned(),
        Entry {
            until: now().saturating_add(seconds),
            reason: reason.to_owned(),
        },
    );
    trim(&mut entries);
    save(&path, &entries);
}

/// Sets every relay aside, as one region rejection covers the whole list.
pub(crate) fn block_all(relays: &[String], reason: &str) {
    for relay in relays {
        block(relay, reason);
    }
}

/// Drops the set-aside addresses while keeping the order of the rest.
pub(crate) fn live(relays: &[String]) -> Vec<String> {
    live_in(&path(), relays)
}

/// [`live`] against an explicit state file, so tests stay off the real one.
fn live_in(path: &Path, relays: &[String]) -> Vec<String> {
    let mut entries = load(path);
    prune(&mut entries);
    relays
        .iter()
        .filter(|relay| !entries.contains_key(*relay))
        .cloned()
        .collect()
}

/// Every address that is currently set aside, with the reason.
pub(crate) fn aside() -> Vec<(String, u64, String)> {
    let mut entries = load(&path());
    prune(&mut entries);
    let now = now();
    entries
        .into_iter()
        .map(|(relay, entry)| (relay, entry.until.saturating_sub(now), entry.reason))
        .collect()
}

/// Forgets every set-aside address.
pub(crate) fn clear() {
    save(&path(), &BTreeMap::new());
}

/// Forgets one address, leaving the rest set aside.
pub(crate) fn clear_relay(relay: &str) {
    let path = path();
    let mut entries = load(&path);
    if entries.remove(relay).is_some() {
        save(&path, &entries);
    }
}

/// Loads the state file; a missing or broken file is empty state.
fn load(path: &Path) -> BTreeMap<String, Entry> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let mut entries = BTreeMap::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let (Some(relay), Some(until), Some(reason)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if relay.starts_with('#') {
            continue;
        }
        let Ok(until) = until.parse::<u64>() else {
            continue;
        };
        entries.insert(
            relay.to_owned(),
            Entry {
                until,
                reason: reason.replace('\t', " "),
            },
        );
    }
    entries
}

/// Writes the state atomically; failures are ignored on purpose.
fn save(path: &Path, entries: &BTreeMap<String, Entry>) {
    let Some(parent) = path.parent() else {
        return;
    };
    if crate::config::private_dir(parent).is_err() {
        return;
    }
    let mut text = String::from("# chai relays set aside after a region rejection\n");
    for (relay, entry) in entries {
        let _ = writeln!(text, "{relay}\t{}\t{}", entry.until, entry.reason);
    }
    let temporary = path.with_extension("quarantine.tmp");
    if std::fs::write(&temporary, text).is_ok() {
        let _ = std::fs::rename(&temporary, path);
    }
}

/// Removes expired entries.
fn prune(entries: &mut BTreeMap<String, Entry>) {
    let now = now();
    entries.retain(|_, entry| entry.until > now);
}

/// Keeps the file bounded when many relays are rejected in a row.
fn trim(entries: &mut BTreeMap<String, Entry>) {
    while entries.len() > MAX_ENTRIES {
        let Some(oldest) = entries
            .iter()
            .min_by_key(|(_, entry)| entry.until)
            .map(|(relay, _)| relay.clone())
        else {
            break;
        };
        entries.remove(&oldest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temporary() -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let unique = std::process::id() as u64;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.subsec_nanos());
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("chai-quarantine-{unique}-{nanos}-{serial}"))
    }

    #[test]
    fn forgetting_one_relay_keeps_the_others() {
        let path = temporary();
        let mut entries = BTreeMap::new();
        for relay in ["1.2.3.4", "5.6.7.8"] {
            entries.insert(
                relay.to_owned(),
                Entry {
                    until: now() + 600,
                    reason: "region".to_owned(),
                },
            );
        }
        save(&path, &entries);
        let mut loaded = load(&path);
        loaded.remove("1.2.3.4");
        save(&path, &loaded);
        let live = live_in(&path, &["1.2.3.4".to_owned(), "5.6.7.8".to_owned()]);
        assert_eq!(live, vec!["1.2.3.4".to_owned()]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_set_aside_relay_leaves_the_candidate_list() {
        let path = temporary();
        let mut entries = BTreeMap::new();
        entries.insert(
            "1.2.3.4".to_owned(),
            Entry {
                until: now() + 600,
                reason: "region".to_owned(),
            },
        );
        save(&path, &entries);
        let live = live_in(&path, &["1.2.3.4".to_owned(), "5.6.7.8".to_owned()]);
        assert_eq!(live, vec!["5.6.7.8".to_owned()]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_expired_entry_is_ignored() {
        let path = temporary();
        let mut entries = BTreeMap::new();
        entries.insert(
            "1.2.3.4".to_owned(),
            Entry {
                until: now().saturating_sub(1),
                reason: "region".to_owned(),
            },
        );
        save(&path, &entries);
        let mut loaded = load(&path);
        prune(&mut loaded);
        assert!(loaded.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_file_stays_bounded() {
        let mut entries = BTreeMap::new();
        for index in 0..(MAX_ENTRIES + 4) {
            entries.insert(
                format!("10.0.0.{index}"),
                Entry {
                    until: now() + index as u64,
                    reason: "region".to_owned(),
                },
            );
        }
        trim(&mut entries);
        assert_eq!(entries.len(), MAX_ENTRIES);
        assert!(!entries.contains_key("10.0.0.0"));
    }

    #[test]
    fn a_missing_file_is_empty_state() {
        let path = temporary().with_extension("absent");
        assert!(load(&path).is_empty());
    }
}
