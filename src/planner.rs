//! Routing checks that run off the service loop.
//!
//! A check is computed on its own thread with a deadline, and its result is
//! applied only when it is complete and non-empty.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::dns::{self, DnsRelay};
use crate::plan::{self, Plan};
use crate::ui::{self, Style};
use crate::web as browser;

pub(crate) mod rules;

/// Retry period while the DNS relay is not running yet.
const RETRY_TICKS: u32 = 30;

/// Period between routing checks while the relay is healthy. The watchdog and
/// live failures trigger an earlier check, so this only bounds the quiet case.
const PLAN_TICKS: u32 = 300;

/// A routing check that runs on its own thread.
pub(crate) struct Planning {
    receiver: Receiver<Plan>,
    started: Instant,
    warned: bool,
}

impl Planning {
    pub(crate) fn start(relays: Vec<String>, config: Config, adaptive: bool) -> Planning {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(plan::plan(&relays, &config, adaptive));
        });
        Planning {
            receiver,
            started: Instant::now(),
            warned: false,
        }
    }

    fn poll(&self) -> Option<Plan> {
        self.receiver.try_recv().ok()
    }

    /// True when the check outlives any expected probe budget.
    fn overdue(&self, timeout: u64) -> bool {
        let budget = timeout.saturating_mul(20).clamp(60, 300);
        self.started.elapsed() > Duration::from_secs(budget)
    }

    /// True when the worker is considered lost and should not block new checks.
    fn expired(&self) -> bool {
        self.started.elapsed() > Duration::from_secs(3600)
    }
}

/// The resolver that was active before chai, used to forward every other name.
pub(crate) fn upstream_resolver() -> Option<std::net::SocketAddr> {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    if let Ok(text) = std::fs::read_to_string("/etc/resolv.conf") {
        for line in text.lines() {
            if let Some(value) = line.trim().strip_prefix("nameserver ")
                && let Ok(ip) = value.trim().parse::<IpAddr>()
            {
                return Some(SocketAddr::new(ip, 53));
            }
        }
    }
    Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 53))
}
/// Returns true on the tick when a new routing check should start.
pub(crate) fn plan_slot(resolver: Option<&DnsRelay>, ticks: u32) -> bool {
    if resolver.is_none() {
        return ticks.is_multiple_of(RETRY_TICKS);
    }
    ticks.is_multiple_of(PLAN_TICKS)
}

/// Collects a finished plan, or abandons one that can no longer be trusted.
#[expect(
    clippy::too_many_arguments,
    reason = "the service hands its live state to one call"
)]
pub(crate) fn settle_plan(
    style: &Style,
    config: &Config,
    port: u16,
    job: Option<Planning>,
    resolver: &mut Option<DnsRelay>,
    applied: &mut BTreeSet<String>,
    watch: &mut crate::watch::Watch,
    proxy: Option<&crate::proxy::Proxy>,
) -> Option<Planning> {
    let job = job?;
    if let Some(fresh) = job.poll() {
        apply_plan(style, config, port, fresh, resolver, applied, watch, proxy);
        return None;
    }
    if job.expired() {
        style.err("browser", "the routing check hung; retrying");
        return None;
    }
    if job.overdue(config.timeout) && !job.warned {
        style.warn(
            "browser",
            "the routing check is slow; keeping the current rules",
        );
        return Some(Planning {
            warned: true,
            ..job
        });
    }
    Some(job)
}

/// File that marks a plan which found nothing while the old rules stay.
const HOLD_FILE: &str = "hold.stamp";

/// Marks that the previous rules are held because no relay answered.
fn mark_hold() {
    let _ = std::fs::write(
        hold_path(&crate::config::data_dir()),
        now_seconds().to_string(),
    );
}

/// Clears the mark once a plan found working routes again.
fn clear_hold() {
    let _ = std::fs::remove_file(hold_path(&crate::config::data_dir()));
}

/// Seconds since the last plan found nothing, when the old rules are held.
///
/// The service writes the mark into its own data directory, so the status
/// screen asks for that directory explicitly instead of its own.
pub(crate) fn held_for(dir: &std::path::Path) -> Option<u64> {
    let text = std::fs::read_to_string(hold_path(dir)).ok()?;
    let since: u64 = text.trim().parse().ok()?;
    Some(now_seconds().saturating_sub(since))
}

/// The last verified rules saved by the service, if any.
pub(crate) fn saved_rules() -> Option<BTreeMap<String, Vec<Ipv4Addr>>> {
    let rules = rules::load(&rules::path(&crate::config::data_dir()))?;
    (!rules.is_empty()).then_some(rules)
}

fn hold_path(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join(HOLD_FILE)
}

fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

