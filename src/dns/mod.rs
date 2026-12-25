//! Minimal DNS wire format and a scoped UDP relay for browser domains.
//!
//! Only names in the allowlist are answered locally; everything else is
//! forwarded to the resolver that was active before the command started.

pub(crate) mod delivery;
mod forward;
mod wire;

use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use forward::{Forwarder, Job, Reply};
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

/// DNS record type TXT, used by the optional catalog directory.
pub(crate) const TYPE_TXT: u16 = 16;

/// A running UDP DNS relay.
#[derive(Debug)]
pub(crate) struct DnsRelay {
    pub(crate) port: u16,
    running: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    rules: Arc<RwLock<Rules>>,
    upstream: Arc<RwLock<Option<SocketAddr>>>,
    delivery: std::sync::mpsc::Receiver<delivery::DeliveryEvent>,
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

    /// Returns the next loopback UDP delivery change, if any.
    ///
    /// Events belong to this bind only: a relay that was replaced cannot
    /// deliver stale state to the new one.
    pub(crate) fn try_delivery_event(&self) -> Option<delivery::DeliveryEvent> {
        self.delivery.try_recv().ok()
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

/// Answers remembered for names the rules do not cover.
///
/// A browser asks the same names again and again, and every miss here is a
/// blocking round trip to the upstream resolver inside the relay loop. The
/// lifetime comes from the records themselves, clamped so a zero TTL cannot
/// flood the upstream and a week-long TTL cannot outlive a network change.
const CACHE_ENTRIES: usize = 256;
const CACHE_MIN_TTL: u32 = 30;
const CACHE_MAX_TTL: u32 = 300;

#[derive(Debug)]
struct Cache {
    entries: BTreeMap<(String, u16), Entry>,
}

#[derive(Debug)]
struct Entry {
    packet: Vec<u8>,
    expires: Instant,
}

impl Cache {
    fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    /// A stored answer with the id of the query that asked for it.
    fn get(&self, key: &(String, u16), id: [u8; 2], now: Instant) -> Option<Vec<u8>> {
        let entry = self.entries.get(key)?;
        if entry.expires <= now {
            return None;
        }
        let mut packet = entry.packet.clone();
        packet[0..2].copy_from_slice(&id);
        Some(packet)
    }

    fn insert(&mut self, key: (String, u16), packet: Vec<u8>, ttl: u32, now: Instant) {
        if self.entries.len() >= CACHE_ENTRIES {
            self.prune(now);
        }
        let ttl = ttl.clamp(CACHE_MIN_TTL, CACHE_MAX_TTL);
        self.entries.insert(
            key,
            Entry {
                packet,
                expires: now + Duration::from_secs(u64::from(ttl)),
            },
        );
    }

    /// Drops what expired, then the answer that expires first when still full.
    fn prune(&mut self, now: Instant) {
        self.entries.retain(|_, entry| entry.expires > now);
        while self.entries.len() >= CACHE_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.expires)
                .map(|(key, _)| key.clone());
            match oldest {
                Some(key) => {
                    self.entries.remove(&key);
                }
                None => break,
            }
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
    let delivery = delivery::spawn_monitor(port, Arc::clone(&running));
    let stop = Arc::clone(&running);
    let living = Arc::clone(&alive);
    let table = Arc::clone(&rules);
    let resolver = Arc::clone(&upstream);
    thread::spawn(move || {
        let forwarder = Forwarder::start(Arc::clone(&resolver));
        let mut buffer = [0u8; 4096];
        let mut failures = 0;
        let mut cache = Cache::new();
        while stop.load(Ordering::Relaxed) {
            while let Some(reply) = forwarder.try_recv() {
                deliver(&socket, &mut cache, reply);
            }
            match socket.recv_from(&mut buffer) {
                Ok((length, peer)) => {
                    failures = 0;
                    let packet = &buffer[..length];
                    handle(&socket, &table, &forwarder, &mut cache, packet, peer);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if let Some(reply) = forwarder.wait(Duration::from_millis(20)) {
                        deliver(&socket, &mut cache, reply);
                    }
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
        delivery,
    })
}

/// Answers locally, from the cache, or queues the packet for the forward pool.
fn handle(
    socket: &UdpSocket,
    table: &RwLock<Rules>,
    forwarder: &Forwarder,
    cache: &mut Cache,
    packet: &[u8],
    peer: SocketAddr,
) {
    // The guard is released before any socket work so a slow upstream cannot
    // hold up a rule replacement.
    let local = table.read().ok().and_then(|rules| respond(&rules, packet));
    if let Some(answer) = local {
        let _ = socket.send_to(&answer, peer);
        return;
    }
    let Some(question) = parse_question(packet) else {
        return;
    };
    let key = (question.name.clone(), question.qtype);
    if let Some(answer) = cache.get(&key, [packet[0], packet[1]], Instant::now()) {
        let _ = socket.send_to(&answer, peer);
        return;
    }
    let job = Job {
        packet: packet.to_vec(),
        peer,
        key,
    };
    let _ = forwarder.try_submit(job);
}

/// Sends a finished forward upstream answer and remembers it when valid.
fn deliver(socket: &UdpSocket, cache: &mut Cache, reply: Reply) {
    let Some(response) = reply.response else {
        return;
    };
    if let Some(ttl) = min_ttl(&response) {
        cache.insert(reply.key, response.clone(), ttl, Instant::now());
    }
    let _ = socket.send_to(&response, reply.peer);
}

fn respond(rules: &Rules, packet: &[u8]) -> Option<Vec<u8>> {
    let question = parse_question(packet)?;
    if question.name == delivery::PROBE_NAME {
        return build_empty(packet, &question);
    }
    if let Some(addresses) = lookup(rules, &question.name) {
        if addresses.is_empty() {
            // Fail-closed entry: NODATA for every type, never forwarded upstream.
            return build_empty(packet, &question);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cached_answer_is_served_with_the_new_id_and_then_expires() {
        let mut cache = Cache::new();
        let query = build_query_type(0x1111, "example.com", TYPE_A);
        let question = parse_question(&query).expect("a question");
        let response = build_response(&query, &question, &[Ipv4Addr::new(45, 91, 138, 24)], 120)
            .expect("a response");
        let key = (question.name.clone(), question.qtype);
        let now = Instant::now();
        cache.insert(key.clone(), response, 120, now);

        let hit = cache
            .get(&key, [0x22, 0x22], now + Duration::from_secs(1))
            .expect("the answer is still valid");
        assert_eq!(hit[0..2], [0x22, 0x22]);
        assert!(
            cache
                .get(&key, [0, 0], now + Duration::from_secs(400))
                .is_none()
        );
    }

    #[test]
    fn a_full_cache_drops_what_expires_first() {
        let mut cache = Cache::new();
        let now = Instant::now();
        for index in 0..CACHE_ENTRIES {
            cache.insert(
                (format!("host{index}.example"), TYPE_A),
                vec![0; 12],
                30,
                now,
            );
        }
        cache.insert(("later.example".to_owned(), TYPE_A), vec![0; 12], 600, now);
        assert!(cache.entries.len() <= CACHE_ENTRIES);
        assert!(
            cache
                .get(
                    &("later.example".to_owned(), TYPE_A),
                    [0, 0],
                    now + Duration::from_secs(1)
                )
                .is_some()
        );
    }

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
    fn a_blocked_rule_answers_no_address_instead_of_forwarding() {
        let mut rules = BTreeMap::new();
        rules.insert("gemini.google.com".to_owned(), Vec::new());
        let query = build_query_type(7, "gemini.google.com", TYPE_A);
        let response = respond(&rules, &query).expect("local blocked answer");
        assert_eq!(parse_answers(&response), Vec::<Ipv4Addr>::new());
        assert_eq!(response[3] & 0x0F, 0, "rcode must be NOERROR");
        let aaaa = build_query_type(8, "gemini.google.com", TYPE_AAAA);
        let response = respond(&rules, &aaaa).expect("local blocked answer");
        assert_eq!(parse_answers(&response), Vec::<Ipv4Addr>::new());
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

#[cfg(test)]
#[path = "relay_tests.rs"]
mod relay_tests;
