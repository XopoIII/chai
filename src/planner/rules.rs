//! Last good browser rules persisted for the next service start.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

const HEADER: &str = "# chai browser rules v1";
const FILE: &str = "rules.tsv";

pub(super) fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Saves verified rules atomically so a restart can open the DNS relay before
/// the first plan completes.
pub(super) fn save(dir: &Path, rules: &BTreeMap<String, Vec<Ipv4Addr>>) -> Result<(), String> {
    if rules.is_empty() {
        return Ok(());
    }
    let mut text = format!("{HEADER}\n");
    for (domain, addresses) in rules {
        let list = addresses
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        text.push_str(domain);
        text.push('\t');
        text.push_str(&list);
        text.push('\n');
    }
    if let Some(parent) = path(dir).parent() {
        crate::config::private_dir(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    crate::atomic::write_atomic(&path(dir), text.as_bytes())
}

/// The routing table the loopback proxy should pin for a session or probe.
///
/// A session proxy started by `chai exec`/`chai run` has no service loop to
/// feed it plan pins, so it reads the last verified browser rules itself. The
/// installed service keeps them in the system data root; an unprivileged
/// caller falls back to the user root when the system file is unavailable.
pub(crate) fn active_rules() -> Option<BTreeMap<String, Vec<Ipv4Addr>>> {
    let installed = crate::service::status().installed;
    let dirs = if installed {
        [
            Some(crate::config::system_data_dir()),
            Some(crate::config::data_dir()),
        ]
    } else {
        [Some(crate::config::data_dir()), None]
    };
    dirs.into_iter()
        .flatten()
        .find_map(|dir| load(&path(&dir)).filter(|rules| !rules.is_empty()))
}

/// The active verified rules as proxy pins, with blocked entries kept empty.
pub(crate) fn active_pins() -> crate::proxy::Pins {
    active_rules().map_or_else(crate::proxy::Pins::new, |rules| to_pins(&rules))
}

/// True when the active verified rules route `host` through a relay.
pub(crate) fn active_routes_host(host: &str) -> bool {
    active_rules().is_some_and(|rules| {
        let host = host.to_ascii_lowercase();
        rules
            .get(&host)
            .is_some_and(|addresses| !addresses.is_empty())
    })
}

/// Converts verified rules into a proxy pin table, preserving blocked entries.
pub(crate) fn to_pins(rules: &BTreeMap<String, Vec<Ipv4Addr>>) -> crate::proxy::Pins {
    rules
        .iter()
        .map(|(host, addresses)| {
            (
                host.clone(),
                addresses.iter().map(ToString::to_string).collect(),
            )
        })
        .collect()
}

/// Reads saved rules; `None` when there is no usable file.
pub(super) fn load(file: &Path) -> Option<BTreeMap<String, Vec<Ipv4Addr>>> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut rules = BTreeMap::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // A blocked entry is written as `domain<TAB>`; `trim()` removes that
        // trailing tab, so check the raw line for its presence.
        let (domain, rest) = match line.split_once('\t') {
            Some(pair) => pair,
            None if raw.contains('\t') => (line, ""),
            None => continue,
        };
        let addresses: Vec<Ipv4Addr> = rest
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .filter_map(|value| value.parse().ok())
            .collect();
        // A blank address list is a deliberate blocked entry: the name must
        // answer no address instead of being forwarded upstream.
        if !domain.is_empty() && (rest.trim().is_empty() || !addresses.is_empty()) {
            rules.insert(domain.to_owned(), addresses);
        }
    }
    Some(rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_rules_round_trip() {
        let dir = std::env::temp_dir().join(format!("chai-rules-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut rules = BTreeMap::new();
        rules.insert(
            "accounts.google.com".to_owned(),
            vec![
                Ipv4Addr::new(31, 77, 51, 245),
                Ipv4Addr::new(45, 91, 138, 24),
            ],
        );
        save(&dir, &rules).expect("save");
        let loaded = load(&path(&dir)).expect("load");
        assert_eq!(loaded, rules);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_blocked_entry_round_trips_empty() {
        let dir = std::env::temp_dir().join(format!("chai-rules-blocked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut rules = BTreeMap::new();
        rules.insert("gemini.google.com".to_owned(), Vec::new());
        save(&dir, &rules).expect("save");
        let loaded = load(&path(&dir)).expect("load");
        assert_eq!(loaded, rules);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_lines_are_ignored() {
        let file = std::env::temp_dir().join(format!("chai-rules-bad-{}.tsv", std::process::id()));
        std::fs::write(
            &file,
            "# header\nbroken\nexample.com\tnot-an-ip\nblocked.example\t\n",
        )
        .expect("fixture");
        let loaded = load(&file).expect("load");
        assert!(!loaded.contains_key("example.com"));
        assert_eq!(loaded.get("blocked.example"), Some(&Vec::<Ipv4Addr>::new()));
        let _ = std::fs::remove_file(&file);
    }
}
