//! EDNS Client Subnet resolution for CDNs that refuse answers without it.
//!
//! Some Roblox CDN names return only a CNAME when the query carries no client
//! subnet, and the CNAME target then has no A record. Asking a public resolver
//! with an explicit subnet yields the real address, which is reachable
//! directly. Nothing here goes through the relay: only DNS is repaired.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::OnceLock;
use std::time::Duration;

use crate::dns::{self, TYPE_A};

/// Domains that need an EDNS Client Subnet to resolve at all.
pub(crate) const SUFFIXES: &[&str] = &["rbxcdn.com"];

/// Public resolver that forwards the EDNS option for most zones.
const RESOLVER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 53);

/// Authoritative server for the Roblox zone, which applies the subnet itself.
const AUTHORITATIVE: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(128, 116, 64, 1)), 53);

/// Client subnet advertised to the authoritative servers (the relay's country).
const DEFAULT_SUBNET: (Ipv4Addr, u8) = (Ipv4Addr::new(45, 131, 64, 0), 24);

/// The configured subnet, set once at startup.
static SUBNET: OnceLock<(Ipv4Addr, u8)> = OnceLock::new();
const MAX_HOPS: usize = 6;

/// Installs the ECS subnet from the config; the default stays when absent.
pub(crate) fn configure(subnet: Option<&str>) -> Result<(), String> {
    let value = match subnet {
        Some(text) => parse_subnet(text)?,
        None => DEFAULT_SUBNET,
    };
    let _ = SUBNET.set(value);
    Ok(())
}

/// Parses `a.b.c.d/prefix` or a bare IPv4 address with a /24 prefix.
fn parse_subnet(text: &str) -> Result<(Ipv4Addr, u8), String> {
    let (address, prefix) = match text.split_once('/') {
        Some((address, prefix)) => {
            let prefix: u8 = prefix
                .parse()
                .map_err(|_| format!("invalid ECS prefix in {text}"))?;
            (address, Some(prefix))
        }
        None => (text, None),
    };
    let address: Ipv4Addr = address
        .parse()
        .map_err(|_| format!("invalid ECS subnet {text}"))?;
    let prefix = prefix.unwrap_or(24);
    if prefix > 32 {
        return Err(format!("invalid ECS prefix in {text}"));
    }
    Ok((masked(address, prefix), prefix))
}

/// Clears the host bits so the advertised subnet is canonical.
fn masked(address: Ipv4Addr, prefix: u8) -> Ipv4Addr {
    if prefix == 0 {
        return Ipv4Addr::UNSPECIFIED;
    }
    let bits = u32::from(address);
    let mask = u32::MAX << (32 - prefix);
    Ipv4Addr::from(bits & mask)
}

fn subnet() -> (Ipv4Addr, u8) {
    *SUBNET.get().unwrap_or(&DEFAULT_SUBNET)
}

/// Returns true when a name belongs to a domain that needs ECS.
pub(crate) fn matches(name: &str) -> bool {
    SUFFIXES
        .iter()
        .any(|suffix| name == *suffix || name.ends_with(&format!(".{suffix}")))
}

/// Follows the CNAME chain and returns the first A records found.
pub(crate) fn resolve(name: &str) -> Option<Vec<Ipv4Addr>> {
    let mut current = name.to_ascii_lowercase();
    for _ in 0..MAX_HOPS {
        let mut next = None;
        for response in ask(&current) {
            let records = dns::parse_records(&response);
            let addresses: Vec<Ipv4Addr> =
                records.iter().filter_map(|record| record.address).collect();
            if !addresses.is_empty() {
                return Some(addresses);
            }
            if let Some(target) = records.iter().find_map(|record| record.target.clone()) {
                next = Some(target);
            }
        }
        current = next?;
    }
    None
}

/// Asks both the public resolver and the zone authority, keeping replies.
fn ask(name: &str) -> Vec<Vec<u8>> {
    let query = build_query(name);
    [RESOLVER, AUTHORITATIVE]
        .iter()
        .filter_map(|server| query_server(*server, &query))
        .collect()
}

fn query_server(server: SocketAddr, query: &[u8]) -> Option<Vec<u8>> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    socket.connect(server).ok()?;
    socket.send(query).ok()?;
    let mut buffer = [0u8; 4096];
    let length = socket.recv(&mut buffer).ok()?;
    Some(buffer[..length].to_vec())
}

fn build_query(name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0x4347u16.to_be_bytes());
    out.extend_from_slice(&0x0100u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    for label in name.split('.').filter(|label| !label.is_empty()) {
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
    out.extend_from_slice(&TYPE_A.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    // OPT pseudo-record carrying an EDNS Client Subnet option.
    out.push(0);
    out.extend_from_slice(&41u16.to_be_bytes());
    out.extend_from_slice(&1232u16.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    let (subnet, prefix) = subnet();
    let octets = subnet.octets();
    let address_len = usize::from(prefix).div_ceil(8);
    let option_data = 4 + address_len;
    out.extend_from_slice(&((4 + option_data) as u16).to_be_bytes());
    out.extend_from_slice(&8u16.to_be_bytes());
    out.extend_from_slice(&(option_data as u16).to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.push(prefix);
    out.push(0);
    out.extend_from_slice(&octets[..address_len]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_only_the_known_suffixes() {
        assert!(matches("rbxcdn.com"));
        assert!(matches("tr.rbxcdn.com"));
        assert!(matches("images.rbxcdn.com"));
        assert!(!matches("notrbxcdn.com"));
        assert!(!matches("example.com"));
    }

    #[test]
    fn a_subnet_is_masked_and_validated() {
        assert_eq!(
            parse_subnet("45.131.64.77/24").ok(),
            Some((Ipv4Addr::new(45, 131, 64, 0), 24))
        );
        assert_eq!(
            parse_subnet("8.8.8.8").ok(),
            Some((Ipv4Addr::new(8, 8, 8, 0), 24))
        );
        assert_eq!(
            parse_subnet("10.1.2.3/16").ok(),
            Some((Ipv4Addr::new(10, 1, 0, 0), 16))
        );
        assert!(parse_subnet("10.1.2.3/33").is_err());
        assert!(parse_subnet("nope").is_err());
    }

    #[test]
    fn query_is_well_formed_and_carries_ecs() {
        let query = build_query("tr.rbxcdn.com");
        let question = dns::parse_question(&query).unwrap();
        assert_eq!(question.name, "tr.rbxcdn.com");
        assert_eq!(question.qtype, TYPE_A);
        // The OPT record follows the question with one address octet set.
        assert!(query.len() > question.end);
        assert_eq!(query[question.end], 0);
        assert_eq!(
            u16::from_be_bytes([query[question.end + 1], query[question.end + 2]]),
            41
        );
    }
}
