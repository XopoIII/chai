//! DNS wire format: parsing queries, building answers, and client lookups.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::Duration;

use super::{TYPE_A, TYPE_AAAA, TYPE_CNAME};

/// A parsed DNS question.
#[derive(Debug, Clone)]
pub(crate) struct Question {
    pub(crate) id: u16,
    pub(crate) name: String,
    pub(crate) qtype: u16,
    pub(crate) end: usize,
}

fn read_name(packet: &[u8], start: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut offset = start;
    let mut end: Option<usize> = None;
    let mut jumps = 0;
    loop {
        let length = usize::from(*packet.get(offset)?);
        if length & 0xC0 == 0xC0 {
            let low = usize::from(*packet.get(offset + 1)?);
            if end.is_none() {
                end = Some(offset + 2);
            }
            offset = ((length & 0x3F) << 8) | low;
            jumps += 1;
            if jumps > 8 {
                return None;
            }
            continue;
        }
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
    Some((labels.join("."), end.unwrap_or(offset)))
}

/// One answer record of a DNS response.
#[derive(Debug)]
pub(crate) struct Record {
    pub(crate) target: Option<String>,
    pub(crate) address: Option<Ipv4Addr>,
}

/// Parses the answer section of a DNS response.
pub(crate) fn parse_records(packet: &[u8]) -> Vec<Record> {
    let mut records = Vec::new();
    if packet.len() < 12 {
        return records;
    }
    let questions = u16::from_be_bytes([packet[4], packet[5]]);
    let answers = u16::from_be_bytes([packet[6], packet[7]]);
    let mut offset = 12;
    for _ in 0..questions {
        let Some(next) = skip_name(packet, offset) else {
            return records;
        };
        offset = next.saturating_add(4);
    }
    for _ in 0..answers {
        let Some((_, next)) = read_name(packet, offset) else {
            return records;
        };
        offset = next;
        let Some(fixed) = packet.get(offset..offset + 10) else {
            return records;
        };
        let kind = u16::from_be_bytes([fixed[0], fixed[1]]);
        let length = usize::from(u16::from_be_bytes([fixed[8], fixed[9]]));
        let data = offset + 10;
        let target = if kind == TYPE_CNAME {
            read_name(packet, data).map(|(value, _)| value)
        } else {
            None
        };
        let address = if kind == TYPE_A && length == 4 {
            packet
                .get(data..data + 4)
                .map(|bytes| Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]))
        } else {
            None
        };
        records.push(Record { target, address });
        offset = data.saturating_add(length);
    }
    records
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

/// Builds a recursive query of the given type for a name.
pub(crate) fn build_query_type(id: u16, name: &str, qtype: u16) -> Vec<u8> {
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
    out.extend_from_slice(&qtype.to_be_bytes());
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

/// Extracts AAAA records from a DNS response.
pub(crate) fn parse_answers_v6(packet: &[u8]) -> Vec<Ipv6Addr> {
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
        if record_type == TYPE_AAAA
            && rdlength == 16
            && let Some(bytes) = packet.get(data..data + 16)
        {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(bytes);
            addresses.push(Ipv6Addr::from(octets));
        }
        offset = data.saturating_add(rdlength);
    }
    addresses
}

/// Sends an AAAA query to a local relay and returns any IPv6 answers.
///
/// Routed names answer NODATA here; a non-empty result means a real AAAA
/// leaked around the relay.
pub(crate) fn query_aaaa(port: u16, name: &str) -> Option<Vec<Ipv6Addr>> {
    let socket = UdpSocket::bind(("127.0.0.1", 0)).ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let id = 0x434c;
    let request = build_query_type(id, name, TYPE_AAAA);
    socket.send_to(&request, ("127.0.0.1", port)).ok()?;
    let mut buffer = [0u8; 4096];
    let length = socket.recv(&mut buffer).ok()?;
    let response = &buffer[..length];
    if response.len() < 2 || u16::from_be_bytes([response[0], response[1]]) != id {
        return None;
    }
    Some(parse_answers_v6(response))
}

/// The smallest TTL in the answer section, or `None` when there is no answer.
///
/// A cache uses this: a response with no records (NODATA, NXDOMAIN, SERVFAIL)
/// has nothing to remember, and a chain of CNAMEs shares the smallest lifetime
/// of the records that make it up.
pub(crate) fn min_ttl(packet: &[u8]) -> Option<u32> {
    if packet.len() < 12 {
        return None;
    }
    let questions = u16::from_be_bytes([packet[4], packet[5]]);
    let answers = u16::from_be_bytes([packet[6], packet[7]]);
    let mut offset = 12;
    for _ in 0..questions {
        offset = skip_name(packet, offset)?.saturating_add(4);
    }
    let mut ttl: Option<u32> = None;
    for _ in 0..answers {
        offset = skip_name(packet, offset)?;
        let lifetime = packet.get(offset + 4..offset + 8)?;
        let record_ttl = u32::from_be_bytes([lifetime[0], lifetime[1], lifetime[2], lifetime[3]]);
        let length = packet.get(offset + 8..offset + 10)?;
        let length = usize::from(u16::from_be_bytes([length[0], length[1]]));
        offset = offset.saturating_add(10).saturating_add(length);
        if offset > packet.len() {
            return None;
        }
        ttl = Some(ttl.map_or(record_ttl, |current| current.min(record_ttl)));
    }
    ttl
}

