//! `chai` default command: preflight, start the proxy, run `agy`.

use std::collections::BTreeMap;
use std::process::{Command as Process, ExitCode, ExitStatus, Stdio};
use std::sync::atomic::Ordering;

use crate::cli::Args;
use crate::config::Config;
use crate::egress::{self, RelayCheck};
use crate::journal;
use crate::provider::{self, Agy};
use crate::proxy::Proxy;
use crate::ui::Style;

/// Runs the whole session: checks, proxy, child process, cleanup.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    let config = Config::load();
    Config::write_default_if_missing();
    style.banner("Antigravity CLI through a session proxy");

    let agy = match provider::detect_agy() {
        Ok(agy) => agy,
        Err(error) => {
            style.err("agy", &error);
            style.hint("install Antigravity CLI and try again");
            return ExitCode::from(1);
        }
    };
    report_agy(style, &agy);
    recover_journal(style);

    let proxy = match start_proxy(style, args, &config) {
        Ok(proxy) => proxy,
        Err(code) => return code,
    };

    if proxy.is_some() {
        style.info("session", "agy starts here; Ctrl-C stops everything");
    }
    println!();

    let status = launch(args, &config, &agy, proxy.as_ref());
    let connections = proxy
        .as_ref()
        .map_or(0, |active| active.connections.load(Ordering::Relaxed));
    if let Some(active) = &proxy {
        active.stop();
    }
    println!();
    report(style, status, connections, proxy.is_some())
}

fn report_agy(style: &Style, agy: &Agy) {
    style.ok(
        "agy",
        &format!(
            "v{} · {:.0} MB · {}",
            agy.version,
            agy.size as f64 / 1_000_000.0,
            agy.path.display()
        ),
    );
}

fn recover_journal(style: &Style) {
    if journal::is_dirty() {
        style.warn(
            "journal",
            "unfinished changes found; restoring before start",
        );
        let _ = journal::restore_all();
    }
}

fn start_proxy(style: &Style, args: &Args, config: &Config) -> Result<Option<Proxy>, ExitCode> {
    if args.no_proxy {
        style.info("proxy", "disabled by --no-proxy");
        return Ok(None);
    }
    if !provider::has_cmd("curl") {
        style.err("curl", "required for relay checks but missing");
        return Err(ExitCode::from(1));
    }

    let relays = match &args.relay {
        Some(relay) => vec![relay.clone()],
        None => config.relays.clone(),
    };
    let host = config
        .hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".to_owned());
    let mut healthy = probe_relays(style, &relays, &host, config.timeout);

    if healthy.is_empty() {
        style.err("relay", "no relay passed the check");
        style.hint("pass a working address: chai --relay <ip>");
        return Err(ExitCode::from(1));
    }

    healthy.sort_by_key(|check| check.latency_ms);
    let ordered: Vec<String> = healthy.into_iter().map(|check| check.ip).collect();
    let mut pins = BTreeMap::new();
    for name in &config.hosts {
        pins.insert(name.to_ascii_lowercase(), ordered.clone());
    }

    match Proxy::start(pins) {
        Ok(started) => {
            style.ok("proxy", &started.url());
            if args.verbose {
                style.info("routes", &config.hosts.join(", "));
            }
            Ok(Some(started))
        }
        Err(error) => {
            style.err("proxy", &error.to_string());
            Err(ExitCode::from(1))
        }
    }
}

fn probe_relays(style: &Style, relays: &[String], host: &str, timeout: u64) -> Vec<RelayCheck> {
    let mut healthy = Vec::new();
    for address in relays {
        let probe = egress::probe(address, host, timeout);
        if probe.ok {
            style.ok(
                "relay",
                &format!("{} · TLS ok · {} ms", probe.ip, probe.latency_ms),
            );
            healthy.push(probe);
        } else {
            style.warn(
                "relay",
                &format!(
                    "{} · {}",
                    probe.ip,
                    probe
                        .error
                        .unwrap_or_else(|| format!("HTTP {}", probe.code))
                ),
            );
        }
    }
    healthy
}

fn launch(
    args: &Args,
    config: &Config,
    agy: &Agy,
    proxy: Option<&Proxy>,
) -> std::io::Result<ExitStatus> {
    let mut child = Process::new(&agy.path);
    child.args(&args.passthrough);
    apply_environment(&mut child, config, proxy);
    child
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    child.status()
}

fn apply_environment(child: &mut Process, config: &Config, proxy: Option<&Proxy>) {
    if let Some(active) = proxy {
        let url = active.url();
        for key in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            child.env(key, &url);
        }
        for key in ["NO_PROXY", "no_proxy"] {
            child.env(key, "localhost,127.0.0.1,::1");
        }
    }
    if std::env::var_os("CLOUD_CODE_URL").is_none()
        && let Some(url) = &config.cloud_code_url
    {
        child.env("CLOUD_CODE_URL", url);
    }
}

fn report(
    style: &Style,
    status: std::io::Result<ExitStatus>,
    connections: u64,
    had_proxy: bool,
) -> ExitCode {
    match status {
        Ok(code) => {
            let value = code.code().unwrap_or(-1);
            style.ok("agy", &format!("exited with code {value}"));
            if had_proxy {
                style.info("connections", &connections.to_string());
            }
            style.ok("cleanup", "proxy stopped; system files were not changed");
            if code.success() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(value.clamp(0, 255) as u8)
            }
        }
        Err(error) => {
            style.err("spawn", &error.to_string());
            ExitCode::from(1)
        }
    }
}
