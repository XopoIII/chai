//! Public Smart DNS providers as routing candidates.
//!
//! A provider answers selected domains with the address of its own SNI relay,
//! so the request leaves from the provider's network instead of the home IP.
//! Providers are third-party and move without notice: every answer is compared
//! with a reference resolver and verified with a real TLS request before it is
//! used. Nothing is applied when no provider works.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::Config;
use crate::egress;

/// Providers that hand out their own relay addresses, in preference order.
///
/// The first value is the name shown by `chai relay scan` and `chai doctor`;
/// the second is the public DNS server that answers with the provider relay.
const PROVIDERS: &[(&str, &str)] = &[
    ("Pereval (US)", "153.80.200.170"),
    ("GeoHide EU", "143.20.64.192"),
    ("GeoHide EU", "5.175.161.40"),
    ("GeoHide US", "192.255.159.240"),
    ("GeoHide US", "107.175.76.134"),
    ("Malw.link", "179.254.166.171"),
    ("Malw.link", "95.216.204.218"),
    ("GeoHide", "193.233.112.88"),
    ("Comss.one", "212.109.195.93"),
    ("Dagami", "48.102.213.179"),
    ("DNS-AI", "45.151.102.219"),
    ("MagicDNS", "217.144.190.216"),
];

/// Reference resolvers used to tell a substituted answer from a real one.
const REFERENCES: &[&str] = &["77.88.8.8", "1.1.1.1", "8.8.8.8"];

/// Verified relays kept per group.
const MAX_PER_DOMAIN: usize = 1;

/// How long a verified relay is trusted without probing again.
const VERIFIED_TTL: u64 = 1800;

/// How long a failed group waits before it is tried again.
const RETRY_AFTER: u64 = 900;

mod cache;
mod google;

use google::{google_ok, google_range};

/// Resolves each Google group through the providers.
///
/// Only the group anchor is asked; the per-domain TLS probes that the plan
/// already performs decide which domains the relay serves. Results are cached
/// for half an hour, and a failed group is not retried for fifteen minutes, so
/// a normal plan makes no Smart DNS queries at all.
pub(crate) fn resolve(config: &Config, timeout: u64) -> BTreeMap<String, Vec<Ipv4Addr>> {
    if !config.smart_dns {
        return BTreeMap::new();
    }
    let providers = providers(config);
    let now = now();
    let mut cache = cache::load();
    let mut result = BTreeMap::new();
    let mut work: Vec<(&'static str, &'static str)> = Vec::new();
    for (group, anchor) in anchors() {
        match cache.get(group) {
            Some(entry) if now.saturating_sub(entry.verified) < VERIFIED_TTL => {
                if entry.addresses.is_empty() {
                    work.push((group, anchor));
                } else if egress::probe(&entry.addresses[0].to_string(), anchor, timeout.min(8)).ok
                {
                    result.insert(group.to_owned(), entry.addresses.clone());
                } else if now.saturating_sub(entry.tried) >= RETRY_AFTER {
                    work.push((group, anchor));
                }
            }
            Some(entry) if now.saturating_sub(entry.tried) < RETRY_AFTER => {
                if !entry.addresses.is_empty() {
                    result.insert(group.to_owned(), entry.addresses.clone());
                }
            }
            _ => work.push((group, anchor)),
        }
    }
    if work.is_empty() {
        return result;
    }
    let found: Mutex<BTreeMap<String, Vec<Ipv4Addr>>> = Mutex::new(BTreeMap::new());
    let checked: Mutex<BTreeMap<Ipv4Addr, bool>> = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for (group, anchor) in &work {
            let found = &found;
            let checked = &checked;
            let providers = &providers;
            scope.spawn(move || {
                // Google answers are checked against the Google sign-in host so
                // a provider cannot hand out a relay that only spoofs one name.
                let google = crate::web::google_group(group) && *group != "Accounts";
                if let Some(relays) = resolve_domain(anchor, providers, checked, timeout, google) {
                    record(
                        found,
                        group,
                        relays.into_iter().map(|(address, _)| address).collect(),
                    );
                }
            });
        }
    });
    let found = found.into_inner().unwrap_or_default();
    for (group, _anchor) in &work {
        let entry = cache.entry((*group).to_owned()).or_default();
        entry.tried = now;
        if let Some(addresses) = found.get(*group) {
            entry.verified = now;
            entry.addresses.clone_from(addresses);
            result.insert((*group).to_owned(), addresses.clone());
        } else if !entry.addresses.is_empty() {
            result.insert((*group).to_owned(), entry.addresses.clone());
        }
    }
    cache::save(&cache);
    result
}

/// The verified provider relay that serves `host`, when Smart DNS found one.
///
/// Only groups that name `host` are asked. [`resolve`] caches the answer for
/// half an hour, so a healthy plan turns this into a cache read; the network
/// work happens only when the providers have to be asked again.
pub(crate) fn relay_for(config: &Config, host: &str, timeout: u64) -> Option<Ipv4Addr> {
    if !config.smart_dns {
        return None;
    }
    let group = crate::web::GROUPS.iter().find(|group| {
        group.anchor.eq_ignore_ascii_case(host)
            || group
                .domains
                .iter()
                .any(|domain| domain.eq_ignore_ascii_case(host))
    })?;
    resolve(config, timeout)
        .get(group.name)
        .and_then(|addresses| addresses.first().copied())
}

