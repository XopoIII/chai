//! DNS over HTTPS for providers whose plain answers a network filters.
//!
//! A Smart DNS provider is asked on `udp/53`, which is exactly the traffic a
//! restrictive network drops or rewrites first. The same providers publish a
//! `DoH` endpoint, and the hostname is pinned to the provider's own address with
//! `--resolve`, so the name is still verified inside TLS while the connection
//! goes where it was meant to go. Nothing here needs a TLS stack: curl is
//! already a hard requirement for the relay probes, and it brings the system
//! trust store with it.
//!
//! An answer over `DoH` is treated exactly like an answer over UDP: it is compared
//! with independent resolvers and verified with a real TLS request before use.

use std::io::Write as _;
use std::net::Ipv4Addr;
use std::process::{Command, Stdio};

/// One provider's `DoH` endpoint and the address that is pinned for it.
struct Endpoint {
    url: &'static str,
    host: &'static str,
    bootstrap: &'static str,
}

/// Providers that publish `DoH`, keyed by the address asked over plain DNS.
///
/// Only the three that document an endpoint are here. A custom provider keeps
/// its UDP path, which is what it was configured for.
const ENDPOINTS: &[(&str, Endpoint)] = &[
    (
        "153.80.200.170",
        Endpoint {
            url: "https://free.pereval.top/dns-query",
            host: "free.pereval.top",
            bootstrap: "153.80.200.170",
        },
    ),
    (
        "217.144.190.216",
        Endpoint {
            url: "https://dns.magicdns.ru/dns-query",
            host: "dns.magicdns.ru",
            bootstrap: "217.144.190.216",
        },
    ),
    (
        "212.109.195.93",
        Endpoint {
            url: "https://dns.comss.one/dns-query",
            host: "dns.comss.one",
            bootstrap: "212.109.195.93",
        },
    ),
];

/// Message id for a `DoH` exchange; the transport matches request to answer.
const REQUEST_ID: u16 = 0x434b;

/// Asks a provider over HTTPS and returns the A records it answered with.
pub(super) fn query(provider: &str, name: &str, timeout: u64) -> Option<Vec<Ipv4Addr>> {
    let endpoint = endpoint(provider)?;
    let request = crate::dns::build_query_type(REQUEST_ID, name, crate::dns::TYPE_A);
    let mut child = Command::new("curl")
        .args(arguments(endpoint, timeout))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(&request).ok()?;
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    let answers = crate::dns::parse_answers(&output.stdout);
    (!answers.is_empty()).then_some(answers)
}

/// Bootstrap addresses pinned for the published `DoH` endpoints.
#[cfg(any(windows, test))]
pub(super) fn bootstraps() -> Vec<String> {
    ENDPOINTS
        .iter()
        .map(|(_, endpoint)| endpoint.bootstrap.to_owned())
        .collect()
}

/// The endpoint for a provider address, or `None` when it publishes none.
fn endpoint(provider: &str) -> Option<&'static Endpoint> {
    ENDPOINTS
        .iter()
        .find(|(address, _)| *address == provider)
        .map(|(_, endpoint)| endpoint)
}

/// The curl command line: HTTPS only, no proxy, the name pinned to the address.
fn arguments(endpoint: &Endpoint, timeout: u64) -> Vec<String> {
    let seconds = timeout.clamp(2, 15).to_string();
    let resolve = format!("{}:443:{}", endpoint.host, endpoint.bootstrap);
    [
        "--fail",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--noproxy",
        "*",
        "--max-time",
        seconds.as_str(),
        "--resolve",
        resolve.as_str(),
        "-H",
        "content-type: application/dns-message",
        "-H",
        "accept: application/dns-message",
        "--data-binary",
        "@-",
        endpoint.url,
    ]
    .iter()
    .map(|value| (*value).to_owned())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_published_endpoint_is_found_by_provider_address() {
        let found = endpoint("153.80.200.170").expect("the provider publishes DoH");
        assert_eq!(found.url, "https://free.pereval.top/dns-query");
        assert!(endpoint("45.91.138.24").is_none());
    }

    #[test]
    fn the_name_is_pinned_to_the_provider_address() {
        let found = endpoint("217.144.190.216").expect("the provider publishes DoH");
        let arguments = arguments(found, 4);
        let position = arguments
            .iter()
            .position(|value| value == "--resolve")
            .expect("--resolve is passed");
        assert_eq!(
            arguments[position + 1],
            "dns.magicdns.ru:443:217.144.190.216"
        );
        assert!(arguments.iter().any(|value| value == "=https"));
    }

    #[test]
    fn a_short_timeout_is_lifted_to_two_seconds() {
        let found = endpoint("212.109.195.93").expect("the provider publishes DoH");
        let arguments = arguments(found, 0);
        let position = arguments
            .iter()
            .position(|value| value == "--max-time")
            .expect("--max-time is passed");
        assert_eq!(arguments[position + 1], "2");
    }
}
