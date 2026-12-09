//! Loopback HTTP CONNECT proxy with per-host relay selection.
//!
//! TLS is never terminated here: the client performs its own handshake with
//! the real hostname, and this proxy only chooses which TCP address to open.
//! Certificates are therefore not replaced, and the relay sees ciphertext.

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

/// Mapping from lower-case host name to ordered relay addresses.
pub(crate) type Pins = BTreeMap<String, Vec<String>>;

/// A running proxy instance.
#[derive(Debug)]
pub(crate) struct Proxy {
    pub(crate) port: u16,
    pub(crate) connections: Arc<AtomicU64>,
    running: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    routes: Arc<RwLock<Pins>>,
}

impl Proxy {
    /// Binds a free loopback port and starts accepting connections.
    pub(crate) fn start(pins: Pins) -> std::io::Result<Self> {
        Self::start_on(0, pins)
    }

    /// Binds the proxy port and starts accepting connections.
    ///
    /// On Windows the proxy also listens on all interfaces so WSL2 can reach
    /// it through the host address; `allowed_peer` rejects anything that is
    /// not loopback or on the WSL private range.
    pub(crate) fn start_on(port: u16, pins: Pins) -> std::io::Result<Self> {
        let listener = TcpListener::bind((bind_address(), port))?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;

        let running = Arc::new(AtomicBool::new(true));
        let alive = Arc::new(AtomicBool::new(true));
        let connections = Arc::new(AtomicU64::new(0));
        let routes = Arc::new(RwLock::new(pins));

        let stop = Arc::clone(&running);
        let accepted = Arc::clone(&connections);
        let shared = Arc::clone(&routes);
        let living = Arc::clone(&alive);
        thread::spawn(move || {
            serve(listener, stop, accepted, shared);
            living.store(false, Ordering::Relaxed);
        });

        Ok(Proxy {
            port,
            connections,
            running,
            alive,
            routes,
        })
    }

    /// Returns false when the accept loop stopped unexpectedly.
    pub(crate) fn alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    /// Replaces the routing table without dropping the listening socket.
    pub(crate) fn set_pins(&self, pins: Pins) {
        if let Ok(mut table) = self.routes.write() {
            *table = pins;
        }
    }

    /// The proxy URL, ready for `HTTPS_PROXY`.
    pub(crate) fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Asks the accept loop to stop.
    pub(crate) fn stop(&self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

fn serve(
    listener: TcpListener,
    stop: Arc<AtomicBool>,
    accepted: Arc<AtomicU64>,
    routes: Arc<RwLock<Pins>>,
) {
    let mut failures = 0;
    while stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, peer)) => {
                failures = 0;
                if !allowed_peer(peer.ip()) {
                    continue;
                }
                // On macOS an accepted socket inherits non-blocking mode from the
                // listener; a blocking socket is needed for symmetric copying.
                let _ = stream.set_nonblocking(false);
                spawn_connection(stream, &routes, &accepted);
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            // A signal can interrupt accept; never give up the listening socket
            // for a transient error.
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => {
                debug(&format!("accept failed: {error}"));
                failures += 1;
                if failures > 20 {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn spawn_connection(stream: TcpStream, routes: &Arc<RwLock<Pins>>, accepted: &Arc<AtomicU64>) {
    let routes = Arc::clone(routes);
    let accepted = Arc::clone(accepted);
    thread::spawn(move || {
        accepted.fetch_add(1, Ordering::Relaxed);
        let snapshot = routes
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let _ = handle(stream, &snapshot);
    });
}

fn bind_address() -> IpAddr {
    #[cfg(windows)]
    {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    }
    #[cfg(not(windows))]
    {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    }
}

/// Windows only: loopback plus the private range WSL2 uses.
fn allowed_peer(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            if v4.is_loopback() {
                return true;
            }
            cfg!(windows) && v4.octets()[0] == 172 && (16..=31).contains(&v4.octets()[1])
        }
        IpAddr::V6(v6) => v6.is_loopback(),
    }
}

fn error(message: &str) -> Error {
    Error::other(message)
}

fn debug_enabled() -> bool {
    std::env::var("CHAI_DEBUG").is_ok_and(|value| value == "1")
}

fn debug(message: &str) {
    if debug_enabled() {
        eprintln!("[chai-proxy] {message}");
    }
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

fn dial_address(address: &str, port: u16) -> std::io::Result<TcpStream> {
    let socket = if let Ok(parsed) = address.parse::<IpAddr>() {
        SocketAddr::new(parsed, port)
    } else {
        format!("{address}:{port}")
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| error("relay address did not resolve"))?
    };
    TcpStream::connect_timeout(&socket, Duration::from_secs(10))
}

fn dial_direct(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let mut last = error("no addresses");
    for socket in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&socket, Duration::from_secs(10)) {
            Ok(stream) => return Ok(stream),
            Err(failure) => last = failure,
        }
    }
    Err(last)
}

