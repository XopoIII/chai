//! Verified Smart DNS answers, cached next to the other state.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::net::Ipv4Addr;
use std::path::PathBuf;

/// One cached group result.
#[derive(Clone, Default)]
pub(super) struct Entry {
    pub(super) verified: u64,
    pub(super) tried: u64,
    pub(super) addresses: Vec<Ipv4Addr>,
}

/// Cached results live next to the other state.
fn path() -> PathBuf {
    crate::config::data_dir().join("smart.dns")
}

/// Loads the cache; a missing or broken file is an empty cache.
pub(super) fn load() -> BTreeMap<String, Entry> {
    let Ok(text) = std::fs::read_to_string(path()) else {
        return BTreeMap::new();
    };
    let mut cache = BTreeMap::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let (Some(group), Some(verified), Some(tried), Some(list)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (Ok(verified), Ok(tried)) = (verified.parse(), tried.parse()) else {
            continue;
        };
        let addresses = list
            .split(',')
            .filter_map(|address| address.parse().ok())
            .collect();
        cache.insert(
            group.to_owned(),
            Entry {
                verified,
                tried,
                addresses,
            },
        );
    }
    cache
}

/// Writes the cache atomically; failures are ignored on purpose.
pub(super) fn save(cache: &BTreeMap<String, Entry>) {
    let path = path();
    let Some(parent) = path.parent() else {
        return;
    };
    if crate::config::private_dir(parent).is_err() {
        return;
    }
    let mut text = String::from("# chai smart dns cache\n");
    for (group, entry) in cache {
        let list = entry
            .addresses
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let _ = writeln!(text, "{group}\t{}\t{}\t{list}", entry.verified, entry.tried);
    }
    let temporary = path.with_extension("dns.tmp");
    if std::fs::write(&temporary, text).is_ok() {
        let _ = std::fs::rename(&temporary, &path);
    }
}
