//! The long-running service: proxy, DNS relay and the routing plan.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::cli::Args;
use crate::commands::update;
use crate::config::Config;
use crate::dns::{self, DnsRelay};
use crate::egress;
use crate::plan::{self, Plan};
use crate::proxy::{Pins, Proxy};
use crate::service;
use crate::signals;
use crate::ui::Style;
use crate::web as browser;

const TICK: Duration = Duration::from_secs(1);
const RETRY_TICKS: u32 = 30;
const REFRESH_TICKS: u32 = 300;
const PLAN_TICKS: u32 = 300;

/// A routing check that runs on its own thread.
struct Planning {
    receiver: Receiver<Plan>,
    started: Instant,
    warned: bool,
}

impl Planning {
    fn start(relays: Vec<String>, timeout: u64) -> Planning {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(plan::plan(&relays, timeout));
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

/// Long-running mode started by the platform service manager.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    let config = Config::load();
    signals::install();
    rotate_log();
    service::cleanup_old_binary();
    style.banner("relay service");

    let relays = match &args.relay {
        Some(relay) => vec![relay.clone()],
        None => config.relays.clone(),
    };
    let dns_port = args.port.unwrap_or(53);
    let mut proxy: Option<Proxy> = None;
    let mut resolver: Option<DnsRelay> = None;
    let mut applied: BTreeSet<String> = BTreeSet::new();
    let mut planning: Option<Planning> = None;
    let mut announced: Option<String> = None;
    let mut routes = String::new();
    let mut ticks: u32 = 0;

    loop {
        if signals::stopped() {
            break;
        }
        ensure_alive(style, &mut proxy, &mut resolver);
        if proxy.is_none() {
            match healthy_pins(&config, &relays) {
                Some((pins, summary)) => {
                    proxy = start_proxy(style, &config, pins, &summary);
                    if proxy.is_some() {
                        routes = summary;
                    }
                }
                None => style.warn("relay", "no relay passed the check; retrying"),
            }
        }
        if ticks.is_multiple_of(REFRESH_TICKS)
            && let Some(active) = &proxy
            && let Some((pins, summary)) = healthy_pins(&config, &relays)
        {
            active.set_pins(pins);
            if summary != routes {
                style.info("routes", &format!("refreshed · relay {summary}"));
                routes = summary;
            }
        }

        planning = settle_plan(
            style,
            &config,
            dns_port,
            planning,
            &mut resolver,
            &mut applied,
        );
        let slot = plan_slot(resolver.as_ref(), ticks);
        if planning.is_none() && slot && browser::supported() {
            if resolver.is_none() && !dns::available(dns_port) {
                style.warn(
                    "dns",
                    &format!("127.0.0.1:{dns_port} is busy; browser rules wait for it"),
                );
            } else {
                planning = Some(Planning::start(relays.clone(), config.timeout));
            }
        }

        if ticks.is_multiple_of(600) {
            update_tick(style, &config, &mut announced);
        }
        ticks = ticks.wrapping_add(1);
        sleep(TICK);
    }

    if let Some(relay) = &resolver {
        relay.stop();
    }
    if let Some(active) = &proxy {
        active.stop();
    }
    match browser::revert() {
        Ok(paths) if paths.is_empty() => {}
        Ok(paths) => style.ok(
            "cleanup",
            &format!("{} resolver files restored", paths.len()),
        ),
        Err(error) => style.err("cleanup", &error),
    }
    ExitCode::SUCCESS
}

/// Returns true on the tick when a new routing check should start.
fn plan_slot(resolver: Option<&DnsRelay>, ticks: u32) -> bool {
    if resolver.is_none() {
        return ticks.is_multiple_of(RETRY_TICKS);
    }
    ticks.is_multiple_of(PLAN_TICKS)
}

/// Collects a finished plan, or abandons one that can no longer be trusted.
fn settle_plan(
    style: &Style,
    config: &Config,
    port: u16,
    job: Option<Planning>,
    resolver: &mut Option<DnsRelay>,
    applied: &mut BTreeSet<String>,
) -> Option<Planning> {
    let job = job?;
    if let Some(fresh) = job.poll() {
        apply_plan(style, port, fresh, resolver, applied);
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

/// Applies a fresh plan without ever dropping rules that still work.
fn apply_plan(
    style: &Style,
    port: u16,
    fresh: Plan,
    resolver: &mut Option<DnsRelay>,
    applied: &mut BTreeSet<String>,
) {
    if fresh.rules.is_empty() {
        report_empty(style, &fresh, resolver.is_some());
        return;
    }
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
        rules,
        domains,
        skipped,
        throttled,
        ..
    } = fresh;
    if let Some(active) = resolver {
        active.set_rules(rules);
        if &domains == applied {
            return;
        }
        match browser::apply_lenient(&domains) {
            Ok(report) => {
                *applied = domains;
                style.ok(
                    "plan",
                    &format!(
                        "{} domains routed · {} relays · {} left direct",
                        report.written,
                        relays,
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
                match browser::apply_lenient(&domains) {
                    Ok(report) => {
                        *applied = domains;
                        style.ok(
                            "resolver",
                            &format!(
                                "{} files written, {} left alone, {} domains not served by the relay",
                                report.written,
                                report.skipped.len(),
                                skipped.len()
                            ),
                        );
                        if !skipped.is_empty() {
                            style.info("direct", &skipped.join(", "));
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
            &format!("{} domains stopped after a few bytes", throttled.len()),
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
            &format!("{} domains stopped after a few bytes", plan.throttled.len()),
        );
    }
}

fn open_resolver(port: u16, rules: BTreeMap<String, Vec<Ipv4Addr>>) -> Result<DnsRelay, String> {
    dns::start(port, rules, upstream_resolver())
        .map_err(|error| format!("cannot bind 127.0.0.1:{port}: {error}"))
}

/// Probes the relays at the same time and builds the routing table for the CLI.
fn healthy_pins(config: &Config, relays: &[String]) -> Option<(Pins, String)> {
    let host = config
        .hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".to_owned());
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for relay in relays {
            let found = &found;
            let host = &host;
            scope.spawn(move || {
                let probe = egress::probe(relay, host, config.timeout);
                if probe.ok {
                    push(found, probe);
                }
            });
        }
    });
    let mut healthy = found.into_inner().unwrap_or_default();
    if healthy.is_empty() {
        return None;
    }
    healthy.sort_by_key(|probe| probe.latency_ms);
    let ordered: Vec<String> = healthy.into_iter().map(|probe| probe.ip).collect();
    let mut pins = BTreeMap::new();
    for name in &config.hosts {
        pins.insert(name.to_ascii_lowercase(), ordered.clone());
    }
    Some((pins, ordered.join(", ")))
}

/// Stores one healthy probe, ignoring a poisoned lock.
fn push(found: &Mutex<Vec<egress::RelayCheck>>, probe: egress::RelayCheck) {
    if let Ok(mut all) = found.lock() {
        all.push(probe);
    }
}

/// Drops sockets whose worker thread died so the loop recreates them.
fn ensure_alive(style: &Style, proxy: &mut Option<Proxy>, resolver: &mut Option<DnsRelay>) {
    if proxy.as_ref().is_some_and(|active| !active.alive()) {
        style.warn("proxy", "listener stopped; restarting");
        if let Some(active) = proxy.take() {
            active.stop();
        }
    }
    if resolver.as_ref().is_some_and(|active| !active.alive()) {
        style.warn("dns", "relay stopped; restarting");
        if let Some(active) = resolver.take() {
            active.stop();
        }
    }
}

/// Daily self-update, or an availability note when it is disabled.
fn update_tick(style: &Style, config: &Config, announced: &mut Option<String>) {
    if config.auto_update && update::due() {
        match update::service_update(style) {
            Ok(true) => {
                update::mark_checked();
                style.ok("update", "installed; restarting the service");
                if let Err(error) = service::restart_job() {
                    style.warn("restart", &error);
                }
            }
            Ok(false) => {
                update::mark_checked();
                style.info("update", "up to date");
            }
            Err(error) => style.warn("update", &error),
        }
        return;
    }
    let Some(tag) = update::refresh_if_due() else {
        return;
    };
    let version = tag.trim_start_matches(['v', 'V']).to_owned();
    if update::is_newer(&version, env!("CARGO_PKG_VERSION"))
        && announced.as_deref() != Some(version.as_str())
    {
        style.info(
            "update",
            &format!("v{version} is available; run `chai update`"),
        );
        *announced = Some(version);
    }
}

fn start_proxy(style: &Style, config: &Config, pins: Pins, summary: &str) -> Option<Proxy> {
    match Proxy::start_on(config.proxy_port, pins) {
        Ok(started) => {
            style.ok("proxy", &format!("{} · relay {summary}", started.url()));
            Some(started)
        }
        Err(error) => {
            style.err(
                "proxy",
                &format!("cannot bind 127.0.0.1:{}: {error}", config.proxy_port),
            );
            None
        }
    }
}

/// Truncates the launchd log when it grows past a megabyte.
fn rotate_log() {
    if !crate::config::system_mode() {
        return;
    }
    let path = service::log_path();
    let Ok(metadata) = std::fs::metadata(&path) else {
        return;
    };
    if metadata.len() > 1_048_576
        && let Ok(file) = std::fs::OpenOptions::new().write(true).open(&path)
    {
        let _ = file.set_len(0);
    }
}

fn upstream_resolver() -> Option<std::net::SocketAddr> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_relay_is_retried_every_thirty_seconds() {
        assert!(plan_slot(None, 0));
        assert!(!plan_slot(None, 1));
        assert!(plan_slot(None, RETRY_TICKS));
    }
}
