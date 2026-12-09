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

use crate::config::Config;
use crate::egress;

/// Providers that hand out their own relay addresses, in preference order.
const PROVIDERS: &[&str] = &[
    "193.233.112.88",  // GeoHide
    "212.109.195.93",  // Comss.one
    "48.102.213.179",  // Dagami
    "45.151.102.219",  // DNS-AI
    "217.144.190.216", // MagicDNS
    "153.80.200.170",  // Pereval
    "37.230.192.51",   // GeoHide
    "83.220.169.155",  // Comss.one
    "194.87.196.13",   // DNS-AI
    "109.120.187.249", // MagicDNS
];

/// Reference resolvers used to tell a substituted answer from a real one.
const REFERENCES: &[&str] = &["77.88.8.8", "1.1.1.1", "8.8.8.8"];

/// Domains resolved at the same time.
const THREADS: usize = 6;

/// Verified relays kept per domain.
const MAX_PER_DOMAIN: usize = 2;

/// Resolves every Google surface through the providers.
///
/// Returns only addresses that differ from the reference answer and pass a
/// real TLS request for that host. An empty map means Smart DNS is off or no
/// provider worked; the caller keeps the relay path in that case.
pub(crate) fn resolve(config: &Config, timeout: u64) -> BTreeMap<String, Vec<Ipv4Addr>> {
    if !config.smart_dns {
        return BTreeMap::new();
    }
    let providers = providers(config);
    let mut domains: Vec<&str> = Vec::new();
    for group in crate::web::GROUPS
        .iter()
        .filter(|group| crate::web::google_group(group.name))
    {
        for domain in group.domains {
            if !domains.contains(domain) {
                domains.push(domain);
            }
        }
    }
    let found: Mutex<BTreeMap<String, Vec<Ipv4Addr>>> = Mutex::new(BTreeMap::new());
    let checked: Mutex<BTreeMap<Ipv4Addr, bool>> = Mutex::new(BTreeMap::new());
    let chunk = domains.len().div_ceil(THREADS).max(1);
    std::thread::scope(|scope| {
        for slice in domains.chunks(chunk) {
            let found = &found;
            let checked = &checked;
            let providers = &providers;
            scope.spawn(move || {
                resolve_slice(slice, providers, checked, found, timeout);
            });
        }
    });
    found.into_inner().unwrap_or_default()
}

/// Resolves one chunk of domains, keeping the nesting out of the spawn closure.
fn resolve_slice(
    slice: &[&str],
    providers: &[String],
    checked: &Mutex<BTreeMap<Ipv4Addr, bool>>,
    found: &Mutex<BTreeMap<String, Vec<Ipv4Addr>>>,
    timeout: u64,
) {
    for domain in slice {
        if let Some(addresses) = resolve_domain(domain, providers, checked, timeout) {
            record(found, domain, addresses);
        }
    }
}

/// Stores one domain's verified relays, ignoring a poisoned lock.
fn record(found: &Mutex<BTreeMap<String, Vec<Ipv4Addr>>>, domain: &str, addresses: Vec<Ipv4Addr>) {
    if let Ok(mut all) = found.lock() {
        all.insert(domain.to_owned(), addresses);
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
) -> Option<Vec<Ipv4Addr>> {
    let reference = reference_addresses(domain)?;
    let mut verified: Vec<Ipv4Addr> = Vec::new();
    for provider in providers {
        let Ok(server) = provider.parse::<Ipv4Addr>() else {
            continue;
        };
        let Some(answer) =
            crate::dns::resolve_via_timeout(SocketAddr::from((server, 53)), domain, 2)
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
            if !google_ok(address, checked, timeout) {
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
            crate::dns::resolve_via_timeout(SocketAddr::from((server, 53)), domain, 2)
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
    match resolve_domain("gemini.google.com", &providers, &checked, timeout.min(5)) {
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
}
