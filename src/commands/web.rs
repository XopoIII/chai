//! `chai web`: browser access through a scoped DNS relay.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

use crate::cli::Args;
use crate::config::Config;
use crate::dns;
use crate::plan::{self, GroupStatus, Plan};
use crate::signals;
use crate::ui::{self, Style};
use crate::web;

const POLL: Duration = Duration::from_millis(200);

/// Plans or applies browser rules and reports what works.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    let config = Config::load();
    if let Err(error) = crate::geo::configure(config.ecs_subnet.as_deref()) {
        style.warn("ecs", &error);
    }
    Config::write_default_if_missing();
    style.banner("browser access through a scoped DNS relay");

    if !web::supported() && !args.dry_run {
        style.err(
            "platform",
            "browser rules need macOS, Windows or systemd-resolved on Linux",
        );
        style.hint("`chai web --dry-run` still validates relays on any platform");
        return ExitCode::from(1);
    }
    if args.persist && !args.dry_run && !crate::service::is_active() {
        style.err(
            "persist",
            "the rules would point at 127.0.0.1:53 with nothing listening",
        );
        style.hint("install the service first: `chai install`, or drop --persist");
        return ExitCode::from(1);
    }

    let group = args.group.as_deref().and_then(web::group);
    if group.is_none()
        && let Some(name) = args.group.as_deref()
    {
        style.err("group", &format!("unknown group: {name}"));
        style.hint(&format!("use one of {}", web::group_names().join(", ")));
        return ExitCode::from(2);
    }

    let relays = match &args.relay {
        Some(relay) => vec![relay.clone()],
        None => crate::relaylist::live(&config),
    };

    if group.is_none() && !args.dry_run && crate::service::is_active() && web::applied_count() > 0 {
        style.ok(
            "service",
            "the background service already provides browser access",
        );
        style.info(
            "rules",
            &format!("{} routed through chai", ui::domains(web::applied_count())),
        );
        return ExitCode::SUCCESS;
    }

    let plan = ui::spin(style, "checking browser surfaces", || {
        plan::plan(&relays, &config, config.direct_first)
    });
    plan::panel(style, "chai web", &plan);
    if plan.timed_out {
        style.warn(
            "plan",
            "the check ran out of time; network may be slow or down",
        );
    }
    let Plan {
        mut statuses,
        mut rules,
        mut domains,
        skipped,
        direct,
        throttled,
        ..
    } = plan;
    if let Some(group) = group {
        // The plan still measures every surface, because a body has to answer
        // for the whole machine; only what gets written is narrowed.
        statuses.retain(|status| status.name == group.name);
        rules.retain(|domain, _| group.domains.iter().any(|known| known == domain));
        domains.retain(|domain| group.domains.iter().any(|known| known == domain));
        style.info(
            "group",
            &format!("{} · {}", group.name, ui::domains(domains.len())),
        );
    }
    report_gaps(style, args, &skipped, &direct, &throttled);
    if rules.is_empty() {
        style.err(
            "relays",
            "none of the configured relays serves a browser group",
        );
        style.hint("try another relay: chai web --relay <ip>");
        return ExitCode::from(1);
    }

    if args.dry_run {
        return dry_run(style, &rules, &statuses, &domains, &throttled);
    }

    if !web::is_root() {
        return elevate(style, args);
    }

    if args.persist {
        return persist(style, args, rules, domains);
    }
    apply(style, args, rules, domains)
}

/// Writes the rules and leaves them: the service keeps answering on port 53.
///
/// A foreground relay is not started on purpose. It could not bind 53 while the
/// service owns it, and it would die with this process anyway.
fn persist(
    style: &Style,
    args: &Args,
    rules: BTreeMap<String, Vec<Ipv4Addr>>,
    domains: BTreeSet<String>,
) -> ExitCode {
    let anchor = rules
        .keys()
        .next()
        .cloned()
        .unwrap_or_else(|| "gemini.google.com".to_owned());
    match web::apply(&domains, args.force) {
        Ok(count) => {
            style.ok("resolver", &format!("{count} files written"));
            if web::registered(&anchor) {
                style.ok("system dns", &format!("{anchor} -> 127.0.0.1"));
            } else {
                style.warn(
                    "system dns",
                    &format!("{anchor} is not routed to 127.0.0.1 yet; flush the cache"),
                );
            }
        }
        Err(error) => {
            style.err("resolver", &error);
            if error.contains("another tool") {
                style.hint(
                    "an existing rule is not ours; remove it or re-run with --force (the old file is backed up)",
                );
            }
            return ExitCode::from(1);
        }
    }
    web::flush_cache();
    style.ok(
        "persist",
        "the rules stay after exit; `chai revert` removes them",
    );
    ExitCode::SUCCESS
}

/// Reports the domains that stay direct and the ones that stalled.
fn report_gaps(
    style: &Style,
    args: &Args,
    skipped: &[String],
    direct: &[String],
    throttled: &[String],
) {
    if !skipped.is_empty() {
        style.info(
            "skipped",
            &format!(
                "{} not served by the relay; left direct",
                ui::domains(skipped.len())
            ),
        );
        if args.verbose {
            style.info("list", &skipped.join(", "));
        }
    }
    if !direct.is_empty() {
        style.info(
            "direct",
            &format!(
                "{} reachable directly; left alone",
                ui::domains(direct.len())
            ),
        );
        if args.verbose {
            style.info("list", &direct.join(", "));
        }
    }
    if !throttled.is_empty() {
        style.warn(
            "throttled",
            &format!(
                "{} answered and then stalled; that looks like network throttling",
                ui::domains(throttled.len())
            ),
        );
        if args.verbose {
            style.info("list", &throttled.join(", "));
        }
    }
}

fn dry_run(
    style: &Style,
    rules: &BTreeMap<String, Vec<Ipv4Addr>>,
    statuses: &[GroupStatus],
    domains: &BTreeSet<String>,
    throttled: &[String],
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
        match dns::query_aaaa(relay.port, status.anchor) {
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
    if !throttled.is_empty() {
        style.warn(
            "throttled",
            &format!(
                "{} stopped after a few bytes; this looks like throttling",
                ui::domains(throttled.len())
            ),
        );
    }
    relay.stop();
    style.ok(
        "dry run",
        &format!(
            "no system files changed · {} would be written",
            ui::domains(domains.len())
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
    if args.persist {
        command.arg("--persist");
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
    rules: BTreeMap<String, Vec<Ipv4Addr>>,
    domains: BTreeSet<String>,
) -> ExitCode {
    let port = args.port.unwrap_or(53);
    let anchor = rules
        .keys()
        .next()
        .cloned()
        .unwrap_or_else(|| "gemini.google.com".to_owned());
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
            if web::registered(&anchor) {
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
    style.ok("dns", &format!("127.0.0.1:{}", relay.port));
    style.info("browser", "disable secure DNS; HTTP/3 needs relay support");
    style.info("stop", "Ctrl-C restores the previous resolver state");
    style.blank();

    loop {
        if signals::stopped() {
            break;
        }
        crate::daemon::delivery::report(style, Some(&relay));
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
    crate::environment::port_owner(port)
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
