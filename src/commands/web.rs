//! `chai web`: browser access through a scoped DNS relay.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

use crate::cli::Args;
use crate::config::Config;
use crate::dns;
use crate::egress;
use crate::signals;
use crate::ui::Style;
use crate::web;

const POLL: Duration = Duration::from_millis(200);

pub(crate) struct GroupStatus {
    pub(crate) name: &'static str,
    pub(crate) anchor: &'static str,
    pub(crate) domains: &'static [&'static str],
    pub(crate) address: Option<Ipv4Addr>,
    pub(crate) latency_ms: u128,
    pub(crate) error: Option<String>,
    pub(crate) usable: usize,
}

/// Everything the browser path needs: per-group health and the DNS rules.
pub(crate) struct Plan {
    pub(crate) statuses: Vec<GroupStatus>,
    pub(crate) rules: BTreeMap<String, Vec<Ipv4Addr>>,
    pub(crate) domains: BTreeSet<String>,
    pub(crate) skipped: Vec<String>,
}

/// Probes every group anchor, then every domain, and keeps what the relay serves.
///
/// A domain that the relay cannot serve is left alone: routing it there would
/// break a name that may work directly.
pub(crate) fn plan(relays: &[String], timeout: u64) -> Plan {
    let mut statuses = evaluate_groups(relays, timeout);
    let mut rules: BTreeMap<String, Vec<Ipv4Addr>> = BTreeMap::new();
    let mut domains: BTreeSet<String> = BTreeSet::new();
    let mut skipped: Vec<String> = Vec::new();
    for status in &mut statuses {
        let Some(address) = status.address else {
            continue;
        };
        let usable = reachable(address, status.domains, timeout.min(6));
        status.usable = usable.len();
        let keep: BTreeSet<&str> = usable.iter().map(String::as_str).collect();
        for domain in status.domains {
            if keep.contains(domain) {
                rules.insert((*domain).to_owned(), vec![address]);
                domains.insert((*domain).to_owned());
            } else {
                skipped.push((*domain).to_owned());
            }
        }
    }
    for suffix in crate::geo::SUFFIXES {
        domains.insert((*suffix).to_owned());
    }
    Plan {
        statuses,
        rules,
        domains,
        skipped,
    }
}

/// Probes each domain through the relay in parallel; the relay must answer TLS.
fn reachable(address: Ipv4Addr, domains: &[&str], timeout: u64) -> Vec<String> {
    let relay = address.to_string();
    let found = std::sync::Mutex::new(Vec::new());
    let chunk = domains.len().div_ceil(8).max(1);
    std::thread::scope(|scope| {
        for slice in domains.chunks(chunk) {
            scope.spawn(|| collect(slice, &relay, timeout, &found));
        }
    });
    found.into_inner().unwrap_or_default()
}

fn collect(slice: &[&str], relay: &str, timeout: u64, found: &std::sync::Mutex<Vec<String>>) {
    let local: Vec<String> = slice
        .iter()
        .filter(|domain| egress::probe(relay, domain, timeout).ok)
        .map(|domain| (*domain).to_owned())
        .collect();
    if let Ok(mut all) = found.lock() {
        all.extend(local);
    }
}