/// Applies a fresh plan without ever dropping rules that still work.
#[expect(
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::too_many_arguments,
    reason = "two symmetric branches: an existing resolver and a new one"
)]
fn apply_plan(
    style: &Style,
    config: &Config,
    port: u16,
    fresh: Plan,
    resolver: &mut Option<DnsRelay>,
    applied: &mut BTreeSet<String>,
    watch: &mut crate::watch::Watch,
    proxy: Option<&crate::proxy::Proxy>,
) {
    let strict = config.fail_closed;
    if fresh.timed_out && fresh.rules.is_empty() && !strict {
        style.warn(
            "plan",
            "the routing check timed out; keeping the current rules",
        );
        return;
    }
    if fresh.rules.is_empty() && !strict {
        mark_hold();
        report_empty(style, &fresh, resolver.is_some());
        return;
    }
    let timed_out = fresh.timed_out;
    if timed_out && strict && fresh.rules.is_empty() {
        style.warn(
            "plan",
            "the routing check timed out; fail-closed keeps protected names off the direct path",
        );
    } else if timed_out {
        style.warn(
            "plan",
            "the routing check timed out; applying the verified domains",
        );
    }
    clear_hold();
    // Check registration on a name that is really routed: an anchor can be
    // skipped while the rest of its group works.
    let anchor = fresh
        .rules
        .keys()
        .next()
        .cloned()
        .unwrap_or_else(|| "gemini.google.com".to_owned());
    let relays = fresh.relay_count();
    let Plan {
        mut rules,
        mut domains,
        skipped,
        direct,
        throttled,
        ..
    } = fresh;
    if (timed_out || strict)
        && let Some(previous) = rules::load(&rules::path(&crate::config::data_dir()))
    {
        merge_previous(&mut rules, &mut domains, previous);
    }
    if strict {
        block_unrouted(config, &mut rules, &mut domains);
        let blocked = rules
            .values()
            .filter(|addresses| addresses.is_empty())
            .count();
        if blocked > 0 {
            style.warn(
                "fail-closed",
                &format!(
                    "{blocked} protected name(s) have no relay; DNS answers no address \
                     instead of going direct"
                ),
            );
        }
    }
    if let Err(error) = rules::save(&crate::config::data_dir(), &rules) {
        style.warn("dns", &format!("cannot save the browser rules: {error}"));
    }
    // A browser surface the plan verified is also reachable through the proxy,
    // so a CLI that honours `HTTPS_PROXY` is not left with the direct path for
    // domains the browser only gets through DNS.
    if let Some(active) = proxy {
        active.set_plan_pins(plan_pins(&rules));
    }
    let watched = crate::watch::targets(&rules);
    if let Some(active) = resolver {
        active.set_rules(rules);
        watch.set(watched);
        if &domains == applied {
            return;
        }
        match browser::apply_lenient(&domains) {
            Ok(report) => {
                *applied = domains;
                style.ok(
                    "plan",
                    &format!(
                        "{} domains routed · {} relays · {} direct · {} skipped",
                        report.written,
                        relays,
                        direct.len(),
                        skipped.len()
                    ),
                );
            }
            Err(error) => style.err("resolver", &error),
        }
    } else {
        match open_resolver(port, rules) {
            Ok(relay) => {
                *resolver = Some(relay);
                watch.set(watched);
                match browser::apply_lenient(&domains) {
                    Ok(report) => {
                        *applied = domains;
                        style.ok(
                            "resolver",
                            &format!(
                                "{} files written, {} left alone, {} not served by the relay",
                                report.written,
                                report.skipped.len(),
                                ui::domains(skipped.len())
                            ),
                        );
                        if !direct.is_empty() {
                            style.info(
                                "direct",
                                &format!(
                                    "{} reachable without the relay",
                                    ui::domains(direct.len())
                                ),
                            );
                        }
                        if !skipped.is_empty() {
                            style.info("skipped", &skipped.join(", "));
                        }
                        if let Some(first) = report.skipped.first() {
                            style.info("foreign", &format!("{first} belongs to another tool"));
                        }
                    }
                    Err(error) => {
                        style.err("resolver", &error);
                        if let Some(active) = resolver.take() {
                            active.stop();
                        }
                        return;
                    }
                }
                if browser::registered(&anchor) {
                    style.ok("system dns", &format!("{anchor} -> 127.0.0.1"));
                } else {
                    style.warn("system dns", &format!("{anchor} is not routed yet"));
                }
                style.ok("dns", &format!("127.0.0.1:{port}"));
            }
            Err(error) => style.warn("dns", &format!("cannot bind 127.0.0.1:{port}: {error}")),
        }
    }
    if !throttled.is_empty() {
        style.warn(
            "throttled",
            &format!("{} stopped after a few bytes", ui::domains(throttled.len())),
        );
    }
}

fn report_empty(style: &Style, plan: &Plan, active: bool) {
    if !plan.online {
        style.warn("browser", "no internet and no relay answered; retrying");
    } else if active {
        style.warn(
            "browser",
            "no relay serves a browser group; keeping the current rules",
        );
    } else {
        style.warn("browser", "no relay serves a browser group; retrying");
    }
    if !plan.throttled.is_empty() {
        style.warn(
            "throttled",
            &format!(
                "{} stopped after a few bytes",
                ui::domains(plan.throttled.len())
            ),
        );
    }
}

