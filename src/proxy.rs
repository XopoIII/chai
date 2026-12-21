//! Loopback HTTP CONNECT proxy with per-host relay selection.
//!
//! TLS is never terminated here: the client performs its own handshake with
//! the real hostname, and this proxy only chooses which TCP address to open.
//! Certificates are therefore not replaced, and the relay sees ciphertext.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::Duration;

use crate::tunnel;

/// Ceiling on tunnels alive at once.
///
/// One thread per connection is the whole design, so the ceiling is what keeps
/// a reconnect storm from exhausting the process. A refused connection is
/// cheaper for the client than a daemon that cannot spawn another thread.
const MAX_CONNECTIONS: usize = 256;

/// Mapping from lower-case host name to ordered relay addresses.
pub(crate) type Pins = BTreeMap<String, Vec<String>>;

/// Failure counters for relay addresses, shared by every connection.
///
/// A relay that accepts TCP and then never answers is invisible to a socket
/// check. The proxy records what real connections saw, so the next connection
/// tries the relay that failed least, and the service learns when the routing
/// table is worth rebuilding instead of waiting for the periodic check.
#[derive(Debug, Default)]
pub(crate) struct Health {
    epoch: AtomicU64,
    scores: Mutex<BTreeMap<String, u32>>,
}

impl Health {
    /// Number of failures recorded so far.
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Relaxed)
    }

    /// Orders `addresses` so the relays that failed go last.
    pub(crate) fn order(&self, mut addresses: Vec<String>) -> Vec<String> {
        if let Ok(scores) = self.scores.lock() {
            addresses.sort_by_key(|address| scores.get(address).copied().unwrap_or(0));
        }
        addresses
    }

    /// Shared part of a slow or failed attempt: sink the address behind healthy ones.
    fn penalize(&self, address: &str) {
        if let Ok(mut scores) = self.scores.lock() {
            let score = scores.entry(address.to_owned()).or_insert(0);
            *score = score.saturating_add(1);
        }
    }

    /// Records a failed attempt.
    pub(crate) fn failed(&self, address: &str) {
        self.penalize(address);
        self.epoch.fetch_add(1, Ordering::Relaxed);
    }

    /// Records a candidate that stayed slow past the race delay.
    ///
    /// This sinks it behind faster candidates without rotating the egress.
    pub(crate) fn slow(&self, address: &str) {
        self.penalize(address);
    }

    /// Clears the score once an address answers.
    pub(crate) fn recovered(&self, address: &str) {
        if let Ok(mut scores) = self.scores.lock() {
            scores.remove(address);
        }
    }
}

/// A running proxy instance.
#[derive(Debug)]
pub(crate) struct Proxy {
    pub(crate) port: u16,
    pub(crate) connections: Arc<AtomicU64>,
    running: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    routes: Arc<RwLock<Pins>>,
    /// Hosts the routing plan verified, kept apart from the API pins so a
    /// periodic pin refresh never drops a browser surface.
    plan_routes: Arc<RwLock<Pins>>,
    health: Arc<Health>,
    /// Refuse a host without a relay instead of dialling it directly.
    fail_closed: Arc<AtomicBool>,
}

impl Proxy {
    /// Binds a free loopback port and starts accepting connections.
    pub(crate) fn start(pins: Pins) -> std::io::Result<Self> {
        Self::start_on(0, pins, None)
    }

    /// Binds the proxy port and starts accepting connections.
    ///
    /// On Windows the proxy also listens on all interfaces so WSL2 can reach
    /// it through the host address; `allowed_peer` rejects anything that is
    /// not loopback or on the WSL private range, and `token` is demanded from
    /// every peer that is not loopback.
    pub(crate) fn start_on(port: u16, pins: Pins, token: Option<String>) -> std::io::Result<Self> {
        Self::start_on_with_events(port, pins, token, None)
    }

    /// Starts the proxy and attaches the service event log.
    pub(crate) fn start_on_with_events(
        port: u16,
        pins: Pins,
        token: Option<String>,
        events: Option<Arc<crate::events::Events>>,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind((bind_address(), port))?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;

        let running = Arc::new(AtomicBool::new(true));
        let alive = Arc::new(AtomicBool::new(true));
        let connections = Arc::new(AtomicU64::new(0));
        let routes = Arc::new(RwLock::new(pins));
        let plan_routes: Arc<RwLock<Pins>> = Arc::new(RwLock::new(Pins::new()));
        let health = Arc::new(Health::default());
        let fail_closed = Arc::new(AtomicBool::new(false));

        let stop = Arc::clone(&running);
        let shared = Shared {
            routes: Arc::clone(&routes),
            plan_routes: Arc::clone(&plan_routes),
            accepted: Arc::clone(&connections),
            health: Arc::clone(&health),
            fail_closed: Arc::clone(&fail_closed),
            token: Arc::new(token),
            active: Arc::new(AtomicUsize::new(0)),
            events,
        };
        let living = Arc::clone(&alive);
        thread::spawn(move || {
            serve(listener, stop, shared);
            living.store(false, Ordering::Relaxed);
        });

        Ok(Proxy {
            port,
            connections,
            running,
            alive,
            routes,
            plan_routes,
            health,
            fail_closed,
        })
    }

