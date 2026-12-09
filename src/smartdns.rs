//! Public Smart DNS providers as routing candidates.
//!
//! A provider answers selected domains with the address of its own SNI relay,
//! so the request leaves from the provider's network instead of the home IP.
//! Providers are third-party and move without notice: every answer is compared
//! with a reference resolver and verified with a real TLS request before it is
//! used. Nothing is applied when no provider works.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::Config;
use crate::egress;

/// Providers that hand out their own relay addresses, in preference order.
const PROVIDERS: &[&str] = &[
    "153.80.200.170",  // Pereval (US)
    "143.20.64.192",   // GeoHide EU
    "5.175.161.40",    // GeoHide EU
    "192.255.159.240", // GeoHide US
    "107.175.76.134",  // GeoHide US
    "179.254.166.171", // Malw.link
    "95.216.204.218",  // Malw.link
    "193.233.112.88",  // GeoHide
    "212.109.195.93",  // Comss.one
    "48.102.213.179",  // Dagami
    "45.151.102.219",  // DNS-AI
    "217.144.190.216", // MagicDNS
];

/// Reference resolvers used to tell a substituted answer from a real one.
const REFERENCES: &[&str] = &["77.88.8.8", "1.1.1.1", "8.8.8.8"];

/// Verified relays kept per group.
const MAX_PER_DOMAIN: usize = 1;

/// How long a verified relay is trusted without probing again.
const VERIFIED_TTL: u64 = 1800;

/// How long a failed group waits before it is tried again.
const RETRY_AFTER: u64 = 900;

/// One cached group result.
#[derive(Clone, Default)]
struct Entry {
    verified: u64,
    tried: u64,
    addresses: Vec<Ipv4Addr>,
}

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
    let mut cache = load_cache();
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
                if let Some(addresses) =
                    resolve_domain(anchor, providers, checked, timeout, *group != "Accounts")
                {
                    record(found, group, addresses);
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
    save_cache(&cache);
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
fn anchors() -> Vec<(&'static str, &'static str)> {
    crate::web::GROUPS
        .iter()
        .filter(|group| crate::web::google_group(group.name))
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

/// Cached results live next to the other state.
fn cache_path() -> PathBuf {
    crate::config::data_dir().join("smart.dns")
}

/// Loads the cache; a missing or broken file is an empty cache.
fn load_cache() -> BTreeMap<String, Entry> {
    let Ok(text) = std::fs::read_to_string(cache_path()) else {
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
fn save_cache(cache: &BTreeMap<String, Entry>) {
    let path = cache_path();
    let Some(parent) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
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

/// Provider addresses: the config list when set, the built-in list otherwise.
fn providers(config: &Config) -> Vec<String> {
    if config.smart_dns_providers.is_empty() {
        PROVIDERS
            .iter()
            .map(|address| (*address).to_owned())
            .collect()
    } else {
        config.smart_dns_providers.clone()
    }
}

/// Finds verified relays for one domain.
fn resolve_domain(
    domain: &str,
    providers: &[String],
    checked: &Mutex<BTreeMap<Ipv4Addr, bool>>,
    timeout: u64,
    check_google: bool,
) -> Option<Vec<Ipv4Addr>> {
    let reference = reference_addresses(domain)?;
    let mut verified: Vec<Ipv4Addr> = Vec::new();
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
            if reference.contains(&address) || verified.contains(&address) {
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
                verified.push(address);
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

/// Google's own address space. An answer inside it is a direct Google edge,
/// not a provider relay, even when it differs from the reference answer.
fn google_range(address: Ipv4Addr) -> bool {
    const RANGES: &[([u8; 4], u8)] = &[
        ([8, 8, 4, 0], 24),
        ([8, 8, 8, 0], 24),
        ([8, 34, 208, 0], 20),
        ([34, 64, 0, 0], 10),
        ([34, 128, 0, 0], 10),
        ([35, 184, 0, 0], 13),
        ([35, 192, 0, 0], 14),
        ([35, 200, 0, 0], 13),
        ([35, 208, 0, 0], 12),
        ([35, 224, 0, 0], 12),
        ([35, 240, 0, 0], 13),
        ([64, 233, 160, 0], 19),
        ([66, 102, 0, 0], 20),
        ([66, 249, 64, 0], 19),
        ([72, 14, 192, 0], 18),
        ([74, 125, 0, 0], 16),
        ([104, 154, 0, 0], 15),
        ([104, 196, 0, 0], 14),
        ([108, 177, 0, 0], 17),
        ([130, 211, 0, 0], 22),
        ([142, 250, 0, 0], 15),
        ([142, 251, 0, 0], 16),
        ([146, 148, 0, 0], 17),
        ([162, 216, 148, 0], 22),
        ([172, 217, 0, 0], 16),
        ([172, 253, 0, 0], 16),
        ([173, 194, 0, 0], 16),
        ([207, 126, 144, 0], 20),
        ([209, 85, 128, 0], 17),
        ([216, 58, 192, 0], 19),
        ([216, 239, 32, 0], 19),
    ];
    RANGES.iter().any(|(network, bits)| {
        let mask = u32::MAX << (32 - u32::from(*bits));
        u32::from(address) & mask == u32::from(Ipv4Addr::from(*network)) & mask
    })
}

/// True when a provider relay is not blocked by Google. Probed once per
/// address; a relay that does not serve Gemini stays `Unknown`, not blocked.
fn google_ok(address: Ipv4Addr, checked: &Mutex<BTreeMap<Ipv4Addr, bool>>, timeout: u64) -> bool {
    if let Ok(all) = checked.lock()
        && let Some(known) = all.get(&address)
    {
        return *known;
    }
    let ok = crate::google::health(&address.to_string(), timeout.min(8))
        != crate::google::Health::Blocked;
    if let Ok(mut all) = checked.lock() {
        all.insert(address, ok);
    }
    ok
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
        Some(addresses) => Some(crate::checks::Check {
            name: "smart dns".to_owned(),
            ok: true,
            detail: format!(
                "gemini.google.com via {} provider relay{}",
                addresses.len(),
                if addresses.len() == 1 { "" } else { "s" }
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
