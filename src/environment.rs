//! Environment checks shared by `chai doctor` and `chai install`.

use std::net::Ipv4Addr;

use crate::checks::Check;
use crate::config::Config;

/// Checks that live outside the config: hosts pins, stale proxy, foreign rules.
pub(crate) fn checks(config: &Config) -> Vec<Check> {
    let mut checks = Vec::new();
    if let Some(check) = crate::foreign::hosts_check(config) {
        checks.push(check);
    }
    if let Some(check) = crate::foreign::dns_check(config) {
        checks.push(check);
    }
    if let Some(check) = proxy_env_check() {
        checks.push(check);
    }
    if let Some(check) = foreign_resolver_check() {
        checks.push(check);
    }
    if let Some(check) = tun_check() {
        checks.push(check);
    }
    checks
}

/// True when an address belongs to a range a fake-IP tunnel hands out.
///
/// Clash, mihomo and sing-box answer every name with an address from one of two
/// pools and keep the real one on their side. The number is a valid answer, so
/// nothing downstream can tell it apart from a real address except by range.
pub(crate) fn is_fake_ip(address: Ipv4Addr) -> bool {
    let bits = u32::from(address);
    // 198.18.0.0/15 is the benchmarking range (RFC 2544).
    let benchmark = (bits & 0xfffe_0000) == 0xc612_0000;
    // 240.0.0.0/4 is reserved; the same clients use it as a second pool.
    let reserved = (bits >> 28) == 0xf;
    benchmark || reserved
}

/// Warns when a public name resolves into a fake-IP pool.
///
/// The check asks the resolver chai would forward to, so it sees what the rest
/// of the machine sees. A range answer means another tunnel owns DNS: every
/// relay probe will fail with a TLS error that names nothing useful.
fn tun_check() -> Option<Check> {
    let server = crate::planner::upstream_resolver()?;
    let answers = crate::dns::resolve_via(server, "gemini.google.com")?;
    let fake = answers
        .iter()
        .copied()
        .find(|address| is_fake_ip(*address))?;
    Some(Check {
        name: "fake-ip tun".to_owned(),
        ok: false,
        detail: format!(
            "the resolver answered {fake} for a public name: a TUN client (Clash, mihomo, \
             sing-box) owns DNS; exclude 198.18.0.0/15 from its fake-ip pool or pause it"
        ),
    })
}

/// The process holding a UDP port, when `lsof` can name it.
pub(crate) fn port_owner(port: u16) -> Option<String> {
    #[cfg(unix)]
    {
        use std::process::Command;
        let output = Command::new("lsof")
            .args(["-nP", &format!("-iUDP:{port}")])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let lines: Vec<&str> = text
            .lines()
            .skip(1)
            .filter(|line| !line.trim().is_empty())
            .take(3)
            .collect();
        if lines.is_empty() {
            return None;
        }
        Some(lines.join(" | "))
    }
    #[cfg(not(unix))]
    {
        let _ = port;
        None
    }
}

/// Warns when the shell exports a proxy that no longer accepts connections.
fn proxy_env_check() -> Option<Check> {
    let value = std::env::var("HTTPS_PROXY")
        .or_else(|_| std::env::var("https_proxy"))
        .ok()?;
    let address = value
        .rsplit("://")
        .next()
        .unwrap_or(&value)
        .trim_end_matches('/');
    let socket = address.parse().ok()?;
    let probe =
        std::net::TcpStream::connect_timeout(&socket, std::time::Duration::from_millis(300));
    let listening = probe.is_ok();
    Some(Check {
        name: "proxy env".to_owned(),
        ok: listening,
        detail: if listening {
            format!("{address} · listening")
        } else {
            format!(
                "{address} is exported but does not accept connections; start the service or remove it"
            )
        },
    })
}

/// Lists resolver files that belong to another tool.
#[cfg(target_os = "macos")]
fn foreign_resolver_check() -> Option<Check> {
    let entries = std::fs::read_dir("/etc/resolver").ok()?;
    let mut foreign = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let ours = std::fs::read_to_string(entry.path()).is_ok_and(|text| text.contains("# chai"));
        if !ours {
            foreign.push(name);
        }
    }
    if foreign.is_empty() {
        return None;
    }
    let head = foreign
        .iter()
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    let detail = if foreign.len() > 3 {
        format!(
            "{} rules from another tool: {head} and {} more",
            foreign.len(),
            foreign.len() - 3
        )
    } else {
        format!("{} rules from another tool: {head}", foreign.len())
    };
    Some(Check {
        name: "resolver rules".to_owned(),
        ok: true,
        detail,
    })
}

#[cfg(not(target_os = "macos"))]
fn foreign_resolver_check() -> Option<Check> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_benchmark_range_is_a_fake_ip() {
        assert!(is_fake_ip(Ipv4Addr::new(198, 18, 0, 1)));
        assert!(is_fake_ip(Ipv4Addr::new(198, 19, 255, 254)));
        assert!(!is_fake_ip(Ipv4Addr::new(198, 20, 0, 1)));
    }

    #[test]
    fn the_reserved_range_is_a_fake_ip_but_a_real_relay_is_not() {
        assert!(is_fake_ip(Ipv4Addr::new(240, 0, 0, 1)));
        assert!(!is_fake_ip(Ipv4Addr::new(45, 91, 138, 24)));
    }
}