    /// Enables the fail-closed switch for deliberately blocked hosts (empty
    /// pin lists): they get a 502 instead of a direct connection. Hosts outside
    /// chai stay direct through the proxy as before.
    pub(crate) fn set_fail_closed(&self, enabled: bool) {
        self.fail_closed.store(enabled, Ordering::Relaxed);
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

    /// Replaces the browser hosts the routing plan verified.
    ///
    /// These are kept apart from the API pins: the service refreshes the API
    /// table on its own schedule, and a browser surface that works through a
    /// relay must not disappear because of it.
    pub(crate) fn set_plan_pins(&self, pins: Pins) {
        if let Ok(mut table) = self.plan_routes.write() {
            *table = pins;
        }
    }

    /// Number of relay failures seen by real connections.
    pub(crate) fn failures(&self) -> u64 {
        self.health.epoch()
    }

    /// Records a failure, for tests that do not open a tunnel.
    #[cfg(test)]
    pub(crate) fn record_failure(&self, address: &str) {
        self.health.failed(address);
    }

    /// The proxy URL, ready for `HTTPS_PROXY`.
    pub(crate) fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The first address of every pinned host, in the order the proxy tries it.
    ///
    /// Used by the live check: when the API rejects the region, the address
    /// that actually carried the request is the first one in its list.
    pub(crate) fn primary(&self) -> Vec<String> {
        let Ok(routes) = self.routes.read() else {
            return Vec::new();
        };
        let mut seen = std::collections::BTreeSet::new();
        let mut primary = Vec::new();
        for address in routes.values().filter_map(|list| list.first()) {
            if seen.insert(address.clone()) {
                primary.push(address.clone());
            }
        }
        primary
    }

    /// The first address pinned for `host`, the address that carries requests.
    pub(crate) fn primary_for(&self, host: &str) -> Option<String> {
        let routes = self.routes.read().ok()?;
        routes.get(host).and_then(|list| list.first()).cloned()
    }

    /// Every relay address currently pinned for any host, sorted and unique.
    pub(crate) fn addresses(&self) -> Vec<String> {
        let mut all = std::collections::BTreeSet::new();
        if let Ok(routes) = self.routes.read() {
            for address in routes.values().flatten() {
                all.insert(address.clone());
            }
        }
        if let Ok(plan) = self.plan_routes.read() {
            for address in plan.values().flatten() {
                all.insert(address.clone());
            }
        }
        all.into_iter().collect()
    }

    /// Asks the accept loop to stop.
    pub(crate) fn stop(&self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

/// Everything the accept loop hands to one connection.
struct Shared {
    routes: Arc<RwLock<Pins>>,
    plan_routes: Arc<RwLock<Pins>>,
    accepted: Arc<AtomicU64>,
    health: Arc<Health>,
    fail_closed: Arc<AtomicBool>,
    token: Arc<Option<String>>,
    active: Arc<AtomicUsize>,
    events: Option<Arc<crate::events::Events>>,
}

fn serve(listener: TcpListener, stop: Arc<AtomicBool>, shared: Shared) {
    let mut failures = 0;
    while stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, peer)) => {
                failures = 0;
                if !allowed_peer(peer.ip()) {
                    continue;
                }
                // A peer that arrived over an interface must prove it belongs
                // here. With no token configured the only safe answer is no:
                // an open CONNECT relay is worse than a WSL distribution that
                // needs `chai install` again.
                if !peer.ip().is_loopback() && shared.token.is_none() {
                    debug("refused an interface connection: no proxy token is configured");
                    refuse(stream);
                    continue;
                }
                if shared.active.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                    debug("connection refused: every tunnel slot is busy");
                    reject(stream);
                    continue;
                }
                // On macOS an accepted socket inherits non-blocking mode from the
                // listener; a blocking socket is needed for symmetric copying.
                let _ = stream.set_nonblocking(false);
                spawn_connection(stream, peer.ip(), &shared);
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            // A signal can interrupt accept; never give up the listening socket
            // for a transient error.
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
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

/// Answers a connection from outside with the authentication challenge.
fn refuse(mut stream: TcpStream) {
    use std::io::Write as _;
    let _ = stream.write_all(
        b"HTTP/1.1 407 Proxy Authentication Required\r\n\
          Proxy-Authenticate: Basic realm=\"chai\"\r\nContent-Length: 0\r\n\
          Connection: close\r\n\r\n",
    );
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

/// Answers a connection that arrived when every slot was busy.
fn reject(mut stream: TcpStream) {
    use std::io::Write as _;
    let body = "chai: too many tunnels; retry in a moment\n";
    let head = format!(
        "HTTP/1.1 503 Service Unavailable\r\nRetry-After: 1\r\nContent-Type: text/plain\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

fn spawn_connection(stream: TcpStream, peer: IpAddr, shared: &Shared) {
    // Loopback is the same user on the same machine, so the token is only
    // demanded of a peer that reached the port over an interface: the WSL
    // subnet on Windows, which is also a common LAN range.
    let required = if peer.is_loopback() {
        None
    } else {
        shared.token.as_ref().clone()
    };
    let routes = Arc::clone(&shared.routes);
    let plan_routes = Arc::clone(&shared.plan_routes);
    let accepted = Arc::clone(&shared.accepted);
    let health = Arc::clone(&shared.health);
    let active = Arc::clone(&shared.active);
    let events = shared.events.clone();
    let fail_closed = shared.fail_closed.load(Ordering::Relaxed);
    active.fetch_add(1, Ordering::Relaxed);
    let spawned = thread::Builder::new()
        .name("chai-tunnel".to_owned())
        .spawn(move || {
            accepted.fetch_add(1, Ordering::Relaxed);
            let snapshot = snapshot(&routes, &plan_routes);
            let _ = tunnel::handle(
                stream,
                &snapshot,
                &health,
                required.as_deref(),
                fail_closed,
                events.as_deref(),
            );
            active.fetch_sub(1, Ordering::Relaxed);
        });
    if spawned.is_err() {
        debug("could not start a tunnel thread; the connection was dropped");
        shared.active.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The routes one connection sees: API pins first, verified browser hosts on top.
fn snapshot(routes: &Arc<RwLock<Pins>>, plan_routes: &Arc<RwLock<Pins>>) -> Pins {
    let mut merged = routes
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Ok(planned) = plan_routes.read() {
        for (host, addresses) in planned.iter() {
            merged.insert(host.clone(), addresses.clone());
        }
    }
    merged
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

fn debug_enabled() -> bool {
    std::env::var("CHAI_DEBUG").is_ok_and(|value| value == "1")
}

/// Prints a connection trace when `CHAI_DEBUG=1` is set.
pub(crate) fn debug(message: &str) {
    if debug_enabled() {
        eprintln!("[chai-proxy] {message}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn plan_pins_do_not_wipe_the_api_table() {
        let proxy = Proxy::start(Pins::new()).unwrap();
        let mut api = Pins::new();
        api.insert("api.example".to_owned(), vec!["1.1.1.1".to_owned()]);
        proxy.set_pins(api);
        let mut planned = Pins::new();
        planned.insert("gemini.google.com".to_owned(), vec!["2.2.2.2".to_owned()]);
        proxy.set_plan_pins(planned);
        let merged = snapshot(&proxy.routes, &proxy.plan_routes);
        assert_eq!(merged.get("api.example").map(Vec::len), Some(1));
        assert_eq!(merged.get("gemini.google.com").map(Vec::len), Some(1));
        // The periodic API refresh must keep the browser host.
        let mut api = Pins::new();
        api.insert("api.example".to_owned(), vec!["3.3.3.3".to_owned()]);
        proxy.set_pins(api);
        let merged = snapshot(&proxy.routes, &proxy.plan_routes);
        assert_eq!(
            merged.get("gemini.google.com"),
            Some(&vec!["2.2.2.2".to_owned()])
        );
        proxy.stop();
    }

    #[test]
    fn failed_relays_sink_and_recover() {
        let health = Health::default();
        let addresses = vec!["1.1.1.1".to_owned(), "2.2.2.2".to_owned()];
        assert_eq!(health.order(addresses.clone()), addresses);
        health.failed("1.1.1.1");
        assert_eq!(
            health.order(addresses.clone()),
            vec!["2.2.2.2".to_owned(), "1.1.1.1".to_owned()]
        );
        assert_eq!(health.epoch(), 1);
        health.recovered("1.1.1.1");
        assert_eq!(health.order(addresses), vec!["1.1.1.1", "2.2.2.2"]);
    }

    #[test]
    fn a_slow_candidate_sinks_without_counting_as_a_failure() {
        let health = Health::default();
        let addresses = vec!["1.1.1.1".to_owned(), "2.2.2.2".to_owned()];
        health.slow("1.1.1.1");
        assert_eq!(health.order(addresses.clone())[0], "2.2.2.2");
        assert_eq!(health.epoch(), 0);
        health.failed("1.1.1.1");
        assert_eq!(health.epoch(), 1);
        health.recovered("1.1.1.1");
        assert_eq!(health.order(addresses), vec!["1.1.1.1", "2.2.2.2"]);
    }
}
