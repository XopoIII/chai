//! Bounded per-domain probing for one routing plan.
//!
//! Probe threads share one deadline, so a dead or slow network fails the plan
//! in a bounded time instead of stacking every timeout and retry.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::egress;

use super::MAX_ADDRESSES;

/// Upper bound on one routing plan, so a dead network fails in a bounded time.
const PLAN_BUDGET: Duration = Duration::from_secs(45);

/// Domains probed at the same time. Kept low so a check is a trickle, not a
/// burst of connections.
const PROBE_THREADS: usize = 6;

/// A transient failure is retried once before a domain is left direct.
const RETRY_PAUSE: Duration = Duration::from_millis(400);

/// Cap for the optional direct-path probe.
const DIRECT_TIMEOUT: u64 = 5;

/// Time budget for one plan, shared by all of its probe threads.
pub(super) struct Budget {
    deadline: Instant,
    expired: AtomicBool,
}

impl Budget {
    pub(super) fn new() -> Self {
        Self {
            deadline: Instant::now() + PLAN_BUDGET,
            expired: AtomicBool::new(false),
        }
    }

    pub(super) fn expired(&self) -> bool {
        self.expired.load(Ordering::Relaxed) || Instant::now() >= self.deadline
    }

    /// Seconds for the next probe, capped; `None` when no budget remains.
    pub(super) fn timeout(&self, cap: u64) -> Option<u64> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            self.expired.store(true, Ordering::Relaxed);
            return None;
        }
        let seconds = remaining.as_secs_f64().ceil() as u64;
        Some(seconds.clamp(1, cap.max(1)))
    }

    fn can_wait(&self, pause: Duration) -> bool {
        self.deadline.saturating_duration_since(Instant::now()) > pause
    }
}

/// What one relay answered for one domain.
#[derive(Debug, Default)]
pub(super) struct DomainResult {
    pub(super) relays: Vec<Ipv4Addr>,
    pub(super) throttled: bool,
    /// True when a retry could plausibly succeed: no status line at all, or a
    /// transfer that stalled. A refused name is never retried.
    pub(super) retryable: bool,
    /// True when the direct path already works, so a relay is unnecessary.
    pub(super) direct: bool,
}

/// Probes each domain on every candidate relay, in parallel across domains.
pub(super) fn reachable(
    candidates: &[Ipv4Addr],
    domains: &[&str],
    timeout: u64,
    adaptive: bool,
    budget: &Budget,
) -> BTreeMap<String, DomainResult> {
    let found: Mutex<BTreeMap<String, DomainResult>> = Mutex::new(BTreeMap::new());
    let chunk = domains.len().div_ceil(PROBE_THREADS).max(1);
    std::thread::scope(|scope| {
        for slice in domains.chunks(chunk) {
            let found = &found;
            scope.spawn(move || {
                for domain in slice {
                    let result = probe_domain(candidates, domain, timeout, adaptive, budget);
                    record(found, domain, result);
                }
            });
        }
    });
    found.into_inner().unwrap_or_default()
}

/// Stores one domain verdict, ignoring a poisoned lock.
fn record(found: &Mutex<BTreeMap<String, DomainResult>>, domain: &str, result: DomainResult) {
    if let Ok(mut all) = found.lock() {
        all.insert(domain.to_owned(), result);
    }
}

fn probe_domain(
    candidates: &[Ipv4Addr],
    domain: &str,
    timeout: u64,
    adaptive: bool,
    budget: &Budget,
) -> DomainResult {
    if budget.expired() {
        return DomainResult::default();
    }
    let first = attempt(candidates, domain, timeout, adaptive, budget);
    if !first.relays.is_empty() || !first.retryable || !budget.can_wait(RETRY_PAUSE) {
        return first;
    }
    // A single slow probe under load must not remove a working domain for five
    // minutes, so give a transient failure one more chance.
    std::thread::sleep(RETRY_PAUSE);
    if budget.expired() {
        return first;
    }
    attempt(candidates, domain, timeout, adaptive, budget)
}

fn attempt(
    candidates: &[Ipv4Addr],
    domain: &str,
    timeout: u64,
    adaptive: bool,
    budget: &Budget,
) -> DomainResult {
    let mut relays = Vec::new();
    let mut throttled = false;
    let mut retryable = false;
    if budget.expired() {
        return DomainResult::default();
    }
    for address in candidates.iter().take(MAX_ADDRESSES) {
        let Some(limit) = budget.timeout(timeout) else {
            break;
        };
        let check = egress::probe(&address.to_string(), domain, limit);
        if check.ok {
            relays.push(*address);
        } else {
            throttled |= check.throttled;
            retryable |= check.code == 0 || check.throttled;
        }
    }
    let direct = adaptive
        && !relays.is_empty()
        && budget
            .timeout(DIRECT_TIMEOUT)
            .is_some_and(|limit| reachable_directly(domain, limit));
    DomainResult {
        relays,
        throttled,
        retryable,
        direct,
    }
}

/// Returns true when the name loads over its real address without a relay.
fn reachable_directly(domain: &str, timeout: u64) -> bool {
    let Some(server) = upstream_resolver() else {
        return false;
    };
    let Some(addresses) = crate::dns::resolve_via(server, domain) else {
        return false;
    };
    for address in addresses.iter().take(2) {
        let check = egress::probe(&address.to_string(), domain, timeout.min(5));
        if check.ok && check.code < 400 {
            return true;
        }
    }
    false
}

/// The resolver that was active before chai, used only for the direct check.
fn upstream_resolver() -> Option<SocketAddr> {
    use std::net::IpAddr;
    if let Ok(text) = std::fs::read_to_string("/etc/resolv.conf") {
        for line in text.lines() {
            if let Some(value) = line.trim().strip_prefix("nameserver ")
                && let Ok(ip) = value.trim().parse::<IpAddr>()
            {
                return Some(SocketAddr::new(ip, 53));
            }
        }
    }
    // A public resolver is a safe fallback: if it is blocked, the direct check
    // fails and the domain is routed, which is the conservative outcome.
    Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 53))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_without_candidates_stays_direct() {
        let result = probe_domain(&[], "gemini.google.com", 1, true, &Budget::new());
        assert_eq!(result.relays.len(), 0);
        assert!(!result.retryable);
        assert!(!result.direct);
        assert!(!result.throttled);
    }

    #[test]
    fn an_expired_budget_refuses_more_probes() {
        let budget = Budget {
            deadline: Instant::now(),
            expired: AtomicBool::new(true),
        };
        assert!(budget.expired());
        assert_eq!(budget.timeout(8), None);
        let result = probe_domain(
            &[Ipv4Addr::new(192, 0, 2, 1)],
            "example.com",
            1,
            false,
            &budget,
        );
        assert_eq!(result.relays, Vec::<Ipv4Addr>::new());
        assert!(!result.retryable);
    }

    #[test]
    fn a_fresh_budget_caps_the_probe_timeout() {
        let budget = Budget::new();
        assert!(!budget.expired());
        assert_eq!(budget.timeout(8), Some(8));
        assert_eq!(budget.timeout(1), Some(1));
        assert!(budget.timeout(0).is_some());
    }
}
