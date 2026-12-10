//! `chai doctor`: read-only environment diagnostics.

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
        checks.extend(relay_checks(style, &config, &host));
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

    if has_curl && let Some(check) = crate::google::doctor_check(&config) {
        checks.push(check);
    }

    if has_curl && let Some(check) = crate::smartdns::doctor_check(&config, config.timeout) {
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

/// Doctor-only rows: other tools and an unfinished journal.
fn environment_checks(config: &Config) -> Vec<Check> {
    let mut checks = crate::environment::checks(config);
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
    #[cfg(windows)]
    if crate::wsl::available() {
        let stale = crate::wsl::stale_blocks();
        if !stale.is_empty() {
            checks.push(Check {
                name: "wsl".to_owned(),
                ok: false,
                detail: format!(
                    "{}: old proxy block; run `chai wsl install`",
                    stale.join(", ")
                ),
            });
        }
    }
    checks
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

fn relay_checks(style: &Style, config: &Config, host: &str) -> Vec<Check> {
    if config.relays.is_empty() {
        return vec![Check {
            name: "relay".to_owned(),
            ok: config.smart_dns,
            detail: if config.smart_dns {
                "none configured; Smart DNS supplies a provider relay".to_owned()
            } else {
                "none configured and smart_dns is off; set `relay =`".to_owned()
            },
        }];
    }
    let mut relays = crate::ui::spin(style, "probing relays", || {
        probe_all(&config.relays, host, config.timeout)
    });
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