fn connect_upstream(host: &str, port: u16, routes: &Pins) -> std::io::Result<TcpStream> {
    let relays = routes.get(host).cloned().unwrap_or_default();
    debug(&format!(
        "CONNECT {host}:{port} -> {}",
        if relays.is_empty() {
            "direct".to_owned()
        } else {
            relays.join(",")
        }
    ));
    if relays.is_empty() {
        return dial_direct(host, port);
    }
    let mut last = error("no healthy relay");
    for relay in &relays {
        match dial_address(relay, port) {
            Ok(stream) => return Ok(stream),
            Err(failure) => {
                debug(&format!("relay {relay} failed: {failure}"));
                last = failure;
            }
        }
    }
    Err(last)
}

fn handle(mut client: TcpStream, routes: &Pins) -> std::io::Result<()> {
    client.set_read_timeout(Some(Duration::from_secs(20)))?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        let read = client.read(&mut chunk)?;
        if read == 0 {
            return Ok(());
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(position) = find_headers_end(&buffer) {
            break position;
        }
        if buffer.len() > 32_768 {
            return Ok(());
        }
    };

    let head = String::from_utf8_lossy(&buffer[..end]).to_string();
    let leftover = buffer[end..].to_vec();
    let first = head.lines().next().unwrap_or("");
    let mut request = first.split_whitespace();
    let method = request.next().unwrap_or("");
    let target = request.next().unwrap_or("");

    if !method.eq_ignore_ascii_case("CONNECT") {
        let _ = client.write_all(b"HTTP/1.1 405 Method Not Allowed\r\n\r\n");
        return Ok(());
    }
    let Some((host, port)) = split_host_port(target) else {
        let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        return Ok(());
    };

    let Ok(upstream) = connect_upstream(&host, port, routes) else {
        let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n");
        return Ok(());
    };
    let mut upstream = upstream;
    let _ = upstream.set_nonblocking(false);

    client.set_read_timeout(None)?;
    client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")?;
    if !leftover.is_empty() {
        upstream.write_all(&leftover)?;
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_header_boundary() {
        let raw = b"CONNECT x:443 HTTP/1.1\r\nHost: x\r\n\r\nrest";
        let end = find_headers_end(raw).unwrap();
        assert_eq!(&raw[end..], b"rest");
        assert_eq!(&raw[..end - 4], b"CONNECT x:443 HTTP/1.1\r\nHost: x");
    }

    #[test]
    fn parses_host_and_port() {
        assert_eq!(
            split_host_port("example.com:443"),
            Some(("example.com".to_owned(), 443))
        );
        assert_eq!(
            split_host_port("[::1]:8443"),
            Some(("::1".to_owned(), 8443))
        );
        assert_eq!(split_host_port("nope"), None);
    }

    #[test]
    fn binds_a_loopback_port() {
        let proxy = Proxy::start(Pins::new()).unwrap();
        assert!(proxy.url().starts_with("http://127.0.0.1:"));
        assert!(proxy.port > 0);
        proxy.stop();
    }

    #[test]
    fn routes_can_be_replaced_while_running() {
        let proxy = Proxy::start(Pins::new()).unwrap();
        let mut pins = Pins::new();
        pins.insert("example.com".to_owned(), vec!["127.0.0.1".to_owned()]);
        proxy.set_pins(pins);
        let table = proxy.routes.read().unwrap();
        assert_eq!(table.get("example.com").map(Vec::len), Some(1));
        drop(table);
        proxy.stop();
    }
}
