//! Browser routing plan: which relay serves each domain.
//!
//! Every domain is verified through a relay with a real TLS request before it
//! enters a DNS answer. A domain the relay cannot serve is left direct, and all
//! healthy relays are kept so a client can fail over without waiting for the
//! next plan.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Mutex;

use crate::config::Config;
use crate::egress;
use crate::ui::Style;
use crate::web;

/// Upper bound on the addresses written into one DNS answer.
const MAX_ADDRESSES: usize = 4;

/// Domains are probed faster than relays: a plan must stay short.
const DOMAIN_TIMEOUT: u64 = 8;

/// Domains probed at the same time. Kept low so a check is a trickle, not a
/// burst of connections.
const PROBE_THREADS: usize = 6;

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
    /// True when the group is routed through a Smart DNS provider relay.
    pub(crate) smart: bool,
}

/// Everything the browser path needs: per-group health and the DNS rules.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub(crate) statuses: Vec<GroupStatus>,
    pub(crate) rules: BTreeMap<String, Vec<Ipv4Addr>>,
    pub(crate) domains: BTreeSet<String>,
    pub(crate) skipped: Vec<String>,
    /// Domains that work on the direct path and are left alone on purpose.
    pub(crate) direct: Vec<String>,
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
            Some(address) => {
                let count = domain_count(status);
                let mut detail = format!(
                    "{count} · {address}{}",
                    if status.relays.len() > 1 {
                        format!(" +{}", status.relays.len() - 1)
                    } else {
                        String::new()
                    },
                );
                if status.smart {
                    detail.push_str(" · smart dns");
                } else {
                    detail.push_str(" · ");
                    detail.push_str(&status.latency_ms.to_string());
                    detail.push_str(" ms");
                }
                rows.push(('o', status.name, detail));
            }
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

/// Domain count for one panel row.
///
/// Smart DNS groups are routed by the provider's answer for the anchor; their
/// domains are not measured one by one, so the row must not claim "N of N".
fn domain_count(status: &GroupStatus) -> String {
    let noun = if status.domains.len() == 1 {
        "domain"
    } else {
        "domains"
    };
    if status.smart {
        format!("{} {noun}", status.usable)
    } else {
        format!("{} of {} {noun}", status.usable, status.domains.len())
    }
}

