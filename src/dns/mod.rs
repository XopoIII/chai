//! Minimal DNS wire format and a scoped UDP relay for browser domains.
//!
//! Only names in the allowlist are answered locally; everything else is
//! forwarded to the resolver that was active before the command started.

mod wire;

use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

pub(crate) use wire::*;

/// Routing table: domain name to the relay addresses that serve it.
pub(crate) type Rules = BTreeMap<String, Vec<Ipv4Addr>>;

/// DNS record type A.
pub(crate) const TYPE_A: u16 = 1;

/// DNS record type AAAA; answered with an empty record for routed names so
/// clients fall back to the IPv4 relay instead of the blocked native address.
pub(crate) const TYPE_AAAA: u16 = 28;

/// DNS record type HTTPS (SVCB); suppressed for routed names for the same reason.
pub(crate) const TYPE_HTTPS: u16 = 65;

/// DNS record type CNAME.
pub(crate) const TYPE_CNAME: u16 = 5;

/// A running UDP DNS relay.
#[derive(Debug)]
pub(crate) struct DnsRelay {
    pub(crate) port: u16,
    running: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    rules: Arc<RwLock<Rules>>,
    upstream: Arc<RwLock<Option<SocketAddr>>>,
}

impl DnsRelay {
    /// Asks the relay loop to stop.
    pub(crate) fn stop(&self) {
        self.running.store(false, Ordering::Relaxed);
    }

    /// Returns false when the relay loop stopped unexpectedly.
    pub(crate) fn alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    /// Replaces the routing table without dropping the listening socket.
    pub(crate) fn set_rules(&self, rules: Rules) {
        if let Ok(mut table) = self.rules.write() {
            *table = rules;
        }
    }

    /// The resolver every name outside the rules is forwarded to.
    pub(crate) fn upstream(&self) -> Option<SocketAddr> {
        self.upstream.read().map_or(None, |upstream| *upstream)
    }

    /// Replaces the upstream resolver, e.g. after the network changed.
    pub(crate) fn set_upstream(&self, upstream: Option<SocketAddr>) {
        if let Ok(mut current) = self.upstream.write() {
            *current = upstream;
        }
    }
}

/// Returns true when the loopback port can be bound right now.
pub(crate) fn available(port: u16) -> bool {
    UdpSocket::bind(("127.0.0.1", port)).is_ok()
}

