//! Loopback HTTP CONNECT proxy with per-host relay selection.
//!
//! TLS is never terminated here: the client performs its own handshake with
//! the real hostname, and this proxy only chooses which TCP address to open.
//! Certificates are therefore not replaced, and the relay sees ciphertext.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::Duration;

use crate::tunnel;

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

    /// Records a failed attempt.
    pub(crate) fn failed(&self, address: &str) {
        if let Ok(mut scores) = self.scores.lock() {
            let score = scores.entry(address.to_owned()).or_insert(0);
            *score = score.saturating_add(1);
        }
        self.epoch.fetch_add(1, Ordering::Relaxed);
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
        let plan_routes: Arc<RwLock<Pins>> = Arc::new(RwLock::new(Pins::new()));
        let health = Arc::new(Health::default());

        let stop = Arc::clone(&running);
        let accepted = Arc::clone(&connections);
        let shared = Arc::clone(&routes);
        let planned = Arc::clone(&plan_routes);
        let living = Arc::clone(&alive);
        let seen = Arc::clone(&health);
        thread::spawn(move || {
            serve(listener, stop, accepted, shared, planned, seen);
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
    plan_routes: Arc<RwLock<Pins>>,
    health: Arc<Health>,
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
                spawn_connection(stream, &routes, &plan_routes, &accepted, &health);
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

fn spawn_connection(
    stream: TcpStream,
    routes: &Arc<RwLock<Pins>>,
    plan_routes: &Arc<RwLock<Pins>>,
    accepted: &Arc<AtomicU64>,
    health: &Arc<Health>,
) {
    let routes = Arc::clone(routes);
    let plan_routes = Arc::clone(plan_routes);
    let accepted = Arc::clone(accepted);
    let health = Arc::clone(health);
    thread::spawn(move || {
        accepted.fetch_add(1, Ordering::Relaxed);
        let snapshot = snapshot(&routes, &plan_routes);
        let _ = tunnel::handle(stream, &snapshot, &health);
    });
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
    std::env::var("CHIPAI_DEBUG").is_ok_and(|value| value == "1")
}

/// Prints a connection trace when `CHIPAI_DEBUG=1` is set.
pub(crate) fn debug(message: &str) {
    if debug_enabled() {
        eprintln!("[chipai-proxy] {message}");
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
}