/// Fail-closed mode: every protected name stays in the table. A name without a
/// relay that was never routed before gets an empty address list, which the DNS
/// relay answers with NODATA instead of forwarding to the real resolver.
fn block_unrouted(
    config: &Config,
    rules: &mut BTreeMap<String, Vec<Ipv4Addr>>,
    domains: &mut BTreeSet<String>,
) {
    for domain in browser::protected_domains(config) {
        if let Entry::Vacant(slot) = rules.entry(domain.clone()) {
            domains.insert(domain);
            slot.insert(Vec::new());
        }
    }
}

/// Keeps a previous rule for any domain the fresh plan did not cover.
fn merge_previous(
    rules: &mut BTreeMap<String, Vec<Ipv4Addr>>,
    domains: &mut BTreeSet<String>,
    previous: BTreeMap<String, Vec<Ipv4Addr>>,
) {
    for (domain, addresses) in previous {
        if let Entry::Vacant(slot) = rules.entry(domain.clone()) {
            domains.insert(domain);
            slot.insert(addresses);
        }
    }
}

fn open_resolver(port: u16, rules: BTreeMap<String, Vec<Ipv4Addr>>) -> Result<DnsRelay, String> {
    dns::start(port, rules, upstream_resolver())
        .map_err(|error| format!("cannot bind 127.0.0.1:{port}: {error}"))
}

/// Turns DNS rules into proxy pins for the same hosts.
///
/// Empty entries are kept: fail-closed mode marks a protected host without a
/// relay with an empty list, so the proxy can answer 502 instead of dialling it
/// directly while still passing unrelated hosts through.
fn plan_pins(rules: &BTreeMap<String, Vec<Ipv4Addr>>) -> crate::proxy::Pins {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_browser_rules_become_proxy_pins() {
        let mut rules = BTreeMap::new();
        rules.insert(
            "gemini.google.com".to_owned(),
            vec![Ipv4Addr::new(2, 2, 2, 2)],
        );
        rules.insert("empty.example".to_owned(), Vec::new());
        let pins = plan_pins(&rules);
        assert_eq!(
            pins.get("gemini.google.com"),
            Some(&vec!["2.2.2.2".to_owned()])
        );
        assert_eq!(pins.get("empty.example"), Some(&Vec::new()));
    }

    #[test]
    fn a_missing_relay_is_retried_every_thirty_seconds() {
        assert!(plan_slot(None, 0));
        assert!(!plan_slot(None, 1));
        assert!(plan_slot(None, RETRY_TICKS));
    }

    #[test]
    fn a_partial_plan_keeps_the_previous_rule_for_an_uncovered_domain() {
        let mut rules = BTreeMap::new();
        rules.insert(
            "accounts.google.com".to_owned(),
            vec![Ipv4Addr::new(31, 77, 51, 245)],
        );
        let mut domains: BTreeSet<String> = rules.keys().cloned().collect();
        let mut previous = BTreeMap::new();
        previous.insert(
            "accounts.google.com".to_owned(),
            vec![Ipv4Addr::new(1, 2, 3, 4)],
        );
        previous.insert(
            "gemini.google.com".to_owned(),
            vec![Ipv4Addr::new(45, 91, 138, 24)],
        );
        merge_previous(&mut rules, &mut domains, previous);
        assert_eq!(
            rules["accounts.google.com"],
            vec![Ipv4Addr::new(31, 77, 51, 245)]
        );
        assert_eq!(
            rules["gemini.google.com"],
            vec![Ipv4Addr::new(45, 91, 138, 24)]
        );
        assert!(domains.contains("gemini.google.com"));
    }

    #[test]
    fn fail_closed_blocks_unrouted_protected_names_and_keeps_existing_relays() {
        let config = Config::default();
        let mut rules = BTreeMap::new();
        rules.insert(
            "gemini.google.com".to_owned(),
            vec![Ipv4Addr::new(45, 91, 138, 24)],
        );
        let mut domains: BTreeSet<String> = rules.keys().cloned().collect();
        block_unrouted(&config, &mut rules, &mut domains);
        assert_eq!(
            rules["gemini.google.com"],
            vec![Ipv4Addr::new(45, 91, 138, 24)]
        );
        assert_eq!(rules.get("claude.ai"), Some(&Vec::new()));
        assert_eq!(rules.get("accounts.google.com"), Some(&Vec::new()));
        assert!(!rules.contains_key("api.github.com"));
        assert!(!rules.contains_key("grok.com"));
        assert!(domains.contains("claude.ai"));
        assert!(domains.contains("accounts.google.com"));
    }

    #[test]
    fn the_hold_mark_is_read_from_any_data_directory() {
        let dir = std::env::temp_dir().join(format!("chai-hold-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(held_for(&dir).is_none());
        std::fs::write(hold_path(&dir), "0").unwrap();
        assert!(held_for(&dir).is_some());
        std::fs::remove_file(hold_path(&dir)).unwrap();
        assert!(held_for(&dir).is_none());
        let _ = std::fs::remove_dir(&dir);
    }
}