/// Plans or applies browser rules and reports what works.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    let config = Config::load();
    Config::write_default_if_missing();
    style.banner("browser access through a scoped DNS relay");

    if !web::supported() && !args.dry_run {
        style.err(
            "platform",
            "browser rules are only implemented for macOS in this build",
        );
        style.hint("`chai web --dry-run` still validates relays on any platform");
        return ExitCode::from(1);
    }

    let relays = match &args.relay {
        Some(relay) => vec![relay.clone()],
        None => config.relays.clone(),
    };

    if !args.dry_run && crate::service::is_active() && web::applied_count() > 0 {
        style.ok(
            "service",
            "the background service already provides browser access",
        );
        style.info(
            "rules",
            &format!("{} domains are routed through chai", web::applied_count()),
        );
        return ExitCode::SUCCESS;
    }

    let Plan {
        statuses,
        rules,
        domains,
        skipped,
    } = plan(&relays, config.timeout);

    show_panel(style, &statuses, domains.len());
    if !skipped.is_empty() {
        style.info(
            "skipped",
            &format!(
                "{} domains the relay does not serve are left direct",
                skipped.len()
            ),
        );
        if args.verbose {
            style.info("list", &skipped.join(", "));
        }
    }
    if rules.is_empty() {
        style.err(
            "relays",
            "none of the configured relays serves a browser group",
        );
        style.hint("try another relay: chai web --relay <ip>");
        return ExitCode::from(1);
    }

    if args.dry_run {
        return dry_run(style, &rules, &statuses, &domains);
    }

    if !web::is_root() {
        return elevate(style, args);
    }

    apply(style, args, &statuses, rules, domains)
}

fn evaluate_groups(relays: &[String], timeout: u64) -> Vec<GroupStatus> {
    let mut statuses = Vec::new();
    for group in web::GROUPS {
        let mut best: Option<(Ipv4Addr, u128)> = None;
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
            if best
                .as_ref()
                .is_none_or(|(_, latency)| probe.latency_ms < *latency)
            {
                best = Some((address, probe.latency_ms));
            }
        }
        statuses.push(GroupStatus {
            name: group.name,
            anchor: group.anchor,
            domains: group.domains,
            address: best.as_ref().map(|(address, _)| *address),
            latency_ms: best.as_ref().map_or(0, |(_, latency)| *latency),
            error: best
                .is_none()
                .then(|| format!("{}: {last_error}", group.anchor)),
            usable: 0,
        });
    }
    statuses
}

