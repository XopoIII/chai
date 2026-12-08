//! Shared session setup: relay selection, proxy startup and child environment.

use std::collections::BTreeMap;
use std::process::{Command as Process, ExitCode};

use crate::cli::Args;
use crate::config::Config;
use crate::egress::{self, RelayCheck};
use crate::provider;
use crate::proxy::Proxy;
use crate::ui::Style;

/// Starts the loopback proxy unless it is disabled or no relay is healthy.
pub(crate) fn start_proxy(
    style: &Style,
    args: &Args,
    config: &Config,
    quiet: bool,
) -> Result<Option<Proxy>, ExitCode> {
    if args.no_proxy {
        if !quiet {
            style.info("proxy", "disabled by --no-proxy");
        }
        return Ok(None);
    }
    if !provider::has_cmd("curl") {
        if !quiet {
            style.err("curl", "required for relay checks but missing");
        }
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
    let mut healthy = probe_relays(style, &relays, &host, config.timeout, quiet);

    if healthy.is_empty() {
        if !quiet {
            style.err("relay", "no relay passed the check");
            style.hint("pass a working address: chai --relay <ip>");
        }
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
            if !quiet {
                style.ok("proxy", &started.url());
                if args.verbose {
                    style.info("routes", &config.hosts.join(", "));
                }
            }
            Ok(Some(started))
        }
        Err(error) => {
            if !quiet {
                style.err("proxy", &error.to_string());
            }
            Err(ExitCode::from(1))
        }
    }
}

/// Applies proxy and endpoint variables to a child process.
pub(crate) fn apply_environment(child: &mut Process, config: &Config, proxy: Option<&Proxy>) {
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

fn probe_relays(
    style: &Style,
    relays: &[String],
    host: &str,
    timeout: u64,
    quiet: bool,
) -> Vec<RelayCheck> {
    let mut healthy = Vec::new();
    for address in relays {
        let probe = egress::probe(address, host, timeout);
        if probe.ok {
            if !quiet {
                style.ok(
                    "relay",
                    &format!("{} · TLS ok · {} ms", probe.ip, probe.latency_ms),
                );
            }
            healthy.push(probe);
        } else if !quiet {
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
