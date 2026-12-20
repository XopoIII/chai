//! Candidate racing and the TLS stall ladder.

use std::collections::BTreeSet;
use std::io::{Error, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use super::{CONNECT_GRACE, CONNECT_PAUSE, RACE_DELAY, STALL, Target, debug, dial, pump};
use crate::proxy::Health;

type HelloOutcome = (usize, Result<(TcpStream, Vec<u8>), String>);
type HelloResult = Result<(TcpStream, Vec<u8>), String>;
type OpenOutcome = (usize, Result<TcpStream, String>);

/// Replays the hello on racing candidates; the first answer wins.
#[expect(
    clippy::too_many_arguments,
    reason = "the ladder needs the client, the candidates and the payload it replays"
)]
pub(super) fn ladder(
    mut client: TcpStream,
    upstream: TcpStream,
    index: usize,
    targets: &[Target],
    hello: &[u8],
    host: &str,
    port: u16,
    health: &Health,
) -> std::io::Result<()> {
    let (sender, receiver) = mpsc::channel();
    let mut next = index;
    let mut started = 0_usize;
    let mut finished = 0_usize;
    let mut pending = BTreeSet::new();
    let mut marked = BTreeSet::new();
    spawn_hello(
        &sender,
        index,
        targets[index].clone(),
        Some(upstream),
        host,
        port,
        hello,
    );
    started += 1;
    next += 1;
    pending.insert(index);
    let mut next_at = Some(Instant::now() + RACE_DELAY);
    while next < targets.len() || finished < started {
        let due = started == finished || next_at.is_some_and(|at| Instant::now() >= at);
        if next < targets.len() && due {
            if started > finished && next_at.is_some_and(|at| Instant::now() >= at) {
                mark_pending(targets, &pending, &mut marked, health);
            }
            let target = targets[next].clone();
            spawn_hello(&sender, next, target, None, host, port, hello);
            pending.insert(next);
            started += 1;
            next += 1;
            next_at = Some(Instant::now() + RACE_DELAY);
            continue;
        }
        if next >= targets.len() && finished == started {
            break;
        }
        let message = receive(&receiver, next, targets.len(), next_at);
        let Some((index, result)) = message else {
            continue;
        };
        finished += 1;
        pending.remove(&index);
        let label = targets[index].label();
        match result {
            Ok((stream, answered)) => {
                health.recovered(&label);
                client.write_all(&answered)?;
                return pump(client, stream);
            }
            Err(error) => {
                let detail = format!("{label} stalled after the TLS hello: {error}");
                debug(&detail);
                if !marked.contains(&index) {
                    health.failed(&label);
                    marked.insert(index);
                }
            }
        }
    }
    Ok(())
}

/// Waits for one race result, or until the next candidate is due.
fn receive(
    receiver: &mpsc::Receiver<HelloOutcome>,
    next: usize,
    total: usize,
    next_at: Option<Instant>,
) -> Option<HelloOutcome> {
    if next < total {
        let wait = next_at.map_or(RACE_DELAY, |at| {
            at.saturating_duration_since(Instant::now())
        });
        receiver.recv_timeout(wait).ok()
    } else {
        receiver.recv().ok()
    }
}

/// Marks candidates that stayed silent past the race delay as failed once.
fn mark_pending(
    targets: &[Target],
    pending: &BTreeSet<usize>,
    marked: &mut BTreeSet<usize>,
    health: &Health,
) {
    let missing: Vec<usize> = pending
        .iter()
        .copied()
        .filter(|index| !marked.contains(index))
        .collect();
    for index in missing {
        let label = targets[index].label();
        debug(&format!("{label} is slow; racing the next candidate"));
        health.failed(&label);
        marked.insert(index);
    }
}

fn spawn_hello(
    sender: &mpsc::Sender<HelloOutcome>,
    index: usize,
    target: Target,
    initial: Option<TcpStream>,
    host: &str,
    port: u16,
    hello: &[u8],
) {
    let sender = sender.clone();
    let host = host.to_owned();
    let hello = hello.to_vec();
    thread::spawn(move || {
        let result: HelloResult = (|| -> std::io::Result<(TcpStream, Vec<u8>)> {
            let mut stream = match initial {
                Some(stream) => stream,
                None => match target {
                    Target::Relay(address) => dial::address(&address, port)?,
                    Target::Direct => dial::direct(&host, port)?,
                },
            };
            crate::keepalive::tune_stream(&stream);
            stream.write_all(&hello)?;
            let answered = first_byte(&mut stream)?;
            Ok((stream, answered))
        })()
        .map_err(|error| error.to_string());
        let _ = sender.send((index, result));
    });
}

