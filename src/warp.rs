//! Optional WARP MASQUE transport through a local SOCKS5 listener.
//!
//! Chai does not bundle a MASQUE client. When the user runs one (for example
//! `usque socks5 -b 127.0.0.1:1080`) and sets `warp_proxy = 127.0.0.1:1080`,
//! relay TCP connections are opened through that loopback SOCKS5 proxy. Only
//! loopback listeners are accepted so a configuration typo cannot turn the
//! proxy into an open relay.

use std::net::{IpAddr, SocketAddr};
use std::sync::OnceLock;

static PROXY: OnceLock<Option<SocketAddr>> = OnceLock::new();

/// Parses a loopback `host:port` proxy address.
pub(crate) fn parse_proxy(value: &str) -> Option<SocketAddr> {
    let value = value
        .trim()
        .trim_start_matches("socks5://")
        .trim_end_matches('/');
    let (host, port) = value.rsplit_once(':')?;
    if host != "127.0.0.1" && host != "localhost" && host != "::1" && host != "[::1]" {
        return None;
    }
    let port: u16 = port.parse().ok()?;
    if port == 0 {
        return None;
    }
    let ip = if host.contains(':') {
        IpAddr::from([0, 0, 0, 0, 0, 0, 0, 1])
    } else {
        IpAddr::from([127, 0, 0, 1])
    };
    Some(SocketAddr::new(ip, port))
}

/// Installs the configured proxy for this process.
pub(crate) fn configure(value: Option<&str>) {
    let parsed = value.and_then(parse_proxy);
    let _ = PROXY.set(parsed);
}

/// The configured loopback SOCKS5 listener, when one is active.
pub(crate) fn proxy() -> Option<SocketAddr> {
    *PROXY.get().unwrap_or(&None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_socks5_listeners_are_accepted() {
        assert_eq!(
            parse_proxy("127.0.0.1:1080"),
            Some(SocketAddr::from(([127, 0, 0, 1], 1080)))
        );
        assert!(parse_proxy("socks5://localhost:1081").is_some());
        assert!(parse_proxy("10.0.0.1:1080").is_none());
        assert!(parse_proxy("127.0.0.1:0").is_none());
        assert!(parse_proxy("not-an-address").is_none());
    }
}
