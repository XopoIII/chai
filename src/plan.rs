//! Browser routing plan: which relay serves each domain.
//!
//! Every domain is verified through a relay with a real TLS request before it
//! enters a DNS answer. A domain the relay cannot serve is left direct, and all
//! healthy relays are kept so a client can fail over without waiting for the
//! next plan.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::sync::Mutex;

use crate::egress;
use crate::ui::Style;
use crate::web;

/// Upper bound on the addresses written into one DNS answer.
const MAX_ADDRESSES: usize = 4;

/// Domains are probed faster than relays: a plan must stay short.
const DOMAIN_TIMEOUT: u64 = 8;

/// Domains probed at the same time.
const PROBE_THREADS: usize = 12;

/// A transient failure is retried once before a domain is left direct.
const RETRY_PAUSE: std::time::Duration = std::time::Duration::from_millis(400);

/// Health of one browser surface.
#[derive(Debug)]
pub(crate) struct GroupStatus {
    pub(crate) name: &'static str,
    pub(crate) anchor: &'static str,
    pub(crate) domains: &'static [&'static str],
    /// The fastest relay that serves the anchor, for the panel.
    pub(crate) address: Option<Ipv4Addr>,
    /// Every relay that serves the anchor, ordered by latency.
    pub(crate) relays: Vec<Ipv4Addr>,
    pub(crate) latency_ms: u128,
    pub(crate) error: Option<String>,
    pub(crate) usable: usize,
}

/// Everything the browser path needs: per-group health and the DNS rules.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub(crate) statuses: Vec<GroupStatus>,
    pub(crate) rules: BTreeMap<String, Vec<Ipv4Addr>>,
    pub(crate) domains: BTreeSet<String>,
    pub(crate) skipped: Vec<String>,
    /// Domains that answered and then stalled: the shape of throttling.
    pub(crate) throttled: Vec<String>,
    /// False when nothing was routed and the uplink looks dead as well.
    pub(crate) online: bool,
}

impl Plan {
    /// Number of distinct relay addresses the plan can use.
    pub(crate) fn relay_count(&self) -> usize {
        self.rules
            .values()
            .flatten()
            .collect::<BTreeSet<&Ipv4Addr>>()
            .len()
    }
}

/// Draws the per-surface panel used by `chai web` and the installer.
pub(crate) fn panel(style: &Style, title: &str, plan: &Plan) {
    let statuses = &plan.statuses;
    let domains = plan.domains.len();
    let mut rows: Vec<(char, &str, String)> = Vec::new();
    for status in statuses {
        match status.address {
            Some(address) => rows.push((
                'o',
                status.name,
                format!(
                    "{} of {} domains · {address}{} · {} ms",
                    status.usable,
                    status.domains.len(),
                    if status.relays.len() > 1 {
                        format!(" +{}", status.relays.len() - 1)
                    } else {
                        String::new()
                    },
                    status.latency_ms
                ),
            )),
            None => rows.push((
                '!',
                status.name,
                format!(
                    "{} · left direct",
                    status
                        .error
                        .as_deref()
                        .unwrap_or("no relay passed the TLS check")
                ),
            )),
        }
    }
    rows.push((
        'i',
        "domains",
        if domains == 0 {
            "none".to_owned()
        } else {
            domains.to_string()
        },
    ));
    let borrowed: Vec<(char, &str, &str)> = rows
        .iter()
        .map(|(kind, label, detail)| (*kind, *label, detail.as_str()))
        .collect();
    style.panel(title, &borrowed);
}

/// Probes every group anchor, then every domain on every healthy relay.
pub(crate) fn plan(relays: &[String], timeout: u64) -> Plan {
    let mut statuses = evaluate_groups(relays, timeout);
    let mut rules: BTreeMap<String, Vec<Ipv4Addr>> = BTreeMap::new();
    let mut domains: BTreeSet<String> = BTreeSet::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut throttled: Vec<String> = Vec::new();

    for status in &mut statuses {
        if status.relays.is_empty() {
            skipped.extend(status.domains.iter().map(|domain| (*domain).to_owned()));
            continue;
        }
        let found = reachable(&status.relays, status.domains, timeout.min(DOMAIN_TIMEOUT));
        status.usable = found
            .values()
            .filter(|result| !result.relays.is_empty())
            .count();
        for domain in status.domains {
            match found.get(*domain) {
                Some(result) if !result.relays.is_empty() => {
                    rules.insert((*domain).to_owned(), result.relays.clone());
                    domains.insert((*domain).to_owned());
                }
                Some(result) => {
                    if result.throttled {
                        throttled.push((*domain).to_owned());
                    }
                    skipped.push((*domain).to_owned());
                }
                None => skipped.push((*domain).to_owned()),
            }
        }
    }
    for suffix in crate::geo::SUFFIXES {
        domains.insert((*suffix).to_owned());
    }
    // Only pay for the control query when nothing was routed at all.
    let online = !rules.is_empty() || egress::network_ok();
    Plan {
        statuses,
        rules,
        domains,
        skipped,
        throttled,
        online,
    }
}

