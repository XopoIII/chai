//! Browser routing plan: which relay serves each domain.
//!
//! Every domain is verified through a relay with a real TLS request before it
//! enters a DNS answer. A domain the relay cannot serve is left direct, and all
//! healthy relays are kept so a client can fail over without waiting for the
//! next plan.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::sync::Mutex;

mod probe;

use crate::config::Config;
use crate::egress;
use crate::ui::Style;
use crate::web;

use probe::{Budget, reachable_all};

/// Upper bound on the addresses written into one DNS answer.
const MAX_ADDRESSES: usize = 4;

/// Domains are probed faster than relays: a plan must stay short.
const DOMAIN_TIMEOUT: u64 = 8;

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
    /// True when the shared probe budget ran out before the plan finished.
    pub(crate) timed_out: bool,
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
    let budget = Budget::new();
    let timeout = config.timeout;
    let smart_timeout = budget.timeout(timeout).unwrap_or(1);
    let smart = crate::smartdns::resolve(config, smart_timeout);
    let quarantined: BTreeSet<String> = crate::quarantine::aside()
        .into_iter()
        .map(|(address, _, _)| address)
        .collect();
    let mut statuses = evaluate_groups(relays, &smart, &quarantined, timeout, &budget);
    let mut rules: BTreeMap<String, Vec<Ipv4Addr>> = BTreeMap::new();
    let mut domains: BTreeSet<String> = BTreeSet::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut direct: Vec<String> = Vec::new();
    let mut throttled: Vec<String> = Vec::new();

    let mut items: Vec<(&[Ipv4Addr], &str)> = Vec::new();
    let mut ranges: Vec<(usize, usize)> = vec![(0, 0); statuses.len()];
    for (index, status) in statuses.iter().enumerate() {
        if status.smart && !status.relays.is_empty() {
            continue;
        }
        if status.relays.is_empty() {
            continue;
        }
        let start = items.len();
        for domain in status.domains {
            items.push((status.relays.as_slice(), *domain));
        }
        ranges[index] = (start, items.len());
    }
    let probed = reachable_all(&items, timeout.min(DOMAIN_TIMEOUT), adaptive, &budget);
    drop(items);
    for (index, status) in statuses.iter_mut().enumerate() {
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
        let (start, end) = ranges[index];
        let found = &probed[start..end];
        status.usable = found
            .iter()
            .filter(|result| !result.relays.is_empty())
            .count();
        for (domain, result) in status.domains.iter().zip(found) {
            if !result.relays.is_empty() && result.direct {
                direct.push((*domain).to_owned());
            } else if !result.relays.is_empty() {
                rules.insert((*domain).to_owned(), result.relays.clone());
                domains.insert((*domain).to_owned());
            } else {
                if result.throttled {
                    throttled.push((*domain).to_owned());
                }
                skipped.push((*domain).to_owned());
            }
        }
    }
    for suffix in crate::geo::SUFFIXES {
        domains.insert((*suffix).to_owned());
    }
    let timed_out = budget.expired();
    // Only pay for the control query when nothing was routed at all.
    let online = !rules.is_empty() || (!timed_out && egress::network_ok());
    Plan {
        statuses,
        rules,
        domains,
        skipped,
        direct,
        throttled,
        online,
        timed_out,
    }
}

/// Evaluates every group at the same time; groups do not depend on each other.
fn evaluate_groups(
    relays: &[String],
    smart: &BTreeMap<String, Vec<Ipv4Addr>>,
    quarantined: &BTreeSet<String>,
    timeout: u64,
    budget: &Budget,
) -> Vec<GroupStatus> {
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for (index, group) in web::GROUPS.iter().enumerate() {
            let found = &found;
            scope.spawn(move || {
                let status = evaluate(group, relays, smart, quarantined, timeout, budget);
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
    quarantined: &BTreeSet<String>,
    timeout: u64,
    budget: &Budget,
) -> GroupStatus {
    let smart_relays = smart
        .get(group.name)
        .filter(|addresses| group.smart && !addresses.is_empty());
    let (live, blocked): (Vec<&String>, Vec<&String>) = relays
        .iter()
        .partition(|relay| !quarantined.contains(*relay));
    let mut healthy: Vec<(Ipv4Addr, u128)> = Vec::new();
    let mut smart_ok = false;
    let mut last_error = String::from("no relay responded");
    probe_configured(group, &live, timeout, budget, &mut healthy, &mut last_error);
    if healthy.is_empty() {
        if let Some(addresses) = smart_relays {
            smart_ok = probe_smart(
                group,
                addresses,
                timeout,
                budget,
                &mut healthy,
                &mut last_error,
            );
        }
        if healthy.is_empty() && !blocked.is_empty() {
            probe_configured(
                group,
                &blocked,
                timeout,
                budget,
                &mut healthy,
                &mut last_error,
            );
        }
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

/// Probes configured relays first, keeping only those that answer.
fn probe_configured(
    group: &web::Group,
    relays: &[&String],
    timeout: u64,
    budget: &Budget,
    healthy: &mut Vec<(Ipv4Addr, u128)>,
    last_error: &mut String,
) {
    for relay in relays {
        if healthy.len() >= MAX_ADDRESSES {
            break;
        }
        let Some(limit) = budget.timeout(timeout) else {
            *last_error = String::from("probe budget exhausted");
            break;
        };
        let mut probe = egress::probe_path(relay, group.anchor, group.probe_path, limit);
        if !probe.ok {
            // Groups are probed in parallel, and one relay can refuse a name
            // that it serves a moment later. A single retry keeps a burst from
            // turning the whole surface off for five minutes.
            let Some(_) = budget.timeout(timeout) else {
                *last_error = String::from("probe budget exhausted");
                break;
            };
            std::thread::sleep(std::time::Duration::from_millis(400));
            let Some(limit) = budget.timeout(timeout) else {
                *last_error = String::from("probe budget exhausted");
                break;
            };
            probe = egress::probe_path(relay, group.anchor, group.probe_path, limit);
            if !probe.ok {
                *last_error = probe
                    .error
                    .unwrap_or_else(|| format!("HTTP {}", probe.code));
                continue;
            }
        }
        if group.strict && probe.code >= 400 {
            *last_error = format!("relay answered HTTP {}", probe.code);
            continue;
        }
        let Ok(address) = relay.parse::<Ipv4Addr>() else {
            *last_error = format!("relay {relay} is not an IPv4 address");
            continue;
        };
        healthy.push((address, probe.latency_ms));
    }
}

/// Probes the provider answer used only when configured relays gave nothing.
fn probe_smart(
    group: &web::Group,
    addresses: &[Ipv4Addr],
    timeout: u64,
    budget: &Budget,
    healthy: &mut Vec<(Ipv4Addr, u128)>,
    last_error: &mut String,
) -> bool {
    let mut ok = false;
    for address in addresses.iter().take(MAX_ADDRESSES) {
        if group.probe_path == "/" {
            healthy.push((*address, 0));
            ok = true;
        } else {
            let Some(limit) = budget.timeout(timeout) else {
                *last_error = String::from("probe budget exhausted");
                break;
            };
            let probe =
                egress::probe_path(&address.to_string(), group.anchor, group.probe_path, limit);
            if probe.ok {
                healthy.push((*address, probe.latency_ms));
                ok = true;
            } else {
                *last_error = probe
                    .error
                    .unwrap_or_else(|| format!("HTTP {}", probe.code));
            }
        }
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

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
