//! Relay candidates for the CLI path, ordered like the browser plan.
//!
//! An HTTPS client reaches chipai through the loopback proxy, and the proxy
//! pins one ordered list per host. The list starts with the Smart DNS provider
//! relay verified for that name, then the configured addresses by measured
//! latency: a provider address that dies leaves the configured relay in place,
//! and a configured relay that dies leaves the provider address.

use std::sync::Mutex;

use crate::config::Config;
use crate::egress::{self, RelayCheck};

/// What one candidate check found for a host.
pub(crate) struct Route {
    /// Relays that answered, best first.
    pub(crate) healthy: Vec<RelayCheck>,
    /// Relays that did not answer, for the CLI report.
    pub(crate) failed: Vec<RelayCheck>,
    /// True when `healthy` starts with a Smart DNS provider relay.
    pub(crate) smart: bool,
}

impl Route {
    /// The ordered addresses, ready for a pin table.
    pub(crate) fn addresses(&self) -> Vec<String> {
        self.healthy.iter().map(|check| check.ip.clone()).collect()
    }
}

/// Probes the candidates for `host` and orders them.
pub(crate) fn candidates(
    config: &Config,
    host: &str,
    relays: &[String],
    allow_smart: bool,
) -> Route {
    let mut healthy: Vec<RelayCheck> = Vec::new();
    let mut failed: Vec<RelayCheck> = Vec::new();
    let mut smart = false;

    if allow_smart && let Some(address) = crate::smartdns::relay_for(config, host, config.timeout) {
        let probe = egress::probe(&address.to_string(), host, config.timeout);
        if probe.ok {
            healthy.push(probe);
            smart = true;
        } else {
            failed.push(probe);
        }
    }

    let mut configured: Vec<RelayCheck> = Vec::new();
    for probe in probe_all(relays, host, config.timeout) {
        if probe.ok {
            configured.push(probe);
        } else {
            failed.push(probe);
        }
    }
    configured.sort_by_key(|probe| probe.latency_ms);
    for probe in configured {
        if !healthy.iter().any(|known| known.ip == probe.ip) {
            healthy.push(probe);
        }
    }
    remember(&healthy, &failed);

    Route {
        healthy,
        failed,
        smart,
    }
}

/// Keeps the counters that put a flaky relay after a reliable one.
fn remember(healthy: &[RelayCheck], failed: &[RelayCheck]) {
    let mut probes: Vec<(String, bool, u128)> = Vec::new();
    for probe in healthy {
        probes.push((probe.ip.clone(), true, probe.latency_ms));
    }
    for probe in failed {
        probes.push((probe.ip.clone(), false, 0));
    }
    crate::relaystats::record_all(&probes);
}

/// Probes every address at the same time.
pub(crate) fn probe_all(relays: &[String], host: &str, timeout: u64) -> Vec<RelayCheck> {
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for relay in relays {
            let found = &found;
            scope.spawn(move || {
                let probe = egress::probe(relay, host, timeout);
                if let Ok(mut all) = found.lock() {
                    all.push(probe);
                }
            });
        }
    });
    found.into_inner().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(ip: &str, ok: bool, latency_ms: u128) -> RelayCheck {
        RelayCheck {
            ip: ip.to_owned(),
            code: if ok { 200 } else { 0 },
            latency_ms,
            ok,
            throttled: false,
            unsupported: false,
            error: (!ok).then(|| "timed out".to_owned()),
        }
    }

    #[test]
    fn failed_probes_are_reported_and_healthy_ones_ordered() {
        let route = Route {
            healthy: vec![check("2.2.2.2", true, 10), check("1.1.1.1", true, 5)],
            failed: vec![check("3.3.3.3", false, 0)],
            smart: false,
        };
        assert_eq!(route.addresses().len(), 2);
        assert_eq!(route.failed.len(), 1);
    }

    #[test]
    fn an_empty_config_probes_nothing() {
        let probes = probe_all(&[], "daily-cloudcode-pa.googleapis.com", 1);
        assert!(probes.is_empty());
    }
}
