//! Candidate racing and the TLS stall ladder.

use std::collections::BTreeSet;
use std::io::{Error, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use super::{
    CONNECT_GRACE, CONNECT_PAUSE, MAX_RACE_BACKUPS, RACE_BACKUP_STAGGER, RACE_DELAY, STALL, Target,
    debug, dial, pump,
};
use crate::proxy::Health;

type HelloOutcome = (usize, Result<(TcpStream, Vec<u8>), String>);
type HelloResult = Result<(TcpStream, Vec<u8>), String>;
type OpenOutcome = (usize, Result<TcpStream, String>);

/// Schedules the first candidate, then staggered backups after the race delay.
struct Race {
    next: usize,
    started: usize,
    finished: usize,
    backups: usize,
    next_at: Option<Instant>,
}

impl Race {
    fn new(start: usize) -> Self {
        Self {
            next: start,
            started: 0,
            finished: 0,
            backups: 0,
            next_at: None,
        }
    }

    fn active(&self) -> bool {
        self.started > self.finished
    }

    /// Returns the candidate index to start now, when one is due.
    fn due(&mut self, total: usize, now: Instant) -> Option<usize> {
        if self.next >= total {
            return None;
        }
        if !self.active() {
            let index = self.next;
            self.next += 1;
            self.started += 1;
            self.backups = 0;
            self.next_at = Some(now + RACE_DELAY);
            return Some(index);
        }
        let at = self.next_at?;
        if now < at || self.backups >= MAX_RACE_BACKUPS {
            return None;
        }
        let index = self.next;
        self.next += 1;
        self.started += 1;
        self.backups += 1;
        self.next_at = Some(now + RACE_BACKUP_STAGGER);
        Some(index)
    }

    /// When the next spawn is due, or `None` to wait for a race result.
    fn wait_until(&self, total: usize) -> Option<Instant> {
        if self.next >= total || self.backups >= MAX_RACE_BACKUPS {
            return None;
        }
        self.next_at
    }

    fn finish(&mut self) {
        self.finished += 1;
    }
}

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
    let mut race = Race::new(index + 1);
    race.started = 1;
    race.next_at = Some(Instant::now() + RACE_DELAY);
    let mut pending = BTreeSet::new();
    let mut penalized = BTreeSet::new();
    spawn_hello(
        &sender,
        index,
        targets[index].clone(),
        Some(upstream),
        host,
        port,
        hello,
    );
    pending.insert(index);
    while race.next < targets.len() || race.active() {
        let now = Instant::now();
        if let Some(next) = race.due(targets.len(), now) {
            if race.backups == 1 {
                mark_pending(targets, &pending, &mut penalized, health);
            }
            spawn_hello(
                &sender,
                next,
                targets[next].clone(),
                None,
                host,
                port,
                hello,
            );
            pending.insert(next);
            continue;
        }
        let message = match race.wait_until(targets.len()) {
            Some(at) => receiver
                .recv_timeout(at.saturating_duration_since(Instant::now()))
                .ok(),
            None => receiver.recv().ok(),
        };
        let Some((index, result)) = message else {
            continue;
        };
        race.finish();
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
                health.failed(&label);
            }
        }
    }
    Ok(())
}

/// Penalizes candidates that stayed silent past the race delay once.
fn mark_pending(
    targets: &[Target],
    pending: &BTreeSet<usize>,
    penalized: &mut BTreeSet<usize>,
    health: &Health,
) {
    let missing: Vec<usize> = pending
        .iter()
        .copied()
        .filter(|index| !penalized.contains(index))
        .collect();
    for index in missing {
        let label = targets[index].label();
        debug(&format!("{label} is slow; racing the next candidate"));
        health.slow(&label);
        penalized.insert(index);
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
    let mut race = Race::new(start);
    let mut pending = BTreeSet::new();
    let mut penalized = BTreeSet::new();
    while race.next < targets.len() || race.active() {
        let now = Instant::now();
        if let Some(index) = race.due(targets.len(), now) {
            if race.backups == 1 {
                mark_pending(targets, &pending, &mut penalized, health);
            }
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
            continue;
        }
        let message = match race.wait_until(targets.len()) {
            Some(at) => receiver
                .recv_timeout(at.saturating_duration_since(Instant::now()))
                .ok(),
            None => receiver.recv().ok(),
        };
        let Some((index, result)) = message else {
            continue;
        };
        race.finish();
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
                health.failed(&label);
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
