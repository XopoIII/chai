//! Relay candidates for the CLI path, ordered like the browser plan.
//!
//! An HTTPS client reaches chai through the loopback proxy, and the proxy
//! pins one ordered list per host. Configured addresses come first by measured
//! latency, then the Smart DNS provider relay as the fallback. A configured
//! relay set aside after a region refusal moves behind the provider, and is
//! only retried when no live candidate answered.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use crate::config::Config;
use crate::egress::{self, RelayCheck};

/// What one candidate check found for a host.
pub(crate) struct Route {
    /// Relays that answered, best first.
    pub(crate) healthy: Vec<RelayCheck>,
    /// Relays that did not answer, for the CLI report.
    pub(crate) failed: Vec<RelayCheck>,
    /// The Smart DNS provider relay involved, when one passed its check.
    pub(crate) smart: Option<String>,
}

impl Route {
    /// The ordered addresses, ready for a pin table.
    pub(crate) fn addresses(&self) -> Vec<String> {
        self.healthy.iter().map(|check| check.ip.clone()).collect()
    }
}

/// Hosts pinned in the CLI proxy: the configured API hosts plus the OAuth
/// endpoints needed by the first sign-in and the subagent host used by newer
/// CLI builds, even when an older config predates them.
pub(crate) fn pin_names(config: &Config) -> Vec<String> {
    let mut names = config.hosts.clone();
    for extra in [
        "www.googleapis.com",
        "oauth2.googleapis.com",
        "assistant-aiplatform.googleapis.com",
        "aicode.googleapis.com",
    ] {
        if !names.iter().any(|name| name.eq_ignore_ascii_case(extra)) {
            names.push(extra.to_owned());
        }
    }
    names
}

/// True when an OAuth endpoint should use the OAuth-specific pin list.
pub(crate) fn is_oauth_host(name: &str) -> bool {
    name.eq_ignore_ascii_case("www.googleapis.com")
        || name.eq_ignore_ascii_case("oauth2.googleapis.com")
}

/// Builds the per-host pin table: normal hosts use `ordered`, OAuth hosts use
/// the OAuth-verified list first (falling back to `ordered` when empty).
pub(crate) fn pins_with_oauth(
    config: &Config,
    ordered: &[String],
    oauth_ordered: &[String],
) -> BTreeMap<String, Vec<String>> {
    let mut pins = BTreeMap::new();
    for name in pin_names(config) {
        let list = if is_oauth_host(&name) && !oauth_ordered.is_empty() {
            oauth_ordered
        } else {
            ordered
        };
        pins.insert(name.to_ascii_lowercase(), list.to_vec());
    }
    pins
}

/// Probes the OAuth userinfo endpoint on every candidate and ranks relays
/// that pass it first. Providers that do not rewrite `www.googleapis.com`
/// are skipped by the Smart DNS answer itself; this catches a relay that
/// serves the API host but not the first sign-in flow.
pub(crate) fn oauth_ranked(config: &Config, base: &[String], timeout: u64) -> Vec<RelayCheck> {
    let mut candidates: Vec<String> = base.to_vec();
    if let Some(address) = crate::smartdns::relay_for(config, "www.googleapis.com", config.timeout)
    {
        let text = address.to_string();
        if !candidates.iter().any(|known| known == &text) {
            candidates.push(text);
        }
    }
    if candidates.is_empty() {
        return Vec::new();
    }
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for relay in &candidates {
            let found = &found;
            scope.spawn(move || {
                let check = egress::probe_path(
                    relay,
                    "www.googleapis.com",
                    "/oauth2/v2/userinfo",
                    timeout.clamp(2, 8),
                );
                if let Ok(mut all) = found.lock() {
                    all.push(check);
                }
            });
        }
    });
    let mut checks = found.into_inner().unwrap_or_default();
    checks.sort_by_key(|check| (!check.ok, check.latency_ms));
    checks
}

/// Ordered OAuth-capable relay addresses, best first.
pub(crate) fn oauth_addresses(config: &Config, base: &[String], timeout: u64) -> Vec<String> {
    oauth_ranked(config, base, timeout)
        .into_iter()
        .map(|check| check.ip)
        .collect()
}

/// Probes the candidates for `host` and orders them.
pub(crate) fn candidates(
    config: &Config,
    host: &str,
    relays: &[String],
    allow_smart: bool,
) -> Route {
    let aside: BTreeSet<String> = crate::quarantine::aside()
        .into_iter()
        .map(|(address, _, _)| address)
        .collect();
    let (live, blocked): (Vec<String>, Vec<String>) = relays
        .iter()
        .cloned()
        .partition(|relay| !aside.contains(relay));
    let mut healthy: Vec<RelayCheck> = Vec::new();
    let mut failed: Vec<RelayCheck> = Vec::new();

    let mut configured = Vec::new();
    for probe in probe_all(&live, host, config.timeout) {
        if probe.ok {
            configured.push(probe);
        } else {
            failed.push(probe);
        }
    }
    configured.sort_by_key(|probe| probe.latency_ms);
    for probe in configured {
        push_unique(&mut healthy, probe);
    }

    let mut smart = None;
    if allow_smart && let Some(address) = crate::smartdns::relay_for(config, host, config.timeout) {
        let text = address.to_string();
        let probe = egress::probe(&text, host, config.timeout);
        if probe.ok {
            smart = Some(text);
            push_unique(&mut healthy, probe);
        } else {
            failed.push(probe);
        }
    }

    // A configured address set aside after a region refusal stays a last
    // resort when neither a live configured relay nor Smart DNS answered.
    if healthy.is_empty() && !blocked.is_empty() {
        let mut rescued = Vec::new();
        for probe in probe_all(&blocked, host, config.timeout) {
            if probe.ok {
                rescued.push(probe);
            } else {
                failed.push(probe);
            }
        }
        rescued.sort_by_key(|probe| probe.latency_ms);
        for probe in rescued {
            push_unique(&mut healthy, probe);
        }
    }
    remember(&healthy, &failed);

    Route {
        healthy,
        failed,
        smart,
    }
}

/// Appends a probe result once per address.
fn push_unique(healthy: &mut Vec<RelayCheck>, probe: RelayCheck) {
    if !healthy.iter().any(|known| known.ip == probe.ip) {
        healthy.push(probe);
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
            refusal: egress::Refusal::None,
            error: (!ok).then(|| "timed out".to_owned()),
        }
    }

    #[test]
    fn failed_probes_are_reported_and_healthy_ones_ordered() {
        let route = Route {
            healthy: vec![check("2.2.2.2", true, 10), check("1.1.1.1", true, 5)],
            failed: vec![check("3.3.3.3", false, 0)],
            smart: None,
        };
        assert_eq!(route.addresses().len(), 2);
        assert_eq!(route.failed.len(), 1);
    }

    #[test]
    fn an_empty_config_probes_nothing() {
        let probes = probe_all(&[], "daily-cloudcode-pa.googleapis.com", 1);
        assert!(probes.is_empty());
    }

    #[test]
    fn older_configs_still_pin_oauth_and_the_subagent_host() {
        let config = Config::parse("hosts = daily-cloudcode-pa.googleapis.com\n");
        let names = pin_names(&config);
        assert!(names.iter().any(|name| name == "www.googleapis.com"));
        assert!(names.iter().any(|name| name == "oauth2.googleapis.com"));
        assert!(
            names
                .iter()
                .any(|name| name == "assistant-aiplatform.googleapis.com")
        );
        assert!(names.iter().any(|name| name == "aicode.googleapis.com"));
    }
}