/// Group name and the host used to validate a provider for it.
///
/// Providers answer every surface chai routes, not only Google; the relay is
/// verified with a real TLS request before it is used, so a provider that does
/// not serve a name (or returns a dead address) is skipped.
fn anchors() -> Vec<(&'static str, &'static str)> {
    crate::web::GROUPS
        .iter()
        .map(|group| (group.name, group.anchor))
        .collect()
}

/// Stores one group's verified relays, ignoring a poisoned lock.
fn record(found: &Mutex<BTreeMap<String, Vec<Ipv4Addr>>>, group: &str, addresses: Vec<Ipv4Addr>) {
    if let Ok(mut all) = found.lock() {
        all.insert(group.to_owned(), addresses);
    }
}

/// Seconds since the Unix epoch, or zero when the clock is before it.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

/// Provider addresses: the config list when set, the built-in list otherwise.
fn providers(config: &Config) -> Vec<String> {
    if config.smart_dns_providers.is_empty() {
        PROVIDERS
            .iter()
            .map(|(_, address)| (*address).to_owned())
            .collect()
    } else {
        config.smart_dns_providers.clone()
    }
}

/// Human name of a provider by its DNS address; config-only servers are `custom`.
fn provider_name(address: &str) -> &'static str {
    PROVIDERS
        .iter()
        .find(|(_, known)| *known == address)
        .map_or("custom", |(name, _)| *name)
}

/// One verified relay found by [`scan`].
#[derive(Debug, Clone)]
pub(crate) struct ScanResult {
    pub(crate) group: &'static str,
    pub(crate) provider: &'static str,
    pub(crate) address: Ipv4Addr,
}

/// Asks every provider for every routed surface, without the cache.
///
/// `chai relay scan` uses this: the installer and the service keep their usual
/// cache, but an explicit scan must show the addresses that answer right now.
pub(crate) fn scan(config: &Config, timeout: u64) -> Vec<ScanResult> {
    let providers = providers(config);
    let checked = Mutex::new(BTreeMap::new());
    let found: Mutex<Vec<ScanResult>> = Mutex::new(Vec::new());
    let cached = cache::load();
    std::thread::scope(|scope| {
        for (group, anchor) in anchors() {
            let found = &found;
            let checked = &checked;
            let providers = &providers;
            let previous = cached
                .get(group)
                .map_or_default(|entry| entry.addresses.clone());
            scope.spawn(move || {
                let google = crate::web::google_group(group) && group != "Accounts";
                let mut relays =
                    resolve_domain(anchor, providers, checked, timeout, google).unwrap_or_default();
                // A provider can stop answering for a group while its last
                // address still works; re-check the cache before dropping it.
                recheck_cached(&mut relays, previous, anchor, timeout);
                if !relays.is_empty() {
                    record_scan(found, group, relays);
                }
            });
        }
    });
    let mut results = found.into_inner().unwrap_or_default();
    results.sort_by_key(|result| (result.group, result.address));
    results
}

