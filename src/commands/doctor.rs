//! `chai doctor`: read-only environment diagnostics.

use std::collections::BTreeSet;
use std::process::ExitCode;

use crate::checks::{self, Check};
use crate::config::Config;
use crate::journal;
use crate::provider;
use crate::ui::Style;
use crate::{egress, egress::RelayCheck};

/// Runs the diagnostics and never changes the system.
pub(crate) fn run(style: &Style, args: &crate::cli::Args) -> ExitCode {
    let config = Config::load();
    if !args.json {
        style.banner("environment check");
    }
    let mut checks = Vec::new();

    checks.push(match provider::detect_agy() {
        Ok(agy) => Check {
            name: "agy".to_owned(),
            ok: true,
            detail: format!(
                "v{} · {:.0} MB · {}",
                agy.version,
                agy.size as f64 / 1_000_000.0,
                agy.path.display()
            ),
        },
        Err(error) => Check {
            name: "agy".to_owned(),
            ok: false,
            detail: error,
        },
    });

    let has_curl = provider::has_cmd("curl");
    checks.push(Check {
        name: "curl".to_owned(),
        ok: has_curl,
        detail: if has_curl {
            "found".to_owned()
        } else {
            "missing; relay checks are unavailable".to_owned()
        },
    });

    checks.push(Check {
        name: "config".to_owned(),
        ok: true,
        detail: crate::config::config_path().display().to_string(),
    });

    checks.push(Check {
        name: "CLOUD_CODE_URL".to_owned(),
        ok: true,
        detail: std::env::var("CLOUD_CODE_URL").unwrap_or_else(|_| {
            config
                .cloud_code_url
                .clone()
                .unwrap_or_else(|| "unset".to_owned())
        }),
    });

    let host = config
        .hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".to_owned());

    if has_curl {
        checks.extend(relay_checks(&config, &host));
    }

    checks.push(Check {
        name: "service".to_owned(),
        ok: true,
        detail: match crate::service::status() {
            status if status.active => "running · starts at boot".to_owned(),
            status if status.installed => "installed but stopped".to_owned(),
            _ => "not installed; `chai install` makes it permanent".to_owned(),
        },
    });

    if let Some(check) = local_dns_check(&config) {
        checks.push(check);
    }

    checks.extend(environment_checks(&config));

    checks::render(style, args.json, &checks);
    let failed = checks.iter().any(|check| !check.ok);
    if !args.json && !failed {
        println!();
        style.hint("everything is ready: run `chai` with no arguments");
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// Checks that live outside the config: hosts pins, stale proxy, foreign rules.
fn environment_checks(config: &Config) -> Vec<Check> {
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
    let findings = crate::legacy::findings(&config.hosts);
    if !findings.is_empty() {
        checks.push(Check {
            name: "other tools".to_owned(),
            ok: true,
            detail: findings.join("; "),
        });
    }
    checks.push(Check {
        name: "journal".to_owned(),
        ok: true,
        detail: if journal::is_dirty() {
            "unfinished changes found; run `chai revert`".to_owned()
        } else {
            "clean".to_owned()
        },
    });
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

fn local_dns_check(config: &Config) -> Option<Check> {
    if crate::web::applied_count() == 0 {
        return None;
    }
    let first = config
        .hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".to_owned());
    Some(match crate::dns::query(53, &first) {
        Some(addresses) if !addresses.is_empty() => Check {
            name: "local dns".to_owned(),
            ok: true,
            detail: format!(
                "{first} -> {}",
                addresses
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        },
        _ => Check {
            name: "local dns".to_owned(),
            ok: false,
            detail: "rules exist but 127.0.0.1:53 does not answer".to_owned(),
        },
    })
}

fn relay_checks(config: &Config, host: &str) -> Vec<Check> {
    let mut relays = probe_all(&config.relays, host, config.timeout);
    relays.sort_by_key(|check| check.latency_ms);
    let healthy = relays.iter().any(|check| check.ok);
    let mut checks: Vec<Check> = relays
        .into_iter()
        .map(|check| Check {
            name: format!("relay {}", check.ip),
            ok: check.ok,
            detail: if check.ok {
                format!("TLS ok · HTTP {} · {} ms", check.code, check.latency_ms)
            } else if check.throttled {
                format!(
                    "answered and then stalled · {}",
                    check.error.unwrap_or_default()
                )
            } else {
                check
                    .error
                    .unwrap_or_else(|| format!("HTTP {}", check.code))
            },
        })
        .collect();
    if !healthy {
        let online = egress::network_ok();
        checks.push(Check {
            name: "uplink".to_owned(),
            ok: online,
            detail: if online {
                "the network works but no relay answered; the relays may be blocked".to_owned()
            } else {
                "no resolver answers; the machine looks offline".to_owned()
            },
        });
    }
    checks
}

/// Probes every relay at the same time.
fn probe_all(relays: &[String], host: &str, timeout: u64) -> Vec<RelayCheck> {
    use std::sync::Mutex;
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for relay in relays {
            let found = &found;
            scope.spawn(move || {
                let probe = egress::probe(relay, host, timeout);
                if let Ok(mut all) = found.lock() {
                    all.push(probe);
                }
            });
        }
    });
    found.into_inner().unwrap_or_default()
}