fn show_panel(style: &Style, statuses: &[GroupStatus], domains: usize) {
    let mut rows: Vec<(char, &str, String)> = Vec::new();
    for status in statuses {
        match status.address {
            Some(address) => rows.push((
                'o',
                status.name,
                format!(
                    "{} of {} domains · {address} · {} ms",
                    status.usable,
                    status.domains.len(),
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
    style.panel("chai web", &borrowed);
}

fn dry_run(
    style: &Style,
    rules: &BTreeMap<String, Vec<Ipv4Addr>>,
    statuses: &[GroupStatus],
    domains: &BTreeSet<String>,
) -> ExitCode {
    let relay = match dns::start(0, rules.clone(), None) {
        Ok(relay) => relay,
        Err(error) => {
            style.err("dns", &error.to_string());
            return ExitCode::from(1);
        }
    };
    let mut failures = 0;
    for status in statuses.iter().filter(|status| status.address.is_some()) {
        match dns::query(relay.port, status.anchor) {
            Some(addresses) if !addresses.is_empty() => style.ok(
                &format!("dns {}", status.anchor),
                &addresses
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            _ => {
                style.err(&format!("dns {}", status.anchor), "no A record");
                failures += 1;
            }
        }
        match dns::query_type(relay.port, status.anchor, dns::TYPE_AAAA) {
            Some(addresses) if addresses.is_empty() => style.ok(
                &format!("dns {} AAAA", status.anchor),
                "empty: clients stay on the IPv4 relay",
            ),
            _ => {
                style.err(
                    &format!("dns {} AAAA", status.anchor),
                    "IPv6 leaked through the relay",
                );
                failures += 1;
            }
        }
    }
    for suffix in crate::geo::SUFFIXES {
        let probe = format!("tr.{suffix}");
        match dns::query(relay.port, &probe) {
            Some(addresses) if !addresses.is_empty() => style.ok(
                &format!("dns {probe}"),
                &format!(
                    "{} (ECS)",
                    addresses
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ),
            _ => style.warn(
                &format!("dns {probe}"),
                "no answer with a client subnet; images may not load",
            ),
        }
    }
    relay.stop();
    style.ok(
        "dry run",
        &format!(
            "no system files changed · {} domains would be written",
            domains.len()
        ),
    );
    if failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

#[cfg(not(windows))]
fn elevate(style: &Style, args: &Args) -> ExitCode {
    let Ok(executable) = std::env::current_exe() else {
        style.err("sudo", "cannot resolve the current executable");
        return ExitCode::from(1);
    };
    let mut command = std::process::Command::new("sudo");
    command.arg("--").arg(executable).arg("web");
    if let Some(relay) = &args.relay {
        command.arg("--relay").arg(relay);
    }
    if let Some(port) = args.port {
        command.arg("--port").arg(port.to_string());
    }
    if args.force {
        command.arg("--force");
    }
    command.arg("--yes");
    style.info("sudo", "requesting administrator rights for /etc/resolver");
    match command.status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(error) => {
            style.err("sudo", &error.to_string());
            ExitCode::from(1)
        }
    }
}

#[cfg(windows)]
fn elevate(style: &Style, _args: &Args) -> ExitCode {
    style.err("admin", "browser rules need administrator rights");
    style.hint("run `chai web` from an elevated terminal, or `chai install` once");
    ExitCode::from(1)
}

fn apply(
    style: &Style,
    args: &Args,
    statuses: &[GroupStatus],
    rules: BTreeMap<String, Vec<Ipv4Addr>>,
    domains: BTreeSet<String>,
) -> ExitCode {
    let port = args.port.unwrap_or(53);
    let relay = match dns::start(port, rules, upstream_resolver()) {
        Ok(relay) => relay,
        Err(error) => {
            style.err("dns", &format!("cannot bind 127.0.0.1:{port}: {error}"));
            if let Some(owner) = port_owner(port) {
                style.info("owner", &owner);
            }
            style.hint("stop the other DNS relay (for example ag_dns) and retry");
            return ExitCode::from(1);
        }
    };

    match web::apply(&domains, args.force) {
        Ok(count) => {
            style.ok("resolver", &format!("{count} files written"));
            let anchor = statuses
                .iter()
                .find(|status| status.address.is_some())
                .map_or("gemini.google.com", |status| status.anchor);
            if web::registered(anchor) {
                style.ok("system dns", &format!("{anchor} -> 127.0.0.1"));
            } else {
                style.warn(
                    "system dns",
                    &format!("{anchor} is not routed to 127.0.0.1 yet; flush the cache"),
                );
            }
        }
        Err(error) => {
            relay.stop();
            style.err("resolver", &error);
            if error.contains("another tool") {
                style.hint(
                    "an existing rule is not ours; remove it or re-run with --force (the old file is backed up)",
                );
            }
            return ExitCode::from(1);
        }
    }

    signals::install();
    show_panel(style, statuses, domains.len());
    style.ok("dns", &format!("127.0.0.1:{}", relay.port));
    style.info("browser", "disable secure DNS; HTTP/3 needs relay support");
    style.info("stop", "Ctrl-C restores the previous resolver state");
    println!();

    loop {
        if signals::stopped() {
            break;
        }
        sleep(POLL);
    }

    relay.stop();
    match web::revert() {
        Ok(paths) => {
            style.ok(
                "cleanup",
                &format!("{} resolver files restored", paths.len()),
            );
            web::flush_cache();
        }
        Err(error) => style.err("cleanup", &error),
    }
    ExitCode::SUCCESS
}

#[cfg(unix)]
fn port_owner(port: u16) -> Option<String> {
    use std::process::Command;
    let output = Command::new("lsof")
        .args(["-nP", &format!("-iUDP:{port}")])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = text
        .lines()
        .skip(1)
        .filter(|line| !line.trim().is_empty())
        .take(3)
        .collect();
    if lines.is_empty() {
        return None;
    }
    Some(lines.join(" | "))
}

#[cfg(not(unix))]
fn port_owner(_port: u16) -> Option<String> {
    None
}

fn upstream_resolver() -> Option<std::net::SocketAddr> {
    use std::net::{IpAddr, SocketAddr};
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
