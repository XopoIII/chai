//! Loopback UDP delivery check for the DNS relay.
//!
//! A successful bind does not mean Windows will deliver UDP/53 to the socket:
//! a VPN's WFP filter can drop loopback queries before they arrive. The probe
//! asks the exact listener with a name the relay answers locally, so it does
//! not depend on rules, the cache, hosts or upstream resolvers.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use super::{TYPE_AAAA, build_empty, build_query_type, parse_question};

/// A reserved `.invalid` name (RFC 2606) every relay answers locally with an
/// empty answer, independent of the routing table and the network.
pub(crate) const PROBE_NAME: &str = "probe.chai.invalid";

/// One loopback UDP delivery state change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DeliveryEvent {
    /// Three consecutive probes got no expected reply from the local socket.
    Blocked { addr: SocketAddr, error: String },
    /// The expected reply arrived again after a blocked state.
    Recovered { addr: SocketAddr },
}

const BLOCK_AFTER: u8 = 3;
const INITIAL_DELAY: Duration = Duration::from_secs(2);
const RETRY_DELAY: Duration = Duration::from_secs(3);
const HEALTHY_DELAY: Duration = Duration::from_secs(30);
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const WAIT_SLICE: Duration = Duration::from_millis(100);

/// Sends a control query to the relay on `127.0.0.1:port` and requires the
/// exact locally synthesized answer, including the query id.
pub(crate) fn probe(port: u16, timeout: Duration) -> io::Result<()> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let client = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    client.set_read_timeout(Some(timeout))?;
    client.connect(addr)?;
    let id = client.local_addr()?.port();
    let query = build_query_type(id, PROBE_NAME, TYPE_AAAA);
    let expected = expected_reply(&query)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid probe query"))?;
    client.send(&query)?;
    let mut reply = [0u8; 512];
    let len = client.recv(&mut reply)?;
    if reply[..len] != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected DNS reply",
        ));
    }
    Ok(())
}

fn expected_reply(query: &[u8]) -> Option<Vec<u8>> {
    let question = parse_question(query)?;
    build_empty(query, &question)
}

#[derive(Debug, Default)]
struct Delivery {
    misses: u8,
}

impl Delivery {
    fn update(&mut self, success: bool) -> Option<bool> {
        let was_blocked = self.misses >= BLOCK_AFTER;
        self.misses = if success {
            0
        } else {
            self.misses.saturating_add(1)
        };
        let blocked = self.misses >= BLOCK_AFTER;
        (blocked != was_blocked).then_some(blocked)
    }
}

/// Starts one monitor per successful bind.
///
/// The returned receiver belongs to this relay only, so a late probe from a
/// relay that was stopped and replaced cannot overwrite a newer state.
pub(crate) fn spawn_monitor(port: u16, running: Arc<AtomicBool>) -> Receiver<DeliveryEvent> {
    let (sender, receiver) = mpsc::channel();
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    thread::spawn(move || {
        let mut state = Delivery::default();
        let mut delay = INITIAL_DELAY;
        loop {
            if !wait_while_running(&running, delay) {
                break;
            }
            let result = probe(port, PROBE_TIMEOUT);
            let change = state.update(result.is_ok());
            let event = match (change, result) {
                (Some(true), Err(error)) => Some(DeliveryEvent::Blocked {
                    addr,
                    error: error.to_string(),
                }),
                (Some(false), Ok(())) => Some(DeliveryEvent::Recovered { addr }),
                _ => None,
            };
            if let Some(event) = event
                && sender.send(event).is_err()
            {
                break;
            }
            delay = next_delay(state.misses);
        }
    });
    receiver
}

fn next_delay(misses: u8) -> Duration {
    if matches!(misses, 1 | 2) {
        RETRY_DELAY
    } else {
        HEALTHY_DELAY
    }
}

fn wait_while_running(running: &AtomicBool, total: Duration) -> bool {
    let mut waited = Duration::ZERO;
    while waited < total {
        if !running.load(Ordering::Relaxed) {
            return false;
        }
        let step = total.saturating_sub(waited).min(WAIT_SLICE);
        thread::sleep(step);
        waited += step;
    }
    running.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn only_sustained_failure_and_recovery_change_state() {
        let mut state = Delivery::default();
        let changes: Vec<_> = [false, false, true, false, false, false, false, true, true]
            .into_iter()
            .filter_map(|ok| state.update(ok))
            .collect();
        assert_eq!(changes, [true, false]);
    }

    #[test]
    fn probe_requires_our_answer_not_just_a_bound_socket() {
        let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = server.local_addr().unwrap().port();
        server
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        thread::scope(|scope| {
            scope.spawn(|| {
                answer_probe(&server, false);
                answer_probe(&server, true);
            });
            probe(port, Duration::from_secs(2)).unwrap();
            assert_eq!(
                probe(port, Duration::from_secs(2)).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        });
        assert!(probe(port, Duration::from_millis(100)).is_err());
    }

    fn answer_probe(server: &UdpSocket, corrupt: bool) {
        let mut buffer = [0u8; 512];
        let (len, from) = server.recv_from(&mut buffer).unwrap();
        let mut reply = expected_reply(&buffer[..len]).unwrap();
        if corrupt {
            reply[0] ^= 1;
        }
        server.send_to(&reply, from).unwrap();
    }

    #[test]
    fn a_running_relay_answers_without_rules_or_upstream() {
        let relay =
            crate::dns::start(0, BTreeMap::new(), Some("192.0.2.1:53".parse().unwrap())).unwrap();
        probe(relay.port, Duration::from_secs(2)).unwrap();
        relay.stop();
    }
}
