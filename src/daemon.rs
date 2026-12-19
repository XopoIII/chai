//! The long-running service: proxy, DNS relay and the routing plan.

use std::collections::BTreeSet;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::cli::Args;
use crate::commands::update;
use crate::config::Config;
use crate::dns::{self, DnsRelay};
use crate::planner::{Planning, plan_slot, settle_plan};
use crate::proxy::{Pins, Proxy};
use crate::route;
use crate::service;
use crate::signals;
use crate::ui::Style;
use crate::watch::{Reason, Watch};
use crate::web as browser;

mod refusal;
mod repatch;
mod rotate;

const TICK: Duration = Duration::from_secs(1);
const REFRESH_TICKS: u32 = 300;
/// How often the routed browser surfaces are probed between plans.
const WATCH_TICKS: u32 = 30;
/// Shortest gap between two failure-driven rebuilds.
const SWITCH_PAUSE: Duration = Duration::from_secs(30);
/// Shortest gap between two watchdog-driven rebuilds.
const WATCH_PAUSE: Duration = Duration::from_secs(60);
/// The same gap while the uplink is down: retry faster to catch the return.
const WATCH_DOWN_PAUSE: Duration = Duration::from_secs(15);

/// Long-running mode started by the platform service manager.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    rotate_log();
    // The Windows task runs without a console, so stdout goes nowhere. Mirror
    // every line to the service log instead, which `chai support` reads.
    #[cfg(windows)]
    let logged = if crate::config::system_mode() {
        style.with_log(&service::log_path()).ok()
    } else {
        None
    };
    #[cfg(windows)]
    let stamped = logged.as_ref().unwrap_or(style).stamped();
    #[cfg(not(windows))]
    let stamped = style.stamped();
    let style = &stamped;
    let config = Config::load();
    if let Err(error) = crate::geo::configure(config.ecs_subnet.as_deref()) {
        style.warn("ecs", &error);
    }
    signals::install();
    service::cleanup_old_binary();
    crate::config::harden_installed_system_dirs();
    style.banner("relay service");
    #[cfg(windows)]
    ensure_restart_task(style);
    let (relays, allow_smart, dns_port) = service_inputs(args, &config);
    let mut proxy: Option<Proxy> = None;
    let mut resolver: Option<DnsRelay> = restore_resolver(style, dns_port);
    let mut applied: BTreeSet<String> = BTreeSet::new();
    let mut planning: Option<Planning> = None;
    let mut announced: Option<String> = None;
    let mut routes = String::new();
    let mut ticks: u32 = 0;
    let mut failures = 0;
    let mut switched: Option<Instant> = None;
    let mut watch = Watch::default();
    let mut watched: Option<Instant> = None;
    let mut last_update_check: Option<Instant> = None;
    let mut antigravity_logs = crate::logs::Monitor::new();
    let mut rotation = rotate::Rotation::default();
    let mut repatch = repatch::Watch::default();

    loop {
        if signals::stopped() {
            break;
        }
        ensure_alive(style, &mut proxy, &mut resolver);
        refresh_upstream(style, resolver.as_ref(), ticks);
        let mut switch = switch_due(proxy.as_ref(), &mut failures, &mut switched);
        if switch && rotation.on_failures(style, &config, proxy.as_ref()) {
            switch = false;
        }
        let fallback = refusal::due(
            style,
            &config,
            proxy.as_ref(),
            &mut rotation,
            &mut antigravity_logs,
            ticks,
        );
        let failed = watch_failed(&mut watch, ticks, config.timeout);
        let broken = !failed.is_empty();
        let down = broken && crate::planner::held_for(&crate::config::data_dir()).is_some();
        let rebuild = switch || fallback || watch_due(broken, down, &mut watched);
        if rebuild && broken {
            style.warn("watch", &format!("{}; rebuilding", describe_watch(&failed)));
        }
        maintain_proxy(
            style,
            &config,
            &relays,
            allow_smart,
            rebuild,
            &mut proxy,
            &mut routes,
            ticks,
        );
        planning = settle_plan(
            style,
            &config,
            dns_port,
            planning,
            &mut resolver,
            &mut applied,
            &mut watch,
            proxy.as_ref(),
        );
        if planning.is_none() {
            planning = schedule_plan(
                style,
                &config,
                dns_port,
                &relays,
                resolver.as_ref(),
                ticks,
                rebuild,
            );
        }

        repatch::due(style, &mut repatch, ticks);
        update_checkpoint(style, &config, &mut announced, &mut last_update_check);
        ticks = ticks.wrapping_add(1);
        sleep(TICK);
    }

    shutdown(style, resolver, proxy)
}

