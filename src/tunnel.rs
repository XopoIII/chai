//! One CONNECT tunnel: relay choice, the TLS stall ladder and the byte pump.
//!
//! TLS is never parsed. The only thing the proxy assumes is that a client
//! speaks first: an HTTPS client sends its hello immediately, and a relay that
//! accepts TCP but never answers that hello would otherwise hold the request
//! until the client gives up. A complete hello is therefore replayed on the
//! next candidate when the first one stays silent, and a relay that talks back
//! is remembered as healthy.

use std::io::{Error, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::thread;
use std::time::Duration;

use crate::proxy::{Health, Pins, debug};

/// An HTTPS client sends its hello right away; anything slower is not one.
const FIRST_PAYLOAD: Duration = Duration::from_secs(2);

/// How long a relay may stay silent after a complete TLS hello.
#[cfg(not(test))]
const STALL: Duration = Duration::from_secs(10);
#[cfg(test)]
const STALL: Duration = Duration::from_millis(200);

/// How long a CONNECT waits for the uplink to come back before answering 502.
///
/// A VPN reconnect or a route change blackholes the relay for a few seconds;
/// retrying inside the same CONNECT turns an error in the client into a slow
/// response.
#[cfg(not(test))]
const CONNECT_GRACE: Duration = Duration::from_secs(5);
#[cfg(test)]
const CONNECT_GRACE: Duration = Duration::from_millis(120);

/// Pause between two attempts inside the grace window.
#[cfg(not(test))]
const CONNECT_PAUSE: Duration = Duration::from_millis(500);
#[cfg(test)]
const CONNECT_PAUSE: Duration = Duration::from_millis(20);

/// Upper bound on the CONNECT request line and headers.
const MAX_HEAD: usize = 32_768;

/// Upper bound on one dial, in seconds.
const DIAL: u64 = 10;

/// The answer for a peer that reached the port without the token.
const PROXY_AUTH_REQUIRED: &[u8] = b"HTTP/1.1 407 Proxy Authentication Required\r\n\
    Proxy-Authenticate: Basic realm=\"chai\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

/// Where one connection can go.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Relay(String),
    Direct,
}

impl Target {
    fn label(&self) -> String {
        match self {
            Target::Relay(address) => address.clone(),
            Target::Direct => "direct".to_owned(),
        }
    }
}

/// What the client sent before the tunnel could be pumped.
enum First {
    /// A payload to forward; the ladder may replay it.
    Payload(Vec<u8>),
    /// The client is silent, so the server speaks first: pump without a ladder.
    Slow,
    /// The client closed before sending anything.
    Closed,
}

/// The CONNECT request as it arrived, plus any bytes that followed it.
struct Head {
    request: String,
    leftover: Vec<u8>,
}

/// Serves one accepted connection until both directions close.
pub(crate) fn handle(
    mut client: TcpStream,
    routes: &Pins,
    health: &Health,
    token: Option<&str>,
) -> std::io::Result<()> {
    client.set_read_timeout(Some(Duration::from_secs(20)))?;
    let Some(head) = read_head(&mut client)? else {
        return Ok(());
    };
    // Only a peer that arrived over an interface carries a token; loopback is
    // the same user and never asks for one.
    if let Some(token) = token
        && !crate::auth::authorized(&head.request, token)
    {
        let _ = client.write_all(PROXY_AUTH_REQUIRED);
        return Ok(());
    }
    let Some((host, port)) = connect_target(&head.request) else {
        let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        return Ok(());
    };

    let targets = targets(&host, routes, health);
    let Some((mut upstream, index)) = open_retry(&targets, &host, port, health) else {
        let _ = client.write_all(gateway_timeout(&targets).as_bytes());
        return Ok(());
    };
    let _ = upstream.set_nonblocking(false);

    client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")?;
    let first = first_payload(&mut client, head.leftover)?;
    // A tunnel that turned out to speak later must not inherit the short
    // first-payload timeout: the pump may idle for minutes.
    client.set_read_timeout(None)?;
    let first = match first {
        First::Closed => return Ok(()),
        First::Slow => return pump(client, upstream),
        First::Payload(payload) => payload,
    };

    if is_complete_tls(&first) {
        return ladder(
            client, upstream, index, &targets, &first, &host, port, health,
        );
    }
    if let Err(error) = upstream.write_all(&first) {
        debug(&format!("the relay dropped the first payload: {error}"));
        return Ok(());
    }
    pump(client, upstream)
}

