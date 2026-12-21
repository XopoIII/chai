//! Resolves a catalog TXT record through `DoH` with a hedged `UDP` fallback.
//!
//! A published catalog can also live in a DNS TXT record. Three public `DoH`
//! endpoints are asked first; if none answers within the hedge window, the same
//! query is sent over plain `UDP` to the same three resolvers. Only a complete,
//! non-truncated answer with a zero RCODE is accepted, so a partial DNS reply
//! can never prune a relay from the cached directory.

use std::io::Write as _;
use std::net::{SocketAddr, UdpSocket};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Message id shared by the `DoH` and `UDP` queries.
const QUERY_ID: u16 = 0x434e;
/// How long `DoH` gets before the `UDP` fallback starts.
const HEDGE: Duration = Duration::from_millis(250);
/// Overall deadline for one resolution.
const DEADLINE: Duration = Duration::from_secs(6);

/// One `DoH` endpoint and the address its host name is pinned to.
struct Endpoint {
    url: &'static str,
    host: &'static str,
    bootstrap: &'static str,
}

const DOH: [Endpoint; 3] = [
    Endpoint {
        url: "https://cloudflare-dns.com/dns-query",
        host: "cloudflare-dns.com",
        bootstrap: "1.1.1.1",
    },
    Endpoint {
        url: "https://dns.google/dns-query",
        host: "dns.google",
        bootstrap: "8.8.8.8",
    },
    Endpoint {
        url: "https://dns.quad9.net/dns-query",
        host: "dns.quad9.net",
        bootstrap: "9.9.9.9",
    },
];

const UDP: [&str; 3] = ["1.1.1.1:53", "8.8.8.8:53", "9.9.9.9:53"];

/// Resolves the TXT record `name` and returns the joined catalog text.
pub(crate) fn resolve(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty()
        || name.len() > 253
        || name
            .split('.')
            .any(|label| label.is_empty() || label.len() > 63)
    {
        return Err("the catalog DNS name is not valid".to_owned());
    }
    let (sender, receiver) = mpsc::channel::<String>();
    for endpoint in DOH {
        let sender = sender.clone();
        let name = name.to_owned();
        thread::spawn(move || {
            if let Some(text) = doh_query(&endpoint, &name) {
                let _ = sender.send(text);
            }
        });
    }
    match receiver.recv_timeout(HEDGE) {
        Ok(text) => return Ok(text),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            for server in UDP {
                let sender = sender.clone();
                let name = name.to_owned();
                thread::spawn(move || {
                    if let Some(text) = udp_query(server, &name) {
                        let _ = sender.send(text);
                    }
                });
            }
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {}
    }
    let deadline = Instant::now() + DEADLINE;
    let wait = deadline.saturating_duration_since(Instant::now());
    if !wait.is_zero()
        && let Ok(text) = receiver.recv_timeout(wait)
    {
        return Ok(text);
    }
    Err(format!("no DoH or UDP TXT answer for {name}"))
}

/// Builds a TXT query with an EDNS0 OPT record for a larger UDP answer.
fn txt_query(name: &str) -> Vec<u8> {
    let mut query = crate::dns::build_query_type(QUERY_ID, name, crate::dns::TYPE_TXT);
    if let Some(arcount) = query.get_mut(10..12) {
        arcount.copy_from_slice(&1u16.to_be_bytes());
    }
    query.extend_from_slice(&[0]);
    query.extend_from_slice(&41u16.to_be_bytes());
    query.extend_from_slice(&4096u16.to_be_bytes());
    query.extend_from_slice(&[0, 0, 0, 0]);
    query.extend_from_slice(&0u16.to_be_bytes());
    query
}

/// Asks one `DoH` endpoint over HTTPS with its host pinned to the bootstrap IP.
fn doh_query(endpoint: &Endpoint, name: &str) -> Option<String> {
    let query = txt_query(name);
    let resolve = format!("{}:443:{}", endpoint.host, endpoint.bootstrap);
    let mut child = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--proto",
            "=https",
            "--noproxy",
            "*",
            "--max-time",
            "4",
            "--resolve",
            resolve.as_str(),
            "-H",
            "content-type: application/dns-message",
            "-H",
            "accept: application/dns-message",
            "--data-binary",
            "@-",
            endpoint.url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(&query).ok()?;
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    crate::dns::parse_txt(&output.stdout)
}

/// Asks one resolver over plain UDP.
fn udp_query(server: &str, name: &str) -> Option<String> {
    let address: SocketAddr = server.parse().ok()?;
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    socket
        .set_write_timeout(Some(Duration::from_secs(2)))
        .ok()?;
    let query = txt_query(name);
    socket.send_to(&query, address).ok()?;
    let mut buffer = [0u8; 4096];
    let length = socket.recv(&mut buffer).ok()?;
    let response = &buffer[..length];
    if response.len() < 2 || u16::from_be_bytes([response[0], response[1]]) != QUERY_ID {
        return None;
    }
    crate::dns::parse_txt(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_txt_query_carries_an_edns_opt_record() {
        let query = txt_query("_chai.example");
        assert_eq!(u16::from_be_bytes([query[10], query[11]]), 1);
        assert!(query.ends_with(&[0, 0, 41, 16, 0, 0, 0, 0, 0, 0, 0]));
    }

    #[test]
    fn invalid_catalog_names_are_refused() {
        assert!(resolve("").is_err());
        assert!(resolve("..").is_err());
        assert!(resolve("a".repeat(70).as_str()).is_err());
    }
}
