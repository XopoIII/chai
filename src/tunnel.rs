//! One CONNECT tunnel: relay choice, the TLS stall ladder and the byte pump.
//!
//! TLS is never parsed. The only thing the proxy assumes is that a client
//! speaks first: an HTTPS client sends its hello immediately, and a relay that
//! accepts TCP but never answers that hello would otherwise hold the request
//! until the client gives up. A complete hello is therefore replayed on the
//! next candidate when the first one stays silent, and a relay that talks back
//! is remembered as healthy.

use std::io::{Error, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::thread;
use std::time::Duration;

use crate::proxy::{Health, Pins, debug};

mod dial;
mod gateway;
mod race;

use race::{is_complete_tls, ladder, open_retry};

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

/// How long a candidate may lag before the next one is raced in parallel.
#[cfg(not(test))]
const RACE_DELAY: Duration = Duration::from_millis(600);
#[cfg(test)]
const RACE_DELAY: Duration = Duration::from_millis(50);

/// Spacing between backup candidates once the primary lagged past [`RACE_DELAY`].
#[cfg(not(test))]
const RACE_BACKUP_STAGGER: Duration = Duration::from_millis(15);
#[cfg(test)]
const RACE_BACKUP_STAGGER: Duration = Duration::from_millis(5);

/// Upper bound on backup candidates started while one primary is still racing.
const MAX_RACE_BACKUPS: usize = 4;

/// Pause between two attempts inside the grace window.
#[cfg(not(test))]
const CONNECT_PAUSE: Duration = Duration::from_millis(500);
#[cfg(test)]
const CONNECT_PAUSE: Duration = Duration::from_millis(20);

/// Upper bound on the CONNECT request line and headers.
const MAX_HEAD: usize = 32_768;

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
    fail_closed: bool,
    events: Option<&crate::events::Events>,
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
    crate::keepalive::tune_stream(&client);

    let targets = targets(&host, routes, health, fail_closed);
    let mut last_error = None;
    let Some((mut upstream, index)) = open_retry(&targets, &host, port, health, &mut last_error)
    else {
        let answer = gateway::timeout_body(&targets, &host, last_error.as_deref());
        if let Some(events) = events {
            events.gateway_502(
                &host,
                &gateway::event_reason(&targets, &host, last_error.as_deref()),
            );
        }
        let _ = client.write_all(answer.as_bytes());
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

/// Candidate addresses for one host, failed relays last.
///
/// A host absent from the table is outside chai: the loopback proxy keeps
/// passing it directly, which is how `chai exec`, WSL and other tools use the
/// proxy for names chai does not route. An empty list is a deliberate blocked
/// entry from fail-closed mode and gets no direct dial there.
fn targets(host: &str, routes: &Pins, health: &Health, fail_closed: bool) -> Vec<Target> {
    let Some(addresses) = routes.get(host).cloned() else {
        return vec![Target::Direct];
    };
    if addresses.is_empty() {
        return if fail_closed {
            Vec::new()
        } else {
            vec![Target::Direct]
        };
    }
    health
        .order(addresses)
        .into_iter()
        .map(Target::Relay)
        .collect()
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