/// The 502 a client sees when no candidate answered, with the reason in it.
///
/// A bare `502 Bad Gateway` is what makes a support thread start from scratch:
/// the client shows nothing, and the user cannot tell a dead uplink from a relay
/// that was set aside. The body names the condition and the command that helps.
fn gateway_timeout(targets: &[Target]) -> String {
    let relays = targets
        .iter()
        .filter(|target| matches!(target, Target::Relay(_)))
        .count();
    let reason = if relays == 0 {
        "no relay is configured for this host; `chai doctor` shows the routing table"
    } else {
        "every relay stayed silent; `chai check` shows which one answers"
    };
    let body = format!("chai: {reason}\n");
    format!(
        "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
}

/// Reads the CONNECT request; `None` means the client left without one.
fn read_head(client: &mut TcpStream) -> std::io::Result<Option<Head>> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        let read = client.read(&mut chunk)?;
        if read == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(position) = find_headers_end(&buffer) {
            break position;
        }
        if buffer.len() > MAX_HEAD {
            return Ok(None);
        }
    };
    let request = String::from_utf8_lossy(&buffer[..end]).to_string();
    let leftover = buffer[end..].to_vec();
    Ok(Some(Head { request, leftover }))
}

/// Extracts the host and port from a CONNECT request line.
fn connect_target(head: &str) -> Option<(String, u16)> {
    let first = head.lines().next().unwrap_or("");
    let mut request = first.split_whitespace();
    let method = request.next().unwrap_or("");
    let target = request.next().unwrap_or("");
    if !method.eq_ignore_ascii_case("CONNECT") {
        return None;
    }
    split_host_port(target)
}

/// Waits for the first bytes the client sends into the tunnel.
fn first_payload(client: &mut TcpStream, leftover: Vec<u8>) -> std::io::Result<First> {
    if !leftover.is_empty() {
        return Ok(First::Payload(leftover));
    }
    client.set_read_timeout(Some(FIRST_PAYLOAD))?;
    let mut chunk = [0u8; 8192];
    match client.read(&mut chunk) {
        Ok(0) => Ok(First::Closed),
        Ok(read) => Ok(First::Payload(chunk[..read].to_vec())),
        Err(error) if is_timeout(&error) => Ok(First::Slow),
        Err(error) => Err(error),
    }
}