/// Builds a NOERROR response with no answer records.
pub(crate) fn build_empty(packet: &[u8], question: &Question) -> Option<Vec<u8>> {
    if question.end > packet.len() {
        return None;
    }
    let request_flags = u16::from_be_bytes([packet[2], packet[3]]);
    let flags = 0x8000 | (request_flags & 0x0100) | 0x0080;
    let mut out = Vec::with_capacity(question.end);
    out.extend_from_slice(&question.id.to_be_bytes());
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&packet[12..question.end]);
    Some(out)
}

/// Asks a specific resolver and returns the A records.
pub(crate) fn resolve_via(server: SocketAddr, name: &str) -> Option<Vec<Ipv4Addr>> {
    resolve_via_timeout(server, name, 2)
}

/// Asks a specific resolver, waiting no longer than `seconds`.
pub(crate) fn resolve_via_timeout(
    server: SocketAddr,
    name: &str,
    seconds: u64,
) -> Option<Vec<Ipv4Addr>> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket
        .set_read_timeout(Some(Duration::from_secs(seconds.max(1))))
        .ok()?;
    let id = 0x434a;
    let request = build_query_type(id, name, TYPE_A);
    socket.send_to(&request, server).ok()?;
    let mut buffer = [0u8; 4096];
    let length = socket.recv(&mut buffer).ok()?;
    let response = &buffer[..length];
    if response.len() < 2 || u16::from_be_bytes([response[0], response[1]]) != id {
        return None;
    }
    Some(parse_answers(response))
}

/// Sends a query to a local relay and returns the A records.
pub(crate) fn query(port: u16, name: &str) -> Option<Vec<Ipv4Addr>> {
    query_type(port, name, TYPE_A)
}

/// Sends a query of the given type to a local relay and returns the A records.
pub(crate) fn query_type(port: u16, name: &str, qtype: u16) -> Option<Vec<Ipv4Addr>> {
    let socket = UdpSocket::bind(("127.0.0.1", 0)).ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let id = 0x4348;
    let request = build_query_type(id, name, qtype);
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
    use crate::dns::TYPE_AAAA;

    #[test]
    fn the_smallest_ttl_of_an_answer_is_reported() {
        let query = build_query_type(7, "gemini.google.com", TYPE_A);
        let question = parse_question(&query).expect("a question");
        let response = build_response(&query, &question, &[Ipv4Addr::new(45, 91, 138, 24)], 60)
            .expect("a response");
        assert_eq!(min_ttl(&response), Some(60));
        assert_eq!(
            min_ttl(&build_empty(&query, &question).expect("an empty answer")),
            None
        );
        assert_eq!(min_ttl(&[]), None);
    }

    #[test]
    fn query_and_question_round_trip() {
        let query = build_query_type(7, "gemini.google.com", TYPE_A);
        let question = parse_question(&query).unwrap();
        assert_eq!(question.id, 7);
        assert_eq!(question.name, "gemini.google.com");
        assert_eq!(question.qtype, TYPE_A);
    }

    #[test]
    fn response_carries_the_answers() {
        let query = build_query_type(9, "aistudio.google.com", TYPE_A);
        let question = parse_question(&query).unwrap();
        let addresses = vec![Ipv4Addr::new(45, 131, 64, 204)];
        let response = build_response(&query, &question, &addresses, 60).unwrap();
        assert_eq!(parse_answers(&response), addresses);
    }

    #[test]
    fn every_address_of_a_multi_answer_is_written() {
        let addresses = vec![
            Ipv4Addr::new(45, 131, 64, 204),
            Ipv4Addr::new(45, 131, 64, 205),
        ];
        let query = build_query_type(5, "chatgpt.com", TYPE_A);
        let question = parse_question(&query).unwrap();
        let response = build_response(&query, &question, &addresses, 60).unwrap();
        assert_eq!(parse_answers(&response), addresses);
    }

    #[test]
    fn empty_response_keeps_the_question() {
        let query = build_query_type(4, "chatgpt.com", TYPE_AAAA);
        let question = parse_question(&query).unwrap();
        let response = build_empty(&query, &question).unwrap();
        assert_eq!(response.len(), question.end);
        assert_eq!(parse_answers(&response), Vec::<Ipv4Addr>::new());
        assert_eq!(parse_answers_v6(&response), Vec::<Ipv6Addr>::new());
    }

    #[test]
    fn aaaa_answers_are_parsed_instead_of_silently_lost() {
        let query = build_query_type(5, "gemini.google.com", TYPE_AAAA);
        let question = parse_question(&query).unwrap();
        let mut response = query.clone();
        response[2..4].copy_from_slice(&0x8180u16.to_be_bytes());
        response[6..8].copy_from_slice(&1u16.to_be_bytes());
        response.extend_from_slice(&[0xc0, 0x0c]);
        response.extend_from_slice(&TYPE_AAAA.to_be_bytes());
        response.extend_from_slice(&1u16.to_be_bytes());
        response.extend_from_slice(&60u32.to_be_bytes());
        response.extend_from_slice(&16u16.to_be_bytes());
        response.extend_from_slice(&[0x20, 0x01, 0x48, 0x60, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(question.name, "gemini.google.com");
        let parsed = parse_answers_v6(&response);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].to_string(), "2001:4860::1");
    }
}
