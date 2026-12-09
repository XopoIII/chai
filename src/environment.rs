//! Environment checks shared by `chai doctor` and `chai install`.

use std::collections::BTreeSet;

use crate::checks::Check;
use crate::config::Config;

/// Checks that live outside the config: hosts pins, stale proxy, foreign rules.
pub(crate) fn checks(config: &Config) -> Vec<Check> {
    let mut checks = Vec::new();
    if let Some(check) = hosts_check(config) {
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

/// Flags names pinned in the hosts file: they bypass every resolver rule.
fn hosts_check(config: &Config) -> Option<Check> {
    let path = if cfg!(windows) {
        std::env::var_os("SystemRoot")
            .map_or_else(
                || std::path::PathBuf::from("C:\\Windows"),
                std::path::PathBuf::from,
            )
            .join("System32")
            .join("drivers")
            .join("etc")
            .join("hosts")
    } else {
        std::path::PathBuf::from("/etc/hosts")
    };
    let text = std::fs::read_to_string(&path).ok()?;
    let watched: BTreeSet<&str> = crate::web::GROUPS
        .iter()
        .flat_map(|group| group.domains.iter().copied())
        .chain(config.hosts.iter().map(String::as_str))
        .collect();
    let mut pinned = BTreeSet::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default();
        let mut fields = line.split_whitespace();
        if fields.next().is_none() {
            continue;
        }
        for name in fields {
            let name = name.to_ascii_lowercase();
            if watched.contains(name.as_str()) {
                pinned.insert(name);
            }
        }
    }
    if pinned.is_empty() {
        return None;
    }
    Some(Check {
        name: "hosts".to_owned(),
        ok: false,
        detail: format!(
            "{} chai domains are pinned in {}; remove those lines, they override the resolver",
            pinned.len(),
            path.display()
        ),
    })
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
    Some(Check {
        name: "resolver rules".to_owned(),
        ok: true,
        detail: format!(
            "{} rule(s) from other tools: {}",
            foreign.len(),
            foreign.join(", ")
        ),
    })
}

#[cfg(not(target_os = "macos"))]
fn foreign_resolver_check() -> Option<Check> {
    None
}