fn is_timeout(error: &Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

/// Replays the hello on the next candidate while every relay stays silent.
#[expect(
    clippy::too_many_arguments,
    reason = "the ladder needs the client, the candidates and the payload it replays"
)]
fn ladder(
    mut client: TcpStream,
    mut upstream: TcpStream,
    mut index: usize,
    targets: &[Target],
    hello: &[u8],
    host: &str,
    port: u16,
    health: &Health,
) -> std::io::Result<()> {
    loop {
        let label = targets[index].label();
        if upstream.write_all(hello).is_err() {
            debug(&format!("{label} dropped the TLS hello"));
        } else {
            match first_byte(&mut upstream) {
                Ok(answered) => {
                    health.recovered(&label);
                    client.write_all(&answered)?;
                    return pump(client, upstream);
                }
                Err(error) => debug(&format!("{label} stalled after the TLS hello: {error}")),
            }
        }
        health.failed(&label);
        let Some((next, at)) = open(targets, index + 1, host, port, health) else {
            return Ok(());
        };
        upstream = next;
        index = at;
    }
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
fn is_complete_tls(payload: &[u8]) -> bool {
    payload.len() >= 5
        && payload[0] == 0x16
        && payload[1] == 0x03
        && usize::from(u16::from_be_bytes([payload[3], payload[4]])) + 5 <= payload.len()
}

/// Candidate addresses for one host, failed relays last.
fn targets(host: &str, routes: &Pins, health: &Health) -> Vec<Target> {
    let addresses = routes.get(host).cloned().unwrap_or_default();
    if addresses.is_empty() {
        return vec![Target::Direct];
    }
    health
        .order(addresses)
        .into_iter()
        .map(Target::Relay)
        .collect()
}

/// Opens the first candidate that accepts TCP, starting at `start`.
fn open(
    targets: &[Target],
    start: usize,
    host: &str,
    port: u16,
    health: &Health,
) -> Option<(TcpStream, usize)> {
    for (index, target) in targets.iter().enumerate().skip(start) {
        let result = match target {
            Target::Relay(address) => dial_address(address, port),
            Target::Direct => dial_direct(host, port),
        };
        match result {
            Ok(stream) => return Some((stream, index)),
            Err(error) => {
                let label = target.label();
                debug(&format!("{label} failed: {error}"));
                health.failed(&label);
            }
        }
    }
    None
}

/// Opens a candidate, retrying the whole set for [`CONNECT_GRACE`].
fn open_retry(
    targets: &[Target],
    host: &str,
    port: u16,
    health: &Health,
) -> Option<(TcpStream, usize)> {
    let started = std::time::Instant::now();
    loop {
        if let Some(found) = open(targets, 0, host, port, health) {
            return Some(found);
        }
        if started.elapsed() >= CONNECT_GRACE {
            return None;
        }
        debug("no relay reachable yet; waiting for the uplink");
        thread::sleep(CONNECT_PAUSE);
    }
}

fn dial_address(address: &str, port: u16) -> std::io::Result<TcpStream> {
    let socket = if let Ok(parsed) = address.parse::<IpAddr>() {
        SocketAddr::new(parsed, port)
    } else {
        format!("{address}:{port}")
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| Error::other("relay address did not resolve"))?
    };
    TcpStream::connect_timeout(&socket, Duration::from_secs(DIAL))
}

fn dial_direct(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let mut last = Error::other("no addresses");
    for socket in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&socket, Duration::from_secs(DIAL)) {
            Ok(stream) => return Ok(stream),
            Err(failure) => last = failure,
        }
    }
    Err(last)
}

/// Copies both directions until either side closes.
fn pump(mut client: TcpStream, mut upstream: TcpStream) -> std::io::Result<()> {
    let mut client_to_upstream = client.try_clone()?;
    let mut upstream_to_relay = upstream.try_clone()?;
    let forward = thread::spawn(move || {
        let result = std::io::copy(&mut client_to_upstream, &mut upstream_to_relay);
        debug(&format!("client->upstream finished: {result:?}"));
        let _ = upstream_to_relay.shutdown(Shutdown::Both);
    });
    let backward = std::io::copy(&mut upstream, &mut client);
    debug(&format!("upstream->client finished: {backward:?}"));
    let _ = client.shutdown(Shutdown::Both);
    let _ = forward.join();
    Ok(())
}

fn find_headers_end(buffer: &[u8]) -> Option<usize> {
    buffer
        .windows(4)
        .position(|window| {
            window[0] == b'\r' && window[1] == b'\n' && window[2] == b'\r' && window[3] == b'\n'
        })
        .map(|index| index + 4)
}

fn split_host_port(target: &str) -> Option<(String, u16)> {
    let (host, port) = target.rsplit_once(':')?;
    let host = host.trim_matches(|character| character == '[' || character == ']');
    let port = port.parse::<u16>().ok()?;
    Some((host.to_ascii_lowercase(), port))
}

#[cfg(test)]
mod tests;
