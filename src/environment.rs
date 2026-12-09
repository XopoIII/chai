//! Environment checks shared by `chai doctor` and `chai install`.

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
    checks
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
