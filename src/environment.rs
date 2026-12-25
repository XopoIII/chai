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
    if let Some(check) = config_perms_check() {
        checks.push(check);
    }
    if let Some(check) = foreign_proxy_check(config) {
        checks.push(check);
    }
    if let Some(check) = crate::foreign::hosts_encoding_check() {
        checks.push(check);
    }
    if let Some(check) = foreign_resolver_check() {
        checks.push(check);
    }
    if let Some(check) = crate::foreign::gpo_nrpt_check() {
        checks.push(check);
    }
    if let Some(check) = registry_proxy_check(config) {
        checks.push(check);
    }
    if let Some(check) = crate::system_proxy::check() {
        checks.push(check);
    }
    checks.extend(tun_checks());
    checks.extend(resolver_checks());
    checks
}

/// Reports an active TUN/VPN default route as a hint, not a failure.
///
/// A full tunnel is a supported setup: the relay is simply reached through it.
/// Naming the adapter makes a later 502 or refused relay easier to place.
fn tun_checks() -> Vec<Check> {
    if let Some(label) = crate::tun::describe() {
        return vec![Check {
            name: "tun".to_owned(),
            ok: true,
            detail: format!(
                "default route via {label}; relay traffic crosses the tunnel - \
                 if exits are refused, keep chai's relay outside it"
            ),
        }];
    }
    let Some(label) = crate::tun::split_route() else {
        return Vec::new();
    };
    vec![Check {
        name: "tun".to_owned(),
        ok: true,
        detail: format!(
            "split route via {label}; relay traffic can still cross the tunnel - \
             if exits are refused, keep chai's relay outside it or set tun_bypass = yes"
        ),
    }]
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

/// The public name used to ask a resolver what it answers.
const PROBE_NAME: &str = "gemini.google.com";

/// True when a public name was answered with an address that cannot be real.
///
/// Two different things produce this: a stub resolver that poisons blocked
/// names (Iran's filters answer `10.10.34.x`) and a sinkhole that answers
/// `0.0.0.0`. Both look like a working DNS answer, and both make every probe
/// fail at the next step with an error that names nothing.
pub(crate) fn is_substituted(address: Ipv4Addr) -> bool {
    address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_multicast()
        || address.is_unspecified()
        || address.is_broadcast()
        || is_shared(address)
}

/// 100.64.0.0/10, which carrier-grade NAT and some tunnel clients hand out.
fn is_shared(address: Ipv4Addr) -> bool {
    (u32::from(address) & 0xffc0_0000) == 0x6440_0000
}

/// Rows about what the resolver answers for a public name.
///
/// Both findings name the same class of problem at different layers: a fake-IP
/// tunnel answers from a range it owns, and a filtering resolver answers with a
/// private address. Either way the address is not the real one.
fn resolver_checks() -> Vec<Check> {
    let Some(server) = crate::planner::upstream_resolver() else {
        return Vec::new();
    };
    let Some(answers) = crate::dns::resolve_via(server, PROBE_NAME) else {
        return Vec::new();
    };
    if answers.is_empty() {
        return Vec::new();
    }
    if let Some(fake) = answers.iter().copied().find(|address| is_fake_ip(*address)) {
        return vec![Check {
            name: "fake-ip tun".to_owned(),
            ok: false,
            detail: format!(
                "the resolver answered {fake} for a public name: a TUN client (Clash, mihomo, \
                 sing-box) owns DNS; exclude 198.18.0.0/15 from its fake-ip pool or pause it"
            ),
        }];
    }
    let Some(substituted) = answers
        .iter()
        .copied()
        .find(|address| is_substituted(*address))
    else {
        return Vec::new();
    };
    vec![Check {
        name: "dns substituted".to_owned(),
        ok: false,
        detail: format!(
            "the resolver answered {substituted} for {PROBE_NAME}: another resolver or a DNS \
             filter is substituting the answer, so every relay probe reaches a dead address"
        ),
    }]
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

/// True when other local users can read the configuration.
pub(crate) fn config_permissions_open() -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(crate::config::config_path())
            .is_ok_and(|meta| meta.permissions().mode() & 0o077 != 0)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Warns when the configuration is readable by another local user.
fn config_perms_check() -> Option<Check> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if !config_permissions_open() {
            return None;
        }
        let path = crate::config::config_path();
        let mode = std::fs::metadata(&path).ok()?.permissions().mode() & 0o777;
        Some(Check {
            name: "config perms".to_owned(),
            ok: false,
            detail: format!(
                "{} is {mode:04o}; the relay list and the WSL token are readable by \
                 other users",
                path.display()
            ),
        })
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// Warns when another tool exports the language server proxy variable.
///
/// `AG_LS_PROXY` belongs to the Antigravity unlockers, not to chai. When it is
/// set to another port the app talks past chai, and every row about the relay
/// is describing a path the client does not use.
fn foreign_proxy_check(config: &Config) -> Option<Check> {
    let value = std::env::var("AG_LS_PROXY").ok()?;
    let value = value.trim();
    if value.is_empty() || value.contains(&format!("127.0.0.1:{}", config.proxy_port)) {
        return None;
    }
    Some(Check {
        name: "other proxy".to_owned(),
        ok: false,
        detail: format!(
            "AG_LS_PROXY is {value}; another tool drives the Antigravity language server, \
             so chai's proxy is not in that path"
        ),
    })
}

/// One proxy variable stored in the persistent Windows environment.
#[cfg(windows)]
#[derive(Debug, Clone)]
struct RegistryProxy {
    scope: &'static str,
    name: String,
    value: String,
}

#[cfg(windows)]
const REGISTRY_PROXY_SCOPES: [(&str, &str); 2] = [
    (r"HKCU\Environment", "HKCU:\\Environment"),
    (
        r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        "HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment",
    ),
];

/// Reads proxy variables from the persistent Windows environment.
///
/// GUI applications such as Antigravity inherit these values at launch, not
/// the variables of the terminal that started `chai doctor`.
#[cfg(windows)]
fn registry_proxies() -> Vec<RegistryProxy> {
    let names = ["AG_LS_PROXY", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"];
    let mut found = Vec::new();
    for (scope, _) in REGISTRY_PROXY_SCOPES {
        let Ok(output) = crate::provider::system_command("reg")
            .args(["query", scope])
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            let mut fields = line.split_whitespace();
            let Some(name) = fields.next() else {
                continue;
            };
            let Some(kind) = fields.next() else {
                continue;
            };
            if !kind.starts_with("REG_") {
                continue;
            }
            let upper = name.to_ascii_uppercase();
            if !names.contains(&upper.as_str()) {
                continue;
            }
            if let Some((_, rest)) = line.trim_start().split_once(kind) {
                let value = rest.trim().to_owned();
                if !value.is_empty() {
                    found.push(RegistryProxy {
                        scope,
                        name: upper,
                        value,
                    });
                }
            }
        }
    }
    found
}

/// True when a proxy URL points at loopback and nothing accepts connections.
#[cfg(windows)]
fn is_dead_loopback_proxy(value: &str) -> Option<u16> {
    let lower = value.to_ascii_lowercase();
    let after_scheme = lower
        .split_once("://")
        .map_or(lower.as_str(), |(_, rest)| rest);
    let authority = after_scheme
        .split(['/', '@'])
        .next_back()
        .unwrap_or(after_scheme);
    let (host, port) = authority.rsplit_once(':')?;
    if host != "127.0.0.1" && host != "localhost" {
        return None;
    }
    let port: u16 = port.parse().ok()?;
    let socket = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let dead = std::net::TcpStream::connect_timeout(&socket, std::time::Duration::from_millis(300))
        .is_err();
    dead.then_some(port)
}

#[cfg(windows)]
fn stale_registry_proxies(config: &Config) -> Vec<RegistryProxy> {
    registry_proxies()
        .into_iter()
        .filter(|proxy| {
            if proxy.name == "AG_LS_PROXY" {
                return !proxy
                    .value
                    .contains(&format!("127.0.0.1:{}", config.proxy_port));
            }
            is_dead_loopback_proxy(&proxy.value).is_some()
        })
        .collect()
}

#[cfg(windows)]
fn registry_proxy_check(config: &Config) -> Option<Check> {
    let stale = stale_registry_proxies(config);
    if stale.is_empty() {
        return None;
    }
    let names: Vec<String> = stale
        .iter()
        .map(|proxy| format!("{}={}", proxy.name, proxy.value))
        .collect();
    Some(Check {
        name: "registry proxy".to_owned(),
        ok: false,
        detail: format!(
            "persistent environment sets {}; `chai doctor --fix` removes the stale value",
            names.join(", ")
        ),
    })
}

#[cfg(not(windows))]
fn registry_proxy_check(_config: &Config) -> Option<Check> {
    None
}

/// Removes stale persistent proxy variables on Windows.
#[cfg(windows)]
pub(crate) fn clean_registry_proxies(config: &Config) -> Result<usize, String> {
    use std::fmt::Write as _;
    let stale = stale_registry_proxies(config);
    if stale.is_empty() {
        return Ok(0);
    }
    let mut script = String::from("$ErrorActionPreference='SilentlyContinue'; ");
    for proxy in &stale {
        let (_, path) = REGISTRY_PROXY_SCOPES
            .iter()
            .find(|(scope, _)| *scope == proxy.scope)
            .copied()
            .unwrap_or(("", ""));
        if !path.is_empty() {
            let _ = write!(
                script,
                "Remove-ItemProperty -Path '{path}' -Name '{}'; ",
                proxy.name
            );
        }
    }
    crate::resolver::powershell(&script)?;
    Ok(stale.len())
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
    fn a_private_or_sinkhole_answer_is_a_substitution() {
        assert!(is_substituted(Ipv4Addr::new(10, 10, 34, 5)));
        assert!(is_substituted(Ipv4Addr::UNSPECIFIED));
        assert!(is_substituted(Ipv4Addr::LOCALHOST));
        assert!(is_substituted(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(!is_substituted(Ipv4Addr::new(45, 91, 138, 24)));
        assert!(!is_substituted(Ipv4Addr::new(153, 80, 200, 170)));
    }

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