/// Stops the listeners and restores the browser resolver files.
fn shutdown(style: &Style, resolver: Option<DnsRelay>, proxy: Option<Proxy>) -> ExitCode {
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

/// Probes the watch on its tick and returns the groups that failed.
fn watch_failed(watch: &mut Watch, ticks: u32, timeout: u64) -> Vec<(&'static str, Reason)> {
    if ticks.is_multiple_of(WATCH_TICKS) {
        watch.broken(timeout)
    } else {
        Vec::new()
    }
}

/// Formats failed groups for the service log.
fn describe_watch(failed: &[(&'static str, Reason)]) -> String {
    failed
        .iter()
        .map(|(anchor, reason)| format!("{anchor}: {}", reason.label()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Runs the periodic update check when its interval elapsed.
fn update_checkpoint(
    style: &Style,
    config: &Config,
    announced: &mut Option<String>,
    last: &mut Option<Instant>,
) {
    if last.is_none_or(|at| at.elapsed() >= Duration::from_secs(600)) {
        update_tick(style, config, announced);
        *last = Some(Instant::now());
    }
}

/// Keeps the CLI proxy running and refreshes its relay order.
#[expect(
    clippy::too_many_arguments,
    reason = "the service loop passes its state explicitly instead of sharing it"
)]
fn maintain_proxy(
    style: &Style,
    config: &Config,
    relays: &[String],
    allow_smart: bool,
    rebuild: bool,
    proxy: &mut Option<Proxy>,
    routes: &mut String,
    ticks: u32,
) {
    if proxy.is_none() {
        match healthy_pins(config, relays, allow_smart) {
            Some((pins, summary)) => {
                if let Some(started) = start_proxy(style, config, pins, &summary) {
                    *routes = summary;
                    *proxy = Some(started);
                }
            }
            None => style.warn("relay", "no relay passed the check; retrying"),
        }
    }
    if (rebuild || ticks.is_multiple_of(REFRESH_TICKS))
        && let Some(active) = proxy
        && let Some((pins, summary)) = healthy_pins(config, relays, allow_smart)
    {
        active.set_pins(pins);
        if summary != *routes {
            style.info("routes", &format!("refreshed · relay {summary}"));
            *routes = summary;
        }
    }
}

/// True when live connections saw a failure worth acting on.
///
/// A relay that accepts TCP and then stays silent only shows up in the tunnel,
/// so the service rebuilds the routing table when real traffic reports one,
/// instead of waiting for the five-minute check.
fn switch_due(proxy: Option<&Proxy>, failures: &mut u64, switched: &mut Option<Instant>) -> bool {
    let Some(active) = proxy else {
        return false;
    };
    let seen = active.failures();
    if seen <= *failures {
        return false;
    }
    *failures = seen;
    let pause = switched.is_none_or(|at| at.elapsed() >= SWITCH_PAUSE);
    if pause {
        *switched = Some(Instant::now());
    }
    pause
}

/// True when the watchdog should rebuild now, at most once per pause.
///
/// While the last plan found nothing the uplink is down, so the watchdog
/// retries faster to catch the moment the network comes back.
fn watch_due(broken: bool, down: bool, last: &mut Option<Instant>) -> bool {
    if !broken {
        return false;
    }
    let pause = if down { WATCH_DOWN_PAUSE } else { WATCH_PAUSE };
    let ready = last.is_none_or(|at| at.elapsed() >= pause);
    if ready {
        *last = Some(Instant::now());
    }
    ready
}

/// Re-reads the resolver the network uses, so a VPN or Wi-Fi change is picked
/// up without restarting the service.
fn refresh_upstream(style: &Style, resolver: Option<&DnsRelay>, ticks: u32) {
    if !ticks.is_multiple_of(WATCH_TICKS) {
        return;
    }
    let Some(active) = resolver else {
        return;
    };
    let upstream = crate::planner::upstream_resolver();
    if upstream != active.upstream() {
        active.set_upstream(upstream);
        style.info(
            "dns",
            &format!(
                "upstream {}",
                upstream.map_or_else(|| "system".to_owned(), |address| address.to_string())
            ),
        );
    }
}

/// Adds the task that restarts the service to an install made by an older
/// release, without touching the running task.
#[cfg(windows)]
fn ensure_restart_task(style: &Style) {
    if crate::config::system_mode()
        && let Err(error) = crate::task::ensure()
    {
        style.warn("restart", &error);
    }
}

/// Opens the DNS relay from the last verified rules while the first plan runs.
///
/// System DNS rules for routed names point at `127.0.0.1:<port>`; after a
/// restart or network change the first plan can take a while or time out, and
/// without a listener those names would all fail to resolve until it succeeds.
fn restore_resolver(style: &Style, port: u16) -> Option<DnsRelay> {
    let rules = crate::planner::saved_rules()?;
    match dns::start(port, rules, crate::planner::upstream_resolver()) {
        Ok(relay) => {
            style.ok("dns", &format!("127.0.0.1:{port} · last good rules"));
            Some(relay)
        }
        Err(error) => {
            style.warn("dns", &format!("cannot bind 127.0.0.1:{port}: {error}"));
            None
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
    force: bool,
) -> Option<Planning> {
    if !browser::supported() || !(force || plan_slot(resolver, ticks)) {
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

/// Builds the CLI routing table: a provider relay first, then the configured ones.
fn healthy_pins(config: &Config, relays: &[String], allow_smart: bool) -> Option<(Pins, String)> {
    let host = config
        .hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".to_owned());
    let route = route::candidates(config, &host, relays, allow_smart);
    let ordered = route.addresses();
    if ordered.is_empty() {
        return None;
    }
    let oauth_ordered = route::oauth_addresses(config, &ordered, config.timeout);
    let pins = route::pins_with_oauth(config, &ordered, &oauth_ordered);
    Some((pins, ordered.join(", ")))
}

/// Relays, Smart DNS permission and the DNS port the service starts with.
fn service_inputs(args: &Args, config: &Config) -> (Vec<String>, bool, u16) {
    let relays = match &args.relay {
        Some(relay) => vec![relay.clone()],
        None => crate::relaylist::live(config),
    };
    // An explicit --relay is a deliberate choice; only the default path may
    // fall back to a Smart DNS provider.
    (relays, args.relay.is_none(), args.port.unwrap_or(53))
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
            Err(error) => {
                style.warn("update", &error);
                update::note_failure(&error);
            }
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
    match Proxy::start_on(config.proxy_port, pins, config.wsl_token.clone()) {
        Ok(started) => {
            started.set_fail_closed(config.fail_closed);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_connection_asks_for_one_switch_per_pause() {
        let proxy = Proxy::start(Pins::new()).unwrap();
        let mut failures = 0;
        let mut switched = None;
        assert!(!switch_due(Some(&proxy), &mut failures, &mut switched));
        proxy.record_failure("45.131.64.204");
        assert!(switch_due(Some(&proxy), &mut failures, &mut switched));
        proxy.record_failure("45.131.64.204");
        assert!(!switch_due(Some(&proxy), &mut failures, &mut switched));
    }

    #[test]
    fn without_a_proxy_there_is_nothing_to_switch() {
        let mut failures = 0;
        let mut switched = None;
        assert!(!switch_due(None, &mut failures, &mut switched));
    }

    #[test]
    fn a_broken_surface_rebuilds_at_most_once_per_pause() {
        let mut last = None;
        assert!(!watch_due(false, false, &mut last));
        assert!(watch_due(true, false, &mut last));
        assert!(!watch_due(true, false, &mut last));
    }

    #[test]
    fn a_down_uplink_also_rate_limits_the_retry() {
        let mut last = None;
        assert!(watch_due(true, true, &mut last));
        assert!(!watch_due(true, true, &mut last));
    }
}
