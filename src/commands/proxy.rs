//! `chai proxy`: run only the loopback proxy, for debugging.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

use crate::cli::Args;
use crate::config::Config;
use crate::egress::{self, RelayCheck};
use crate::proxy::Proxy;
use crate::ui::Style;

/// Starts the proxy and blocks until the process is killed.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    let config = Config::load();
    Config::write_default_if_missing();

    let relays = match &args.relay {
        Some(relay) => vec![relay.clone()],
        None => config.relays.clone(),
    };
    let host = config
        .hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".to_owned());

    let mut healthy: Vec<RelayCheck> = Vec::new();
    for address in &relays {
        let probe = egress::probe(address, &host, config.timeout);
        if probe.ok {
            style.ok("relay", &format!("{} · {} ms", probe.ip, probe.latency_ms));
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

    if healthy.is_empty() {
        style.err("relay", "no relay passed the check");
        return ExitCode::from(1);
    }

    healthy.sort_by_key(|check| check.latency_ms);
    let ordered: Vec<String> = healthy.iter().map(|check| check.ip.clone()).collect();
    let mut pins = BTreeMap::new();
    for name in &config.hosts {
        pins.insert(name.to_ascii_lowercase(), ordered.clone());
    }

    let started = match Proxy::start(pins) {
        Ok(started) => started,
        Err(error) => {
            style.err("proxy", &error.to_string());
            return ExitCode::from(1);
        }
    };
    println!("{}", started.url());
    loop {
        sleep(Duration::from_secs(3600));
    }
}