/// Reads the first bytes a relay sends back, giving up after [`STALL`].
fn first_byte(upstream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    upstream.set_read_timeout(Some(STALL))?;
    let mut chunk = [0u8; 8192];
    let read = upstream.read(&mut chunk);
    let _ = upstream.set_read_timeout(None);
    match read {
        Ok(0) => Err(Error::new(
            ErrorKind::UnexpectedEof,
            "the relay closed the tunnel",
        )),
        Ok(read) => Ok(chunk[..read].to_vec()),
        Err(error) => Err(error),
    }
}

/// True when the payload holds a whole TLS handshake record, so it can be
/// replayed on another connection byte for byte.
pub(super) fn is_complete_tls(payload: &[u8]) -> bool {
    payload.len() >= 5
        && payload[0] == 0x16
        && payload[1] == 0x03
        && usize::from(u16::from_be_bytes([payload[3], payload[4]])) + 5 <= payload.len()
}

/// Opens the first candidate that accepts TCP, starting at `start`.
///
/// The first candidate is dialled immediately. If it has not connected after
/// [`RACE_DELAY`] the next one is dialled in parallel, so a stalled relay
/// cannot hold a CONNECT for the full dial timeout. Earlier candidates stay
/// preferred: a healthy first relay never starts a second connection.
fn open(
    targets: &[Target],
    start: usize,
    host: &str,
    port: u16,
    health: &Health,
    last_error: &mut Option<String>,
) -> Option<(TcpStream, usize)> {
    if start >= targets.len() {
        return None;
    }
    let (sender, receiver) = mpsc::channel::<OpenOutcome>();
    let mut next = start;
    let mut started = 0_usize;
    let mut finished = 0_usize;
    let mut next_at: Option<Instant> = None;
    let mut pending = BTreeSet::new();
    let mut marked = BTreeSet::new();
    while next < targets.len() || finished < started {
        let due = started == finished || next_at.is_some_and(|at| Instant::now() >= at);
        if next < targets.len() && due {
            if started > finished && next_at.is_some_and(|at| Instant::now() >= at) {
                mark_pending(targets, &pending, &mut marked, health);
            }
            let index = next;
            let target = targets[index].clone();
            let host_owned = host.to_owned();
            let sender = sender.clone();
            thread::spawn(move || {
                let result = match target {
                    Target::Relay(address) => dial::address(&address, port),
                    Target::Direct => dial::direct(&host_owned, port),
                }
                .map_err(|error| error.to_string());
                let _ = sender.send((index, result));
            });
            pending.insert(index);
            started += 1;
            next += 1;
            next_at = Some(Instant::now() + RACE_DELAY);
            continue;
        }
        if next >= targets.len() && finished == started {
            break;
        }
        let message = if next < targets.len() {
            let wait = next_at.map_or(RACE_DELAY, |at| {
                at.saturating_duration_since(Instant::now())
            });
            receiver.recv_timeout(wait).ok()
        } else {
            receiver.recv().ok()
        };
        let Some((index, result)) = message else {
            continue;
        };
        finished += 1;
        pending.remove(&index);
        let label = targets[index].label();
        match result {
            Ok(stream) => {
                crate::keepalive::tune_stream(&stream);
                return Some((stream, index));
            }
            Err(error) => {
                let detail = format!("{label} failed: {error}");
                debug(&detail);
                *last_error = Some(detail);
                if !marked.contains(&index) {
                    health.failed(&label);
                    marked.insert(index);
                }
            }
        }
    }
    None
}

/// Opens a candidate, retrying the whole set for [`CONNECT_GRACE`].
pub(super) fn open_retry(
    targets: &[Target],
    host: &str,
    port: u16,
    health: &Health,
    last_error: &mut Option<String>,
) -> Option<(TcpStream, usize)> {
    let started = Instant::now();
    if targets.is_empty() {
        return None;
    }
    loop {
        if let Some(found) = open(targets, 0, host, port, health, last_error) {
            return Some(found);
        }
        if started.elapsed() >= CONNECT_GRACE {
            return None;
        }
        debug("no relay reachable yet; waiting for the uplink");
        thread::sleep(CONNECT_PAUSE);
    }
}