/// Evaluates every group at the same time; groups do not depend on each other.
fn evaluate_groups(relays: &[String], timeout: u64) -> Vec<GroupStatus> {
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for (index, group) in web::GROUPS.iter().enumerate() {
            let found = &found;
            scope.spawn(move || {
                let status = evaluate(group, relays, timeout);
                if let Ok(mut all) = found.lock() {
                    all.push((index, status));
                }
            });
        }
    });
    let mut entries = found.into_inner().unwrap_or_default();
    entries.sort_by_key(|(index, _)| *index);
    entries.into_iter().map(|(_, status)| status).collect()
}

fn evaluate(group: &web::Group, relays: &[String], timeout: u64) -> GroupStatus {
    let mut healthy: Vec<(Ipv4Addr, u128)> = Vec::new();
    let mut last_error = String::from("no relay responded");
    for relay in relays {
        let probe = egress::probe(relay, group.anchor, timeout);
        if !probe.ok {
            last_error = probe
                .error
                .unwrap_or_else(|| format!("HTTP {}", probe.code));
            continue;
        }
        if group.strict && probe.code >= 400 {
            last_error = format!("relay answered HTTP {}", probe.code);
            continue;
        }
        let Ok(address) = relay.parse::<Ipv4Addr>() else {
            last_error = format!("relay {relay} is not an IPv4 address");
            continue;
        };
        healthy.push((address, probe.latency_ms));
    }
    healthy.sort_by_key(|(_, latency)| *latency);
    healthy.dedup_by_key(|(address, _)| *address);
    healthy.truncate(MAX_ADDRESSES);
    let address = healthy.first().map(|(address, _)| *address);
    GroupStatus {
        name: group.name,
        anchor: group.anchor,
        domains: group.domains,
        address,
        relays: healthy.iter().map(|(address, _)| *address).collect(),
        latency_ms: healthy.first().map_or(0, |(_, latency)| *latency),
        error: address
            .is_none()
            .then(|| format!("{}: {last_error}", group.anchor)),
        usable: 0,
    }
}

/// What one relay answered for one domain.
struct DomainResult {
    relays: Vec<Ipv4Addr>,
    throttled: bool,
    /// True when a retry could plausibly succeed: no status line at all, or a
    /// transfer that stalled. A refused name is never retried.
    retryable: bool,
}

/// Probes each domain on every candidate relay, in parallel across domains.
fn reachable(
    candidates: &[Ipv4Addr],
    domains: &[&str],
    timeout: u64,
) -> BTreeMap<String, DomainResult> {
    let found: Mutex<BTreeMap<String, DomainResult>> = Mutex::new(BTreeMap::new());
    let chunk = domains.len().div_ceil(PROBE_THREADS).max(1);
    std::thread::scope(|scope| {
        for slice in domains.chunks(chunk) {
            let found = &found;
            scope.spawn(move || {
                for domain in slice {
                    let result = probe_domain(candidates, domain, timeout);
                    record(found, domain, result);
                }
            });
        }
    });
    found.into_inner().unwrap_or_default()
}

/// Stores one domain verdict, ignoring a poisoned lock.
fn record(found: &Mutex<BTreeMap<String, DomainResult>>, domain: &str, result: DomainResult) {
    if let Ok(mut all) = found.lock() {
        all.insert(domain.to_owned(), result);
    }
}

fn probe_domain(candidates: &[Ipv4Addr], domain: &str, timeout: u64) -> DomainResult {
    let first = attempt(candidates, domain, timeout);
    if !first.relays.is_empty() || !first.retryable {
        return first;
    }
    // A single slow probe under load must not remove a working domain for five
    // minutes, so give a transient failure one more chance.
    std::thread::sleep(RETRY_PAUSE);
    attempt(candidates, domain, timeout)
}

fn attempt(candidates: &[Ipv4Addr], domain: &str, timeout: u64) -> DomainResult {
    let mut relays = Vec::new();
    let mut throttled = false;
    let mut retryable = false;
    for address in candidates.iter().take(MAX_ADDRESSES) {
        let check = egress::probe(&address.to_string(), domain, timeout);
        if check.ok {
            relays.push(*address);
        } else {
            throttled |= check.throttled;
            retryable |= check.code == 0 || check.throttled;
        }
    }
    DomainResult {
        relays,
        throttled,
        retryable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_without_candidates_stays_direct() {
        let result = probe_domain(&[], "gemini.google.com", 1);
        assert_eq!(result.relays.len(), 0);
        assert!(!result.retryable);
        assert!(!result.throttled);
    }

    #[test]
    fn relay_count_counts_distinct_addresses() {
        let mut plan = Plan::default();
        plan.rules.insert(
            "one.example".to_owned(),
            vec![Ipv4Addr::new(1, 1, 1, 1), Ipv4Addr::new(2, 2, 2, 2)],
        );
        plan.rules
            .insert("two.example".to_owned(), vec![Ipv4Addr::new(2, 2, 2, 2)]);
        assert_eq!(plan.relay_count(), 2);
    }
}