/// Probes every group anchor, then every domain on every healthy relay.
///
/// With `adaptive`, a domain that already works on the direct path is left
/// there, so only blocked names go through a relay.
pub(crate) fn plan(relays: &[String], config: &Config, adaptive: bool) -> Plan {
    let timeout = config.timeout;
    let smart = crate::smartdns::resolve(config, timeout);
    let mut statuses = evaluate_groups(relays, &smart, timeout);
    let mut rules: BTreeMap<String, Vec<Ipv4Addr>> = BTreeMap::new();
    let mut domains: BTreeSet<String> = BTreeSet::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut direct: Vec<String> = Vec::new();
    let mut throttled: Vec<String> = Vec::new();

    for status in &mut statuses {
        if status.smart && !status.relays.is_empty() {
            for domain in status.domains {
                rules.insert((*domain).to_owned(), status.relays.clone());
                domains.insert((*domain).to_owned());
            }
            status.usable = status.domains.len();
            continue;
        }
        if status.relays.is_empty() {
            skipped.extend(status.domains.iter().map(|domain| (*domain).to_owned()));
            continue;
        }
        let found = reachable(
            &status.relays,
            status.domains,
            timeout.min(DOMAIN_TIMEOUT),
            adaptive,
        );
        status.usable = found
            .values()
            .filter(|result| !result.relays.is_empty())
            .count();
        for domain in status.domains {
            match found.get(*domain) {
                Some(result) if !result.relays.is_empty() && result.direct => {
                    direct.push((*domain).to_owned());
                }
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
        direct,
        throttled,
        online,
    }
}

/// Evaluates every group at the same time; groups do not depend on each other.
fn evaluate_groups(
    relays: &[String],
    smart: &BTreeMap<String, Vec<Ipv4Addr>>,
    timeout: u64,
) -> Vec<GroupStatus> {
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for (index, group) in web::GROUPS.iter().enumerate() {
            let found = &found;
            scope.spawn(move || {
                let status = evaluate(group, relays, smart, timeout);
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

fn evaluate(
    group: &web::Group,
    relays: &[String],
    smart: &BTreeMap<String, Vec<Ipv4Addr>>,
    timeout: u64,
) -> GroupStatus {
    let smart_relays = smart
        .get(group.name)
        .filter(|addresses| group.smart && !addresses.is_empty());
    let mut healthy: Vec<(Ipv4Addr, u128)> = Vec::new();
    let mut smart_ok = false;
    let mut last_error = String::from("no relay responded");
    if let Some(addresses) = smart_relays {
        for address in addresses.iter().take(MAX_ADDRESSES) {
            if group.probe_path == "/" {
                healthy.push((*address, 0));
                smart_ok = true;
            } else {
                let probe = egress::probe_path(
                    &address.to_string(),
                    group.anchor,
                    group.probe_path,
                    timeout,
                );
                if probe.ok {
                    healthy.push((*address, probe.latency_ms));
                    smart_ok = true;
                } else {
                    last_error = probe
                        .error
                        .unwrap_or_else(|| format!("HTTP {}", probe.code));
                }
            }
        }
    }
    // The configured relays are the fallback for every group, including the
    // ones Smart DNS serves: a browser that gets the provider address and a
    // relay address can fail over on its own, without waiting for a new plan.
    for relay in relays {
        if healthy.len() >= MAX_ADDRESSES {
            break;
        }
        let mut probe = egress::probe_path(relay, group.anchor, group.probe_path, timeout);
        if !probe.ok {
            // Groups are probed in parallel, and one relay can refuse a name
            // that it serves a moment later. A single retry keeps a burst from
            // turning the whole surface off for five minutes.
            std::thread::sleep(RETRY_PAUSE);
            probe = egress::probe_path(relay, group.anchor, group.probe_path, timeout);
            if !probe.ok {
                last_error = probe
                    .error
                    .unwrap_or_else(|| format!("HTTP {}", probe.code));
                continue;
            }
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
        smart: smart_ok,
    }
}

/// What one relay answered for one domain.
struct DomainResult {
    relays: Vec<Ipv4Addr>,
    throttled: bool,
    /// True when a retry could plausibly succeed: no status line at all, or a
    /// transfer that stalled. A refused name is never retried.
    retryable: bool,
    /// True when the direct path already works, so a relay is unnecessary.
    direct: bool,
}

/// Probes each domain on every candidate relay, in parallel across domains.
fn reachable(
    candidates: &[Ipv4Addr],
    domains: &[&str],
    timeout: u64,
    adaptive: bool,
) -> BTreeMap<String, DomainResult> {
    let found: Mutex<BTreeMap<String, DomainResult>> = Mutex::new(BTreeMap::new());
    let chunk = domains.len().div_ceil(PROBE_THREADS).max(1);
    std::thread::scope(|scope| {
        for slice in domains.chunks(chunk) {
            let found = &found;
            scope.spawn(move || {
                for domain in slice {
                    let result = probe_domain(candidates, domain, timeout, adaptive);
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

fn probe_domain(
    candidates: &[Ipv4Addr],
    domain: &str,
    timeout: u64,
    adaptive: bool,
) -> DomainResult {
    let first = attempt(candidates, domain, timeout, adaptive);
    if !first.relays.is_empty() || !first.retryable {
        return first;
    }
    // A single slow probe under load must not remove a working domain for five
    // minutes, so give a transient failure one more chance.
    std::thread::sleep(RETRY_PAUSE);
    attempt(candidates, domain, timeout, adaptive)
}

fn attempt(candidates: &[Ipv4Addr], domain: &str, timeout: u64, adaptive: bool) -> DomainResult {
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
    let direct = adaptive && !relays.is_empty() && reachable_directly(domain, timeout);
    DomainResult {
        relays,
        throttled,
        retryable,
        direct,
    }
}

/// Returns true when the name loads over its real address without a relay.
fn reachable_directly(domain: &str, timeout: u64) -> bool {
    let Some(server) = upstream_resolver() else {
        return false;
    };
    let Some(addresses) = crate::dns::resolve_via(server, domain) else {
        return false;
    };
    for address in addresses.iter().take(2) {
        let check = egress::probe(&address.to_string(), domain, timeout.min(5));
        if check.ok && check.code < 400 {
            return true;
        }
    }
    false
}

/// The resolver that was active before chai, used only for the direct check.
fn upstream_resolver() -> Option<SocketAddr> {
    use std::net::IpAddr;
    if let Ok(text) = std::fs::read_to_string("/etc/resolv.conf") {
        for line in text.lines() {
            if let Some(value) = line.trim().strip_prefix("nameserver ")
                && let Ok(ip) = value.trim().parse::<IpAddr>()
            {
                return Some(SocketAddr::new(ip, 53));
            }
        }
    }
    // A public resolver is a safe fallback: if it is blocked, the direct check
    // fails and the domain is routed, which is the conservative outcome.
    Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 53))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_without_candidates_stays_direct() {
        let result = probe_domain(&[], "gemini.google.com", 1, true);
        assert_eq!(result.relays.len(), 0);
        assert!(!result.retryable);
        assert!(!result.direct);
        assert!(!result.throttled);
    }

    #[test]
    fn a_smart_group_does_not_claim_every_domain_was_measured() {
        let status = GroupStatus {
            name: "Gemini",
            anchor: "gemini.google.com",
            domains: &["gemini.google.com", "aistudio.google.com"],
            address: Some(Ipv4Addr::new(45, 91, 138, 24)),
            relays: vec![Ipv4Addr::new(45, 91, 138, 24)],
            latency_ms: 0,
            error: None,
            usable: 2,
            smart: true,
        };
        assert_eq!(domain_count(&status), "2 domains");
        let measured = GroupStatus {
            smart: false,
            ..status
        };
        assert_eq!(domain_count(&measured), "2 of 2 domains");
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