/// Re-verifies relays remembered from an earlier provider answer.
fn recheck_cached(
    relays: &mut Vec<(Ipv4Addr, &'static str)>,
    previous: Vec<Ipv4Addr>,
    anchor: &str,
    timeout: u64,
) {
    for address in previous {
        if relays.iter().any(|(known, _)| *known == address) {
            continue;
        }
        if egress::probe(&address.to_string(), anchor, timeout.min(8)).ok {
            relays.push((address, "cached answer"));
        }
    }
}

/// Adds one group's scan result to the shared list, ignoring a poisoned lock.
fn record_scan(
    found: &Mutex<Vec<ScanResult>>,
    group: &'static str,
    relays: Vec<(Ipv4Addr, &'static str)>,
) {
    let Ok(mut all) = found.lock() else {
        return;
    };
    for (address, provider) in relays {
        all.push(ScanResult {
            group,
            provider,
            address,
        });
    }
}

/// Finds verified relays for one domain.
fn resolve_domain(
    domain: &str,
    providers: &[String],
    checked: &Mutex<BTreeMap<Ipv4Addr, bool>>,
    timeout: u64,
    check_google: bool,
) -> Option<Vec<(Ipv4Addr, &'static str)>> {
    let reference = reference_addresses(domain)?;
    let mut verified: Vec<(Ipv4Addr, &'static str)> = Vec::new();
    for provider in providers {
        let Ok(server) = provider.parse::<Ipv4Addr>() else {
            continue;
        };
        let Some(answer) =
            crate::dns::resolve_via_timeout(SocketAddr::from((server, 53)), domain, 1)
        else {
            continue;
        };
        for address in answer {
            if reference.contains(&address) || verified.iter().any(|(known, _)| *known == address) {
                continue;
            }
            if !usable(address) || google_range(address) {
                continue;
            }
            if check_google && !google_ok(address, checked, timeout) {
                continue;
            }
            if egress::probe(&address.to_string(), domain, timeout.min(8)).ok {
                if std::env::var_os("CHAI_DEBUG").is_some() {
                    eprintln!("smart dns: {domain} via {provider} -> {address}");
                }
                verified.push((address, provider_name(provider)));
            }
            if verified.len() >= MAX_PER_DOMAIN {
                return Some(verified);
            }
        }
    }
    (!verified.is_empty()).then_some(verified)
}

/// Real answers from independent resolvers; `None` when none answered.
fn reference_addresses(domain: &str) -> Option<BTreeSet<Ipv4Addr>> {
    let mut addresses = BTreeSet::new();
    for reference in REFERENCES {
        let Ok(server) = reference.parse::<Ipv4Addr>() else {
            continue;
        };
        if let Some(answer) =
            crate::dns::resolve_via_timeout(SocketAddr::from((server, 53)), domain, 1)
        {
            addresses.extend(answer.into_iter().filter(|address| usable(*address)));
        }
    }
    (!addresses.is_empty()).then_some(addresses)
}

/// Addresses a browser can connect to.
fn usable(address: Ipv4Addr) -> bool {
    !address.is_private()
        && !address.is_loopback()
        && !address.is_link_local()
        && !address.is_multicast()
        && !address.is_unspecified()
        && !address.is_broadcast()
}

/// `chai doctor` row: how many provider relays answer right now.
pub(crate) fn doctor_check(config: &Config, timeout: u64) -> Option<crate::checks::Check> {
    if !config.smart_dns {
        return Some(crate::checks::Check {
            name: "smart dns".to_owned(),
            ok: true,
            detail: "off".to_owned(),
        });
    }
    let providers = providers(config);
    let checked = Mutex::new(BTreeMap::new());
    match resolve_domain(
        "gemini.google.com",
        &providers,
        &checked,
        timeout.min(5),
        true,
    ) {
        Some(relays) => Some(crate::checks::Check {
            name: "smart dns".to_owned(),
            ok: true,
            detail: format!(
                "gemini.google.com via {} relay{}",
                relays
                    .first()
                    .map_or("a provider", |(_, provider)| provider),
                if relays.len() == 1 { "" } else { "s" }
            ),
        }),
        None => Some(crate::checks::Check {
            name: "smart dns".to_owned(),
            ok: true,
            detail: "no provider relay answered; the relay path is used".to_owned(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_and_zero_addresses_are_rejected() {
        assert!(usable(Ipv4Addr::new(45, 131, 64, 204)));
        assert!(!usable(Ipv4Addr::UNSPECIFIED));
        assert!(!usable(Ipv4Addr::LOCALHOST));
        assert!(!usable(Ipv4Addr::new(10, 0, 0, 1)));
        assert!(!usable(Ipv4Addr::new(192, 168, 1, 1)));
        assert!(!usable(Ipv4Addr::new(169, 254, 1, 1)));
    }

    #[test]
    fn google_ranges_are_not_mistaken_for_relays() {
        assert!(google_range(Ipv4Addr::new(142, 250, 1, 1)));
        assert!(google_range(Ipv4Addr::new(172, 217, 0, 1)));
        assert!(google_range(Ipv4Addr::new(216, 58, 220, 1)));
        assert!(!google_range(Ipv4Addr::new(212, 109, 195, 93)));
        assert!(!google_range(Ipv4Addr::new(48, 102, 213, 179)));
        assert!(!google_range(Ipv4Addr::new(193, 233, 112, 88)));
    }

    #[test]
    fn every_browser_group_is_asked() {
        let anchors = anchors();
        assert_eq!(anchors.len(), crate::web::GROUPS.len());
        for (name, _) in &anchors {
            assert!(crate::web::GROUPS.iter().any(|group| group.name == *name));
        }
        assert!(anchors.iter().any(|(name, _)| *name == "ChatGPT"));
        assert!(anchors.iter().any(|(name, _)| *name == "Copilot"));
    }

    #[test]
    fn config_providers_override_the_built_in_list() {
        let mut config = Config {
            smart_dns_providers: vec!["1.1.1.1".to_owned()],
            ..Config::default()
        };
        assert_eq!(providers(&config), vec!["1.1.1.1".to_owned()]);
        config.smart_dns_providers.clear();
        assert_eq!(providers(&config).len(), PROVIDERS.len());
    }

    #[test]
    fn provider_names_come_from_the_built_in_list() {
        assert_eq!(provider_name("153.80.200.170"), "Pereval (US)");
        assert_eq!(provider_name("212.109.195.93"), "Comss.one");
        assert_eq!(provider_name("203.0.113.7"), "custom");
    }

    #[test]
    fn relay_lookup_skips_unknown_hosts_and_disabled_smart_dns() {
        let mut config = Config {
            smart_dns: false,
            ..Config::default()
        };
        assert!(relay_for(&config, "daily-cloudcode-pa.googleapis.com", 1).is_none());
        config.smart_dns = true;
        assert!(relay_for(&config, "example.com", 1).is_none());
    }
}
