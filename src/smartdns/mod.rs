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

/// Reference resolvers used to tell a substituted answer from a real one.
const REFERENCES: &[&str] = &["77.88.8.8", "1.1.1.1", "8.8.8.8"];

/// Verified relays kept per group.
const MAX_PER_DOMAIN: usize = 1;

/// How long a verified relay is trusted without probing again.
const VERIFIED_TTL: u64 = 1800;

/// How long a failed group waits before it is tried again.
const RETRY_AFTER: u64 = 900;

type WorkItem = (usize, &'static str, &'static str);
type WorkList = Mutex<Vec<WorkItem>>;
type ProviderAnswer = (usize, Ipv4Addr, &'static str);
type AnswerList = Mutex<Vec<ProviderAnswer>>;

mod cache;
mod doh;
mod google;
mod report;

pub(crate) use report::{doctor_check, provider_summary};

use google::{google_ok, google_range};

/// Resolves each Google group through the providers.
///
/// Only the group anchor is asked; the per-domain TLS probes that the plan
/// already performs decide which domains the relay serves. Results are cached
/// for half an hour, and a failed group is not retried for fifteen minutes, so
/// a normal plan makes no Smart DNS queries at all.
pub(crate) fn resolve(config: &Config, timeout: u64) -> BTreeMap<String, Vec<Ipv4Addr>> {
    if !active(config) {
        return BTreeMap::new();
    }
    let providers = providers(config);
    let now = now();
    let mut cache = cache::load();
    let result: Mutex<BTreeMap<String, Vec<Ipv4Addr>>> = Mutex::new(BTreeMap::new());
    let work: WorkList = Mutex::new(Vec::new());
    let anchors = anchors();
    // Validate every cached relay in parallel; a slow cached relay must not
    // make one plan wait for all groups one after another.
    std::thread::scope(|scope| {
        for (index, (group, anchor)) in anchors.iter().enumerate() {
            let group = *group;
            let anchor = *anchor;
            let result = &result;
            let work = &work;
            let cache = &cache;
            scope.spawn(move || match cache.get(group) {
                Some(entry) if now.saturating_sub(entry.verified) < VERIFIED_TTL => {
                    if entry.addresses.is_empty() {
                        push_work(work, index, group, anchor);
                    } else if egress::probe(&entry.addresses[0].to_string(), anchor, timeout.min(8))
                        .ok
                    {
                        insert_result(result, group, entry.addresses.clone());
                    } else if now.saturating_sub(entry.tried) >= RETRY_AFTER {
                        push_work(work, index, group, anchor);
                    }
                }
                Some(entry) if now.saturating_sub(entry.tried) < RETRY_AFTER => {
                    if !entry.addresses.is_empty() {
                        insert_result(result, group, entry.addresses.clone());
                    }
                }
                _ => push_work(work, index, group, anchor),
            });
        }
    });
    let mut result = result.into_inner().unwrap_or_default();
    let mut work = work.into_inner().unwrap_or_default();
    work.sort_by_key(|(index, _, _)| *index);
    if work.is_empty() {
        return result;
    }
    let found: Mutex<BTreeMap<String, Vec<Ipv4Addr>>> = Mutex::new(BTreeMap::new());
    let checked: Mutex<BTreeMap<Ipv4Addr, bool>> = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for (_, group, anchor) in &work {
            let found = &found;
            let checked = &checked;
            let providers = &providers;
            let doh = doh_enabled(config);
            scope.spawn(move || {
                // Google answers are checked against the Google sign-in host so
                // a provider cannot hand out a relay that only spoofs one name.
                let google = crate::web::google_group(group) && *group != "Accounts";
                if let Some(relays) =
                    resolve_domain(anchor, providers, checked, timeout, google, doh)
                {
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
    for (_, group, _) in &work {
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
    for addresses in result.values_mut() {
        crate::deny::filter_answers(addresses);
    }
    result.retain(|_, addresses| !addresses.is_empty());
    result
}

/// Adds one group to the provider work list, ignoring a poisoned lock.
fn push_work(work: &WorkList, index: usize, group: &'static str, anchor: &'static str) {
    if let Ok(mut all) = work.lock() {
        all.push((index, group, anchor));
    }
}

/// Stores one cached group result, ignoring a poisoned lock.
fn insert_result(
    result: &Mutex<BTreeMap<String, Vec<Ipv4Addr>>>,
    group: &str,
    addresses: Vec<Ipv4Addr>,
) {
    if let Ok(mut all) = result.lock() {
        all.insert(group.to_owned(), addresses);
    }
}

/// True when providers may be asked now: always with `smart_dns`, or as a
/// fallback while a relay is set aside after a region refusal.
fn active(config: &Config) -> bool {
    active_with(config, !crate::quarantine::aside().is_empty())
}

fn active_with(config: &Config, quarantined: bool) -> bool {
    config.smart_dns || (config.smart_dns_fallback && quarantined)
}

/// The verified provider relay that serves `host`, when Smart DNS found one.
///
/// Only groups that name `host` are asked. [`resolve`] caches the answer for
/// half an hour, so a healthy plan turns this into a cache read; the network
/// work happens only when the providers have to be asked again.
pub(crate) fn relay_for(config: &Config, host: &str, timeout: u64) -> Option<Ipv4Addr> {
    if !active(config) {
        return None;
    }
    let group = crate::web::GROUPS.iter().find(|group| {
        group.anchor.eq_ignore_ascii_case(host)
            || group
                .domains
                .iter()
                .any(|domain| domain.eq_ignore_ascii_case(host))
    })?;
    if !group.smart {
        return None;
    }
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
        .filter(|group| group.smart)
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

/// Public provider addresses for the routing plan and the optional TUN bypass.
#[cfg(any(windows, test))]
pub(crate) fn provider_addresses(config: &Config) -> Vec<String> {
    providers(config)
}

/// Provider addresses that also bootstrap their `DoH` endpoints.
#[cfg(any(windows, test))]
pub(crate) fn doh_bootstraps() -> Vec<String> {
    doh::bootstraps()
}

/// Provider addresses: the config list when set, the shipped and cached list otherwise.
pub(super) fn providers(config: &Config) -> Vec<String> {
    if config.smart_dns_providers.is_empty() {
        crate::providerlist::addresses()
    } else {
        config.smart_dns_providers.clone()
    }
}

/// Human name of a provider by its DNS address; list-only servers are `custom`.
fn provider_name(address: &str) -> &'static str {
    crate::providerlist::builtin_name(address)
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
            let doh = doh_enabled(config);
            let previous = cached
                .get(group)
                .map_or_default(|entry| entry.addresses.clone());
            scope.spawn(move || {
                let google = crate::web::google_group(group) && group != "Accounts";
                let mut relays = resolve_domain(anchor, providers, checked, timeout, google, doh)
                    .unwrap_or_default();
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
///
/// Providers are asked concurrently, and the first provider in list order
/// with a verified answer wins, so one filtered provider costs its own
/// timeout instead of delaying every provider after it.
pub(super) fn resolve_domain(
    domain: &str,
    providers: &[String],
    checked: &Mutex<BTreeMap<Ipv4Addr, bool>>,
    timeout: u64,
    check_google: bool,
    doh: bool,
) -> Option<Vec<(Ipv4Addr, &'static str)>> {
    let reference = reference_addresses(domain)?;
    let found: AnswerList = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for (index, provider) in providers.iter().enumerate() {
            let found = &found;
            let reference = &reference;
            scope.spawn(move || {
                let answer = query_provider(
                    provider,
                    domain,
                    reference,
                    checked,
                    timeout,
                    check_google,
                    doh,
                );
                if let Some((address, name)) = answer
                    && let Ok(mut all) = found.lock()
                {
                    all.push((index, address, name));
                }
            });
        }
    });
    let mut all = found.into_inner().unwrap_or_default();
    all.sort_by_key(|(index, _, _)| *index);
    let mut verified: Vec<(Ipv4Addr, &'static str)> = Vec::new();
    for (_, address, provider) in all {
        if verified.iter().any(|(known, _)| *known == address) {
            continue;
        }
        verified.push((address, provider));
        if verified.len() >= MAX_PER_DOMAIN {
            break;
        }
    }
    (!verified.is_empty()).then_some(verified)
}

/// Asks one provider and returns its first verified relay.
fn query_provider(
    provider: &str,
    domain: &str,
    reference: &BTreeSet<Ipv4Addr>,
    checked: &Mutex<BTreeMap<Ipv4Addr, bool>>,
    timeout: u64,
    check_google: bool,
    doh: bool,
) -> Option<(Ipv4Addr, &'static str)> {
    let server = provider.parse::<Ipv4Addr>().ok()?;
    // Plain DNS first: it is one datagram and answers instantly where the
    // network allows it. A filtered network silently drops it, so an empty
    // or missing answer falls through to the provider's DoH endpoint.
    let answer = crate::dns::resolve_via_timeout(SocketAddr::from((server, 53)), domain, 1)
        .filter(|answer| !answer.is_empty())
        .or_else(|| {
            doh.then(|| doh::query(provider, domain, timeout.min(8)))
                .flatten()
        })?;
    for address in answer {
        if reference.contains(&address) || !usable(address) || google_range(address) {
            continue;
        }
        if check_google && !google_ok(address, checked, timeout) {
            continue;
        }
        if egress::probe(&address.to_string(), domain, timeout.min(8)).ok {
            if std::env::var_os("CHAI_DEBUG").is_some() {
                eprintln!("smart dns: {domain} via {provider} -> {address}");
            }
            return Some((address, provider_name(provider)));
        }
    }
    None
}

/// True when a provider may be asked over HTTPS: the config allows it and curl
/// is present. Without curl the plain-DNS path is the only one.
fn doh_enabled(config: &Config) -> bool {
    config.smart_dns_doh && crate::provider::has_cmd("curl")
}

/// Real answers from independent resolvers; `None` when none answered.
fn reference_addresses(domain: &str) -> Option<BTreeSet<Ipv4Addr>> {
    let answers = Mutex::new(BTreeSet::new());
    std::thread::scope(|scope| {
        for reference in REFERENCES {
            let answers = &answers;
            scope.spawn(move || {
                let Ok(server) = reference.parse::<Ipv4Addr>() else {
                    return;
                };
                let Some(answer) =
                    crate::dns::resolve_via_timeout(SocketAddr::from((server, 53)), domain, 1)
                else {
                    return;
                };
                let usable: Vec<Ipv4Addr> = answer
                    .into_iter()
                    .filter(|address| usable(*address))
                    .collect();
                if let Ok(mut all) = answers.lock() {
                    all.extend(usable);
                }
            });
        }
    });
    let addresses = answers.into_inner().unwrap_or_default();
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

#[cfg(test)]
#[path = "../smartdns_tests.rs"]
mod tests;
