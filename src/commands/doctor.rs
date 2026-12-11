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
    let checks = collect(style, &config);
    checks::render(style, args.json, &checks);
    if args.fix && !args.json {
        repair(style, &config);
    }
    let failed = checks.iter().any(|check| !check.ok);
    if !args.json && !failed {
        style.blank();
        style.hint("everything is ready: run `chai` with no arguments");
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// Builds every doctor row; the process and the network are touched here.
fn collect(style: &Style, config: &Config) -> Vec<Check> {
    let mut checks = tool_checks();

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
        checks.extend(relay_checks(style, config, &host));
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

    if let Some(check) = local_dns_check(config) {
        checks.push(check);
    }

    if has_curl && let Some(check) = crate::google::doctor_check(config) {
        checks.push(check);
    }

    if has_curl && let Some(check) = crate::smartdns::doctor_check(config, config.timeout) {
        checks.push(check);
    }

    checks.extend(environment_checks(config));

    checks
}

/// Rows about the local build: `agy`, installs, patches, the model, set-aside relays.
fn tool_checks() -> Vec<Check> {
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
    // A second installation is not an error, but it is the reason a patch or a
    // version check can look at a build the user is not running.
    let installs = provider::installed();
    if installs.len() > 1 {
        let others: Vec<String> = installs
            .iter()
            .skip(1)
            .take(3)
            .map(|agy| format!("v{} at {}", agy.version, agy.path.display()))
            .collect();
        checks.push(Check {
            name: "agy installs".to_owned(),
            ok: true,
            detail: format!(
                "{} found · using {} · also {}",
                installs.len(),
                installs[0].path.display(),
                others.join("; ")
            ),
        });
    }
    if !installs.is_empty() {
        checks.push(match crate::patch::state() {
            Ok(crate::patch::State::Stock) => Check {
                name: "patch".to_owned(),
                ok: true,
                detail: "stock · `chai patch apply --yes` removes the location gate".to_owned(),
            },
            Ok(crate::patch::State::Patched) => Check {
                name: "patch".to_owned(),
                ok: true,
                detail: "patched".to_owned(),
            },
            Ok(crate::patch::State::Unsupported) => Check {
                name: "patch".to_owned(),
                ok: false,
                detail: "no signature for this agy build; `chai update` may add one".to_owned(),
            },
            Err(error) => Check {
                name: "patch".to_owned(),
                ok: false,
                detail: error,
            },
        });
    }
    checks.extend(ide_check());
    let aside = crate::quarantine::aside();
    if !aside.is_empty() {
        checks.push(Check {
            name: "set aside".to_owned(),
            ok: true,
            detail: format!(
                "{} relay(s) after a region rejection; `chai relay list` shows them",
                aside.len()
            ),
        });
    }
    // Informational: a missing timestamp is not a failure, but a support report
    // without one cannot tell "never worked" from "worked ten minutes ago".
    checks.push(match crate::modelstamp::last() {
        Some((seconds, models)) => Check {
            name: "model".to_owned(),
            ok: true,
            detail: format!("answered {} ago · {models} models", crate::ui::age(seconds)),
        },
        None => Check {
            name: "model".to_owned(),
            ok: true,
            detail: "no successful `chai check` yet".to_owned(),
        },
    });
    checks
}

/// One row about the language-server copies: how many are patched or stock.
fn ide_check() -> Vec<Check> {
    let servers = crate::lspatch::targets();
    if servers.is_empty() {
        return Vec::new();
    }
    let (mut patched, mut stock, mut unknown) = (0, 0, 0);
    for target in &servers {
        match crate::lspatch::state(&target.path) {
            Ok(crate::lspatch::State::Patched) => patched += 1,
            Ok(crate::lspatch::State::Stock) => stock += 1,
            _ => unknown += 1,
        }
    }
    let detail = format!(
        "{} copie(s) · {patched} patched · {stock} stock · {unknown} skipped",
        servers.len()
    );
    vec![Check {
        name: "ide patch".to_owned(),
        ok: true,
        detail,
    }]
}

/// Patches every stock `agy` and language server; returns true on a change.
///
/// An app update replaces the language server, so every copy found is patched.
fn repair_patches(style: &Style) -> bool {
    let mut fixed = false;
    for agy in provider::installed() {
        if !matches!(
            crate::patch::state_at(&agy.path),
            Ok(crate::patch::State::Stock)
        ) {
            continue;
        }
        match crate::patch::apply_at(&agy) {
            Ok(applied) => {
                style.ok(
                    "agy",
                    &format!(
                        "v{} patched · {}",
                        applied.version,
                        applied.backup.display()
                    ),
                );
                fixed = true;
            }
            Err(error) => style.warn("agy", &error),
        }
    }
    for target in crate::lspatch::targets() {
        if !matches!(
            crate::lspatch::state(&target.path),
            Ok(crate::lspatch::State::Stock)
        ) {
            continue;
        }
        match crate::lspatch::apply(&target) {
            Ok(applied) => {
                style.ok(
                    "ide",
                    &format!(
                        "{} patched · {} occurrences · {}",
                        crate::lspatch::label(&applied.version),
                        applied.occurrences,
                        applied.backup.display()
                    ),
                );
                fixed = true;
            }
            Err(error) => style.warn("ide", &error),
        }
    }
    fixed
}

/// Repairs the states a user cannot fix by editing a file.
///
/// Only actions that restore what chai itself installed: restart a stopped
/// service, rebuild the WSL block, and clear the set-aside relay list. Anything
/// that touches other tools or deletes user data stays a hint.
fn repair(style: &Style, config: &Config) {
    style.blank();
    style.section("REPAIRING");
    let mut fixed = false;

    let status = crate::service::status();
    let dns_dead = crate::web::applied_count() > 0 && {
        let host = config
            .hosts
            .first()
            .cloned()
            .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".to_owned());
        crate::dns::query(53, &host).is_none_or(|addresses| addresses.is_empty())
    };
    if status.installed && (!status.active || dns_dead) {
        match crate::service::restart_job() {
            Ok(()) => {
                style.ok("service", "restarted");
                fixed = true;
            }
            Err(error) => style.warn(
                "service",
                &format!("{error}; run `chai service restart` with administrator rights"),
            ),
        }
    }
    if status.installed && !status.active && crate::commands::update::previous_binary().is_some() {
        style.hint("if the service stopped after an update: `chai update --rollback`");
    }

    #[cfg(windows)]
    if crate::wsl::available() {
        let stale = crate::wsl::stale_blocks();
        if !stale.is_empty() {
            match crate::wsl::install(style) {
                Ok(()) => {
                    style.ok("wsl", "proxy block rewritten");
                    fixed = true;
                }
                Err(error) => style.warn("wsl", &error),
            }
        }
    }

    if !crate::quarantine::aside().is_empty() {
        crate::quarantine::clear();
        style.ok("relay", "set-aside addresses will be tried again");
        fixed = true;
    }

    // A config with no relay and no Smart DNS has no working path at all; that
    // is the one state where the last good configuration is strictly better.
    if config.relays.is_empty() && !config.smart_dns {
        match crate::snapshot::restore() {
            Ok(path) => {
                style.ok(
                    "config",
                    &format!("restored the last working config to {}", path.display()),
                );
                style.hint(
                    "the service reads its own copy; run `chai install` or copy the file there",
                );
                fixed = true;
            }
            Err(error) => style.warn("config", &error),
        }
    }

    let pinned = crate::foreign::pins(config).map_or(0, |pins| pins.names.len());
    let rules = crate::foreign::dns_check(config).is_some();
    if pinned > 0 || rules {
        crate::foreign::cleanup(style, pinned > 0, rules);
        fixed = true;
    }

    fixed |= repair_patches(style);

    if !fixed {
        style.info("repair", "nothing to repair");
    }
    if journal::is_dirty() {
        style.hint("an unfinished change is journaled; run `chai revert` to undo it");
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
