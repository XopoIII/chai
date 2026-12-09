//! The long-running service: proxy, DNS relay and the routing plan.

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::Duration;

use crate::cli::Args;
use crate::commands::update;
use crate::config::Config;
use crate::dns::{self, DnsRelay};
use crate::egress;
use crate::planner::{Planning, plan_slot, settle_plan};
use crate::proxy::{Pins, Proxy};
use crate::service;
use crate::signals;
use crate::ui::Style;
use crate::web as browser;

const TICK: Duration = Duration::from_secs(1);
const REFRESH_TICKS: u32 = 300;

/// Long-running mode started by the platform service manager.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    let config = Config::load();
    if let Err(error) = crate::geo::configure(config.ecs_subnet.as_deref()) {
        style.warn("ecs", &error);
    }
    signals::install();
    rotate_log();
    service::cleanup_old_binary();
    style.banner("relay service");

    let relays = match &args.relay {
        Some(relay) => vec![relay.clone()],
        None => crate::relaylist::merged(&config),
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
        maintain_proxy(style, &config, &relays, &mut proxy, &mut routes, ticks);
        planning = settle_plan(
            style,
            &config,
            dns_port,
            planning,
            &mut resolver,
            &mut applied,
        );
        if planning.is_none() {
            planning = schedule_plan(style, &config, dns_port, &relays, resolver.as_ref(), ticks);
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

/// Keeps the CLI proxy running and refreshes its relay order.
fn maintain_proxy(
    style: &Style,
    config: &Config,
    relays: &[String],
    proxy: &mut Option<Proxy>,
    routes: &mut String,
    ticks: u32,
) {
    if proxy.is_none() {
        match healthy_pins(config, relays) {
            Some((pins, summary)) => {
                if let Some(started) = start_proxy(style, config, pins, &summary) {
                    *routes = summary;
                    *proxy = Some(started);
                }
            }
            None => style.warn("relay", "no relay passed the check; retrying"),
        }
    }
    if ticks.is_multiple_of(REFRESH_TICKS)
        && let Some(active) = proxy
        && let Some((pins, summary)) = healthy_pins(config, relays)
    {
        active.set_pins(pins);
        if summary != *routes {
            style.info("routes", &format!("refreshed · relay {summary}"));
            *routes = summary;
        }
    }
}

/// Starts a routing check when one is due and the port is free.
fn schedule_plan(
    style: &Style,
    config: &Config,
    port: u16,
    relays: &[String],
    resolver: Option<&DnsRelay>,
    ticks: u32,
) -> Option<Planning> {
    if !browser::supported() || !plan_slot(resolver, ticks) {
        return None;
    }
    if resolver.is_none() && !dns::available(port) {
        style.warn(
            "dns",
            &format!("127.0.0.1:{port} is busy; browser rules wait for it"),
        );
        return None;
    }
    Some(Planning::start(
        relays.to_vec(),
        config.clone(),
        config.direct_first,
    ))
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