/// Starts the relay on `127.0.0.1:port` (0 picks a free port).
pub(crate) fn start(port: u16, rules: Rules, upstream: Option<SocketAddr>) -> io::Result<DnsRelay> {
    let socket = UdpSocket::bind(("127.0.0.1", port))?;
    let port = socket.local_addr()?.port();
    socket.set_nonblocking(true)?;
    let running = Arc::new(AtomicBool::new(true));
    let alive = Arc::new(AtomicBool::new(true));
    let rules = Arc::new(RwLock::new(rules));
    let upstream = Arc::new(RwLock::new(upstream));
    let stop = Arc::clone(&running);
    let living = Arc::clone(&alive);
    let table = Arc::clone(&rules);
    let resolver = Arc::clone(&upstream);
    thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        let mut failures = 0;
        while stop.load(Ordering::Relaxed) {
            match socket.recv_from(&mut buffer) {
                Ok((length, peer)) => {
                    failures = 0;
                    let packet = &buffer[..length];
                    if let Some(answer) = answer(&table, &resolver, packet) {
                        let _ = socket.send_to(&answer, peer);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => {
                    failures += 1;
                    if failures > 20 {
                        break;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            }
        }
        living.store(false, Ordering::Relaxed);
    });
    Ok(DnsRelay {
        port,
        running,
        alive,
        rules,
        upstream,
    })
}

/// Answers from the current table, or forwards the packet upstream.
fn answer(
    table: &RwLock<Rules>,
    upstream: &RwLock<Option<SocketAddr>>,
    packet: &[u8],
) -> Option<Vec<u8>> {
    // The guard is released before any socket work so a slow upstream cannot
    // hold up a rule replacement.
    let local = table.read().ok().and_then(|rules| respond(&rules, packet));
    local.or_else(|| {
        let upstream = upstream.read().ok().and_then(|current| *current);
        forward(upstream, packet)
    })
}

fn respond(rules: &Rules, packet: &[u8]) -> Option<Vec<u8>> {
    let question = parse_question(packet)?;
    if let Some(addresses) = lookup(rules, &question.name) {
        return match question.qtype {
            TYPE_A => build_response(packet, &question, &addresses, 60),
            // NODATA: the name exists but has no record of this type. This keeps
            // clients on the IPv4 relay and hides native AAAA and HTTPS hints.
            TYPE_AAAA | TYPE_HTTPS => build_empty(packet, &question),
            // Other record types are not used to reach a host; forward them.
            _ => None,
        };
    }
    if crate::geo::matches(&question.name)
        && let Some(addresses) = crate::geo::resolve(&question.name)
    {
        return match question.qtype {
            TYPE_A => build_response(packet, &question, &addresses, 30),
            TYPE_AAAA | TYPE_HTTPS => build_empty(packet, &question),
            _ => None,
        };
    }
    None
}

fn lookup(rules: &Rules, name: &str) -> Option<Vec<Ipv4Addr>> {
    let suffix = format!(".{name}");
    let mut best: Option<(&String, &Vec<Ipv4Addr>)> = None;
    for (domain, addresses) in rules {
        let matches = name == domain
            || name.ends_with(&format!(".{domain}"))
            || suffix.ends_with(&format!(".{domain}"));
        if matches
            && best
                .as_ref()
                .is_none_or(|(current, _)| domain.len() > current.len())
        {
            best = Some((domain, addresses));
        }
    }
    best.map(|(_, addresses)| addresses.clone())
}

fn forward(upstream: Option<SocketAddr>, packet: &[u8]) -> Option<Vec<u8>> {
    let upstream = upstream?;
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    socket.connect(upstream).ok()?;
    socket.send(packet).ok()?;
    let mut buffer = [0u8; 4096];
    let length = socket.recv(&mut buffer).ok()?;
    Some(buffer[..length].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffix_lookup_prefers_the_longest_match() {
        let mut rules = BTreeMap::new();
        rules.insert("google.com".to_owned(), vec![Ipv4Addr::new(1, 1, 1, 1)]);
        rules.insert(
            "gemini.google.com".to_owned(),
            vec![Ipv4Addr::new(2, 2, 2, 2)],
        );
        let found = lookup(&rules, "gemini.google.com").unwrap();
        assert_eq!(found, vec![Ipv4Addr::new(2, 2, 2, 2)]);
        let sub = lookup(&rules, "x.gemini.google.com").unwrap();
        assert_eq!(sub, vec![Ipv4Addr::new(2, 2, 2, 2)]);
        let other = lookup(&rules, "mail.google.com").unwrap();
        assert_eq!(other, vec![Ipv4Addr::new(1, 1, 1, 1)]);
    }

    #[test]
    fn routed_names_answer_a_and_suppress_the_rest() {
        let mut rules = BTreeMap::new();
        rules.insert(
            "gemini.google.com".to_owned(),
            vec![Ipv4Addr::new(45, 131, 64, 204)],
        );

        let a = build_query_type(1, "gemini.google.com", TYPE_A);
        let response = respond(&rules, &a).unwrap();
        assert_eq!(
            parse_answers(&response),
            vec![Ipv4Addr::new(45, 131, 64, 204)]
        );

        for qtype in [TYPE_AAAA, TYPE_HTTPS] {
            let query = build_query_type(2, "gemini.google.com", qtype);
            let response = respond(&rules, &query).unwrap();
            assert_eq!(parse_answers(&response), Vec::<Ipv4Addr>::new());
            assert_eq!(response[3] & 0x0F, 0, "rcode must be NOERROR");
        }
    }

    #[test]
    fn other_names_are_forwarded() {
        let rules = BTreeMap::new();
        let query = build_query_type(3, "example.com", TYPE_A);
        assert!(respond(&rules, &query).is_none());
    }

    #[test]
    fn replacing_rules_takes_effect_on_a_running_relay() {
        let first = Ipv4Addr::new(45, 131, 64, 204);
        let backup = Ipv4Addr::new(45, 131, 64, 205);
        let mut rules = BTreeMap::new();
        rules.insert("gemini.google.com".to_owned(), vec![first]);
        let relay = start(0, rules, None).unwrap();
        assert_eq!(query(relay.port, "gemini.google.com"), Some(vec![first]));

        let mut fresh = BTreeMap::new();
        fresh.insert("gemini.google.com".to_owned(), vec![first, backup]);
        relay.set_rules(fresh);
        assert_eq!(
            query(relay.port, "gemini.google.com"),
            Some(vec![first, backup])
        );
        relay.stop();
    }
}
