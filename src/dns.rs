//! Minimal DNS wire format and a scoped UDP relay for browser domains.
//!
//! Only names in the allowlist are answered locally; everything else is
//! forwarded to the resolver that was active before the command started.

use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

/// DNS record type A.
pub(crate) const TYPE_A: u16 = 1;

/// A parsed DNS question.
#[derive(Debug, Clone)]
pub(crate) struct Question {
    pub(crate) id: u16,
    pub(crate) name: String,
    pub(crate) qtype: u16,
    pub(crate) end: usize,
}

fn read_name(packet: &[u8], mut offset: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    loop {
        let length = usize::from(*packet.get(offset)?);
        offset += 1;
        if length == 0 {
            break;
        }
        if length & 0xC0 != 0 {
            return None;
        }
        let label = packet.get(offset..offset + length)?;
        labels.push(String::from_utf8_lossy(label).to_ascii_lowercase());
        offset += length;
        if labels.len() > 127 {
            return None;
        }
    }
    Some((labels.join("."), offset))
}

fn skip_name(packet: &[u8], mut offset: usize) -> Option<usize> {
    loop {
        let length = usize::from(*packet.get(offset)?);
        if length == 0 {
            return Some(offset + 1);
        }
        if length & 0xC0 == 0xC0 {
            return Some(offset + 2);
        }
        offset += 1 + length;
    }
}

/// Parses the first question of a DNS query.
pub(crate) fn parse_question(packet: &[u8]) -> Option<Question> {
    if packet.len() < 12 {
        return None;
    }
    let id = u16::from_be_bytes([packet[0], packet[1]]);
    let questions = u16::from_be_bytes([packet[4], packet[5]]);
    if questions != 1 {
        return None;
    }
    let (name, after) = read_name(packet, 12)?;
    let qtype = u16::from_be_bytes([*packet.get(after)?, *packet.get(after + 1)?]);
    Some(Question {
        id,
        name,
        qtype,
        end: after + 4,
    })
}

/// Builds a recursive A query for a name.
pub(crate) fn build_query(id: u16, name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&0x0100u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    for label in name.split('.').filter(|label| !label.is_empty()) {
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
    out.extend_from_slice(&TYPE_A.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out
}

/// Builds an A response for a parsed query.
pub(crate) fn build_response(
    packet: &[u8],
    question: &Question,
    addresses: &[Ipv4Addr],
    ttl: u32,
) -> Option<Vec<u8>> {
    if question.end > packet.len() || addresses.is_empty() {
        return None;
    }
    let request_flags = u16::from_be_bytes([packet[2], packet[3]]);
    let flags = 0x8000 | (request_flags & 0x0100) | 0x0080;
    let mut out = Vec::with_capacity(question.end + addresses.len() * 16);
    out.extend_from_slice(&question.id.to_be_bytes());
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(addresses.len() as u16).to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&packet[12..question.end]);
    for address in addresses {
        out.extend_from_slice(&[0xC0, 0x0C]);
        out.extend_from_slice(&TYPE_A.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&ttl.to_be_bytes());
        out.extend_from_slice(&4u16.to_be_bytes());
        out.extend_from_slice(&address.octets());
    }
    Some(out)
}

/// Extracts A records from a DNS response.
pub(crate) fn parse_answers(packet: &[u8]) -> Vec<Ipv4Addr> {
    let mut addresses = Vec::new();
    if packet.len() < 12 {
        return addresses;
    }
    let questions = u16::from_be_bytes([packet[4], packet[5]]);
    let answers = u16::from_be_bytes([packet[6], packet[7]]);
    let mut offset = 12;
    for _ in 0..questions {
        let Some(next) = skip_name(packet, offset) else {
            return addresses;
        };
        offset = next.saturating_add(4);
    }
    for _ in 0..answers {
        let Some(next) = skip_name(packet, offset) else {
            return addresses;
        };
        offset = next;
        let Some(record_type) = packet.get(offset..offset + 2) else {
            return addresses;
        };
        let record_type = u16::from_be_bytes([record_type[0], record_type[1]]);
        let Some(rdlength) = packet.get(offset + 8..offset + 10) else {
            return addresses;
        };
        let rdlength = usize::from(u16::from_be_bytes([rdlength[0], rdlength[1]]));
        let data = offset + 10;
        if record_type == TYPE_A
            && rdlength == 4
            && let Some(bytes) = packet.get(data..data + 4)
        {
            addresses.push(Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]));
        }
        offset = data.saturating_add(rdlength);
    }
    addresses
}

/// A running UDP DNS relay.
#[derive(Debug)]
pub(crate) struct DnsRelay {
    pub(crate) port: u16,
    running: Arc<AtomicBool>,
}

impl DnsRelay {
    /// Asks the relay loop to stop.
    pub(crate) fn stop(&self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

/// Starts the relay on `127.0.0.1:port` (0 picks a free port).
pub(crate) fn start(
    port: u16,
    rules: BTreeMap<String, Vec<Ipv4Addr>>,
    upstream: Option<SocketAddr>,
) -> io::Result<DnsRelay> {
    let socket = UdpSocket::bind(("127.0.0.1", port))?;
    let port = socket.local_addr()?.port();
    socket.set_nonblocking(true)?;
    let running = Arc::new(AtomicBool::new(true));
    let stop = Arc::clone(&running);
    thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        while stop.load(Ordering::Relaxed) {
            match socket.recv_from(&mut buffer) {
                Ok((length, peer)) => {
                    let packet = &buffer[..length];
                    let response = answer(&rules, packet);
                    let answer = response.or_else(|| forward(upstream, packet));
                    if let Some(answer) = answer {
                        let _ = socket.send_to(&answer, peer);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
    });
    Ok(DnsRelay { port, running })
}

fn answer(rules: &BTreeMap<String, Vec<Ipv4Addr>>, packet: &[u8]) -> Option<Vec<u8>> {
    let question = parse_question(packet)?;
    if question.qtype != TYPE_A {
        return None;
    }
    let addresses = lookup(rules, &question.name)?;
    build_response(packet, &question, &addresses, 60)
}

fn lookup(rules: &BTreeMap<String, Vec<Ipv4Addr>>, name: &str) -> Option<Vec<Ipv4Addr>> {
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

/// Sends a query to a local relay and returns the A records.
pub(crate) fn query(port: u16, name: &str) -> Option<Vec<Ipv4Addr>> {
    let socket = UdpSocket::bind(("127.0.0.1", 0)).ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let id = 0x4348;
    let request = build_query(id, name);
    socket.send_to(&request, ("127.0.0.1", port)).ok()?;
    let mut buffer = [0u8; 4096];
    let length = socket.recv(&mut buffer).ok()?;
    let response = &buffer[..length];
    if response.len() < 2 || u16::from_be_bytes([response[0], response[1]]) != id {
        return None;
    }
    Some(parse_answers(response))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_and_question_round_trip() {
        let query = build_query(7, "gemini.google.com");
        let question = parse_question(&query).unwrap();
        assert_eq!(question.id, 7);
        assert_eq!(question.name, "gemini.google.com");
        assert_eq!(question.qtype, TYPE_A);
    }

    #[test]
    fn response_carries_the_answers() {
        let query = build_query(9, "aistudio.google.com");
        let question = parse_question(&query).unwrap();
        let addresses = vec![Ipv4Addr::new(45, 131, 64, 204)];
        let response = build_response(&query, &question, &addresses, 60).unwrap();
        assert_eq!(parse_answers(&response), addresses);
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
}
