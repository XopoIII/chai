//! Relay addresses that are known to refuse by region.
//!
//! A relay can pass every TLS check and still be useless: Google answers from
//! its exit address with `400 User location is not supported`, because the API
//! does not serve the country it leaves from. [`crate::quarantine`] learns that
//! after the fact; this list is what is known before the first attempt, so a
//! candidate that is very likely to be refused never wins on latency alone.
//!
//! The list is a hint, not a law. An address named with `relay =` in the config
//! is always tried, because an explicit choice belongs to the user. Candidates
//! from a shared list, a catalog or a Smart DNS answer are filtered.
//!
//! The built-in set follows public reports; a published catalog extends it with
//! `deny =` lines, so the list can move without a release.

use std::net::Ipv4Addr;
use std::path::PathBuf;

use crate::config::Config;

/// Addresses observed to answer `User location is not supported` from a region
/// the API does not serve. RTT is not a quality signal here: a relay next door
/// is often the fastest and the least useful.
pub(crate) const BUILTIN: &[&str] = &[
    "31.31.207.68",
    "152.228.98.30",
    "159.194.200.33",
    "193.233.112.67",
    "193.233.112.68",
    "193.233.112.88",
];

/// Header of the cached list written from a catalog.
const HEADER: &str = "# chipai denied v1";

/// The whole list: the built-in addresses followed by the cached ones.
pub(crate) fn all() -> Vec<String> {
    let mut list: Vec<String> = BUILTIN
        .iter()
        .map(|address| (*address).to_owned())
        .collect();
    for address in cached() {
        if !list.contains(&address) {
            list.push(address);
        }
    }
    list
}

/// Drops candidates that are known to be refused, except the ones the user
/// named explicitly.
pub(crate) fn filter(config: &Config, candidates: Vec<String>) -> Vec<String> {
    let denied = all();
    candidates
        .into_iter()
        .filter(|address| {
            config.relays.iter().any(|explicit| explicit == address)
                || !denied.iter().any(|known| known == address)
        })
        .collect()
}

/// Removes known-refused addresses from a provider answer.
///
/// A provider answer is never an explicit choice of an address: the user chose
/// the provider, and the provider chose this exit. When every answer is refused
/// the group is left empty and the configured relays carry it.
pub(crate) fn filter_answers(addresses: &mut Vec<Ipv4Addr>) {
    let denied: Vec<Ipv4Addr> = all()
        .iter()
        .filter_map(|address| address.parse::<Ipv4Addr>().ok())
        .collect();
    addresses.retain(|address| !denied.contains(address));
}

/// How many configured relays are on the list, for the doctor row.
pub(crate) fn configured(config: &Config) -> Vec<String> {
    let denied = all();
    config
        .relays
        .iter()
        .filter(|address| denied.iter().any(|known| known == *address))
        .cloned()
        .collect()
}

/// Loads the cached list; a missing or broken file is empty state.
fn cached() -> Vec<String> {
    std::fs::read_to_string(cache_path()).map_or_else(
        |_| Vec::new(),
        |text| {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .filter_map(crate::relaylist::parse_relay)
                .collect()
        },
    )
}

/// The cache written by [`store`] from a catalog.
fn cache_path() -> PathBuf {
    crate::config::data_dir().join("denied.list")
}

/// Writes the cached list into a state directory, atomically.
pub(crate) fn store_in(dir: &std::path::Path, addresses: &[String]) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let mut text = String::from(HEADER);
    text.push('\n');
    for address in addresses {
        text.push_str(address);
        text.push('\n');
    }
    let path = dir.join("denied.list");
    let temporary = path.with_extension("denied.tmp");
    std::fs::write(&temporary, text)
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, &path)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_with(relays: &[&str]) -> Config {
        Config {
            relays: relays.iter().map(|relay| (*relay).to_owned()).collect(),
            ..Config::default()
        }
    }

    #[test]
    fn a_known_address_is_dropped_from_a_candidate_list() {
        let config = config_with(&[]);
        let filtered = filter(
            &config,
            vec![BUILTIN[0].to_owned(), "45.91.138.24".to_owned()],
        );
        assert_eq!(filtered, vec!["45.91.138.24".to_owned()]);
    }

    #[test]
    fn an_explicit_choice_survives_the_filter() {
        let config = config_with(&[BUILTIN[0]]);
        let filtered = filter(&config, vec![BUILTIN[0].to_owned()]);
        assert_eq!(filtered, vec![BUILTIN[0].to_owned()]);
    }

    #[test]
    fn a_provider_answer_is_filtered_by_address() {
        let mut answers = vec![
            BUILTIN[1]
                .parse::<Ipv4Addr>()
                .unwrap_or(Ipv4Addr::UNSPECIFIED),
            Ipv4Addr::new(45, 91, 138, 24),
        ];
        filter_answers(&mut answers);
        assert_eq!(answers, vec![Ipv4Addr::new(45, 91, 138, 24)]);
    }

    #[test]
    fn a_configured_known_address_is_reported() {
        let config = config_with(&[BUILTIN[2], "45.91.138.24"]);
        assert_eq!(configured(&config), vec![BUILTIN[2].to_owned()]);
    }
}
