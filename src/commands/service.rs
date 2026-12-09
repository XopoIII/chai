//! `chai service`: control the background relay and run it.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

use crate::cli::Args;
use crate::commands::status;
use crate::commands::update;
use crate::commands::web;
use crate::config::Config;
use crate::dns::{self, DnsRelay};
use crate::egress;
use crate::proxy::{Pins, Proxy};
use crate::service;
use crate::signals;
use crate::ui::Style;
use crate::web as browser;

const TICK: Duration = Duration::from_secs(1);
const RETRY_TICKS: u32 = 30;
const REFRESH_TICKS: u32 = 300;

/// Dispatches the service subcommands.
pub(crate) fn run(style: &Style, action: Option<&str>, args: &Args) -> ExitCode {
    match action.unwrap_or("status") {
        "status" => {
            status::show(style);
            ExitCode::SUCCESS
        }
        "start" => control(style, "start", service::start),
        "stop" => {
            let code = control(style, "stop", service::stop);
            if code == ExitCode::SUCCESS {
                style.warn(
                    "shell",
                    "new terminals still export the chai proxy; start it again or run `chai uninstall`",
                );
            }
            code
        }
        "restart" => control(style, "restart", restart),
        "run" => daemon(style, args),
        other => {
            style.err("service", &format!("unknown action: {other}"));
            style.hint("use status, start, stop, restart or run");
            ExitCode::from(2)
        }
    }
}

fn restart() -> Result<(), String> {
    service::stop()?;
    service::wait_until_inactive();
    service::start()
}

/// Runs a control action, escalating to root when the platform needs it.
fn control(style: &Style, verb: &str, action: fn() -> Result<(), String>) -> ExitCode {
    if !service::is_root() {
        return elevate(style, verb);
    }
    report(style, verb, action())
}

#[cfg(not(windows))]
fn elevate(style: &Style, verb: &str) -> ExitCode {
    let Ok(executable) = std::env::current_exe() else {
        style.err("sudo", "cannot resolve the current executable");
        return ExitCode::from(1);
    };
    style.info("sudo", "the service manager needs administrator rights");
    match std::process::Command::new("sudo")
        .arg("--")
        .arg(executable)
        .arg("service")
        .arg(verb)
        .status()
    {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(error) => {
            style.err("sudo", &error.to_string());
            ExitCode::from(1)
        }
    }
}

#[cfg(windows)]
fn elevate(style: &Style, _verb: &str) -> ExitCode {
    style.err("admin", "the service manager needs administrator rights");
    style.hint("run this from an elevated terminal");
    ExitCode::from(1)
}

fn report(style: &Style, verb: &str, result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => {
            style.ok("service", verb);
            ExitCode::SUCCESS
        }
        Err(error) => {
            style.err("service", &error);
            if !service::is_installed() {
                style.hint("install it first: sudo chai install");
            }
            ExitCode::from(1)
        }
    }
}

/// Long-running mode started by the platform service manager.
fn daemon(style: &Style, args: &Args) -> ExitCode {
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
        if resolver.is_none() && browser::supported() && ticks.is_multiple_of(RETRY_TICKS) {
            resolver = start_resolver(style, &config, &relays, dns_port);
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

/// Probes the relays and builds the routing table for the pinned hosts.
fn healthy_pins(config: &Config, relays: &[String]) -> Option<(Pins, String)> {
    let host = config
        .hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".to_owned());
    let mut healthy: Vec<_> = relays
        .iter()
        .map(|relay| egress::probe(relay, &host, config.timeout))
        .filter(|probe| probe.ok)
        .collect();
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

fn start_resolver(
    style: &Style,
    config: &Config,
    relays: &[String],
    port: u16,
) -> Option<DnsRelay> {
    if !dns::available(port) {
        style.warn(
            "dns",
            &format!("127.0.0.1:{port} is busy; browser rules wait for it"),
        );
        return None;
    }
    let plan = web::plan(relays, config.timeout);
    if plan.rules.is_empty() {
        style.warn("browser", "no relay serves a browser group; retrying");
        return None;
    }
    let relay = match dns::start(port, plan.rules, upstream_resolver()) {
        Ok(relay) => relay,
        Err(error) => {
            style.warn("dns", &format!("cannot bind 127.0.0.1:{port}: {error}"));
            return None;
        }
    };
    match browser::apply_lenient(&plan.domains) {
        Ok(report) => {
            style.ok(
                "resolver",
                &format!(
                    "{} files written, {} left alone, {} domains not served by the relay",
                    report.written,
                    report.skipped.len(),
                    plan.skipped.len()
                ),
            );
            if !plan.skipped.is_empty() {
                style.info("direct", &plan.skipped.join(", "));
            }
            if let Some(first) = report.skipped.first() {
                style.info("foreign", &format!("{first} belongs to another tool"));
            }
        }
        Err(error) => {
            relay.stop();
            style.err("resolver", &error);
            return None;
        }
    }
    let anchor = plan
        .statuses
        .iter()
        .find(|status| status.address.is_some())
        .map_or("gemini.google.com", |status| status.anchor);
    if browser::registered(anchor) {
        style.ok("system dns", &format!("{anchor} -> 127.0.0.1"));
    } else {
        style.warn("system dns", &format!("{anchor} is not routed yet"));
    }
    style.ok("dns", &format!("127.0.0.1:{port}"));
    Some(relay)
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
