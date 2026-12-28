//! `chai doctor`: read-only environment diagnostics.

use std::process::ExitCode;

use crate::checks::Check;
use crate::config::Config;
use crate::diagnosis;
use crate::journal;
use crate::provider;
use crate::ui::Style;
use crate::{egress, egress::RelayCheck};

mod checks;
mod inspect;
mod repair;
mod report;
use checks::{
    aicode_check, dns_path_check, local_dns_check, oauth_check, updates_check, warp_check,
};
use report::{close, render};

/// Runs the diagnostics and never changes the system.
pub(crate) fn run(style: &Style, args: &crate::cli::Args) -> ExitCode {
    if let Some(path) = args.from.as_deref() {
        return report::replay(style, args, path);
    }
    let config = Config::load();
    if !args.json {
        style.banner("environment check");
    }
    let checks = collect(style, &config);
    let rows = diagnosis::rows(&checks);
    render(style, args.json, &rows);
    let failed = rows.iter().any(|row| !row.ok);
    if args.fix && !args.json {
        repair::repair(style, &config);
    }
    if !args.json {
        close(style, &rows, failed);
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// Builds every doctor row; the process and the network are touched here.
fn collect(style: &Style, config: &Config) -> Vec<Check> {
    let mut checks = tool_checks(config);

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

    let service_status = crate::service::status();
    checks.push(Check {
        name: "service".to_owned(),
        ok: service_status.active,
        detail: match service_status {
            status if status.active => "running · starts at boot".to_owned(),
            status if status.installed => {
                "installed but stopped; `chai doctor --fix` restarts it".to_owned()
            }
            _ => "not installed; `chai install` makes it permanent".to_owned(),
        },
    });

    if let Some(check) = local_dns_check(config) {
        checks.push(check);
    }

    if let Some(check) = dns_path_check(config) {
        checks.push(check);
    }

    if let Some(check) = warp_check(config) {
        checks.push(check);
    }

    if has_curl && let Some(check) = oauth_check(config) {
        checks.push(check);
    }

    if has_curl && let Some(check) = aicode_check(config) {
        checks.push(check);
    }

    if has_curl && let Some(check) = crate::google::doctor_check(config) {
        checks.push(check);
    }

    if has_curl && let Some(check) = crate::smartdns::doctor_check(config, config.timeout) {
        checks.push(check);
    }

    checks.push(crate::logs::doctor_check());
    checks.extend(environment_checks(config));

    checks
}

/// Rows about the local build: `agy`, installs, patches, the model, set-aside relays.
fn tool_checks(config: &Config) -> Vec<Check> {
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
    // Another installation is worth naming: it is the reason a patch or a
    // version check can look at a build the user is not running. Different
    // versions mean an update left one of them behind, so that row warns.
    let installs = provider::installed();
    if installs.len() > 1 {
        let first = &installs[0];
        let others: Vec<String> = installs
            .iter()
            .skip(1)
            .take(3)
            .map(|agy| format!("v{} at {}", agy.version, agy.path.display()))
            .collect();
        let differ = installs.iter().any(|agy| agy.version != first.version);
        checks.push(Check {
            name: "agy installs".to_owned(),
            ok: !differ,
            detail: format!(
                "{} found · using v{} at {} · also {}{}",
                installs.len(),
                first.version,
                first.path.display(),
                others.join("; "),
                if differ {
                    "; versions differ - remove the stale copy or fix PATH"
                } else {
                    ""
                }
            ),
        });
    }
    if !installs.is_empty() {
        checks.push(agy_patch_check(&installs));
    }
    checks.extend(ide_check());
    checks.extend(ide_gate_check());
    checks.extend(signature_checks());
    checks.push(updates_check(config));
    let refused = crate::deny::configured(config);
    if !refused.is_empty() {
        checks.push(Check {
            name: "relay region".to_owned(),
            ok: false,
            detail: format!(
                "{} named with `relay =` answer `User location is not supported`; \
                 remove them or expect one refusal each",
                refused.join(", ")
            ),
        });
    }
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

/// One row over every `agy` copy: a second stock or partial copy must not hide
/// behind a patched first one.
fn agy_patch_check(installs: &[provider::Agy]) -> Check {
    let mut patched = 0_usize;
    let mut stock = Vec::new();
    let mut unsupported = Vec::new();
    let mut errors = Vec::new();
    let states = inspect::all(installs, |agy| crate::patch::state_at(&agy.path));
    for (agy, state) in installs.iter().zip(states) {
        match state {
            Ok(crate::patch::State::Patched) => patched += 1,
            Ok(crate::patch::State::Stock | crate::patch::State::Partial) => {
                stock.push(format!("v{} at {}", agy.version, agy.path.display()));
            }
            Ok(crate::patch::State::Unsupported) => {
                unsupported.push(format!("v{} at {}", agy.version, agy.path.display()));
            }
            Err(error) => errors.push(error),
        }
    }
    if stock.is_empty() && unsupported.is_empty() && errors.is_empty() {
        return Check {
            name: "patch".to_owned(),
            ok: true,
            detail: if installs.len() == 1 {
                "patched".to_owned()
            } else {
                format!("{patched} copies patched")
            },
        };
    }
    let mut parts = Vec::new();
    if !stock.is_empty() {
        parts.push(format!(
            "stock {} · `chai patch apply --yes` patches every copy",
            stock.join("; ")
        ));
    }
    if !unsupported.is_empty() {
        parts.push(format!(
            "no signature for {}; `chai update` may add one",
            unsupported.join("; ")
        ));
    }
    parts.extend(errors);
    Check {
        name: "patch".to_owned(),
        ok: false,
        detail: parts.join(" · "),
    }
}

/// One row about the language-server copies: how many are patched or stock.
fn ide_check() -> Vec<Check> {
    let servers = crate::lspatch::targets();
    if servers.is_empty() {
        return Vec::new();
    }
    let (mut patched, mut stock, mut unknown) = (0, 0, 0);
    let states = inspect::all(&servers, |target| crate::lspatch::state(&target.path));
    for state in states {
        match state {
            Ok(crate::lspatch::State::Patched) => patched += 1,
            Ok(crate::lspatch::State::Stock | crate::lspatch::State::Partial) => stock += 1,
            _ => unknown += 1,
        }
    }
    let detail = format!(
        "{} copie(s) · {patched} patched · {stock} stock · {unknown} skipped",
        servers.len()
    );
    vec![Check {
        name: "ide patch".to_owned(),
        ok: stock == 0 && unknown == 0,
        detail,
    }]
}

/// One row about the IDE main-process tier gate scripts and archives.
fn ide_gate_check() -> Vec<Check> {
    let targets = crate::idepatch::targets();
    if targets.is_empty() {
        return Vec::new();
    }
    let (mut patched, mut stock, mut unknown) = (0, 0, 0);
    let states = inspect::all(&targets, |target| crate::idepatch::state(&target.path));
    for state in states {
        match state {
            Ok(crate::idepatch::State::Patched) => patched += 1,
            Ok(crate::idepatch::State::Stock | crate::idepatch::State::Partial) => stock += 1,
            _ => unknown += 1,
        }
    }
    vec![Check {
        name: "ide gate".to_owned(),
        ok: stock == 0 && unknown == 0,
        detail: format!(
            "{} file(s) · {patched} patched · {stock} stock · {unknown} skipped",
            targets.len()
        ),
    }]
}

/// macOS only: the bundle seal around every language server chai can see.
///
/// Replacing a resource inside an `.app` invalidates `CodeResources`; when the
/// re-sign did not happen, Gatekeeper reports the app as damaged. The row names
/// the bundle so the repair command is obvious.
#[cfg(target_os = "macos")]
fn signature_checks() -> Vec<Check> {
    let mut seen = std::collections::BTreeSet::new();
    let mut checks = Vec::new();
    let server_paths = crate::lspatch::targets()
        .into_iter()
        .map(|target| target.path)
        .collect::<Vec<_>>();
    let gate_paths = crate::idepatch::targets()
        .into_iter()
        .map(|target| target.path)
        .collect::<Vec<_>>();
    let mut bundles = Vec::new();
    for path in server_paths.iter().chain(gate_paths.iter()) {
        let Some(bundle) = crate::lspatch::resign::bundle_root(path) else {
            continue;
        };
        if seen.insert(bundle.clone()) {
            bundles.push(bundle);
        }
    }
    let validity = inspect::all(&bundles, |bundle| {
        Ok(crate::lspatch::resign::verification(bundle))
    });
    for (bundle, valid) in bundles.iter().zip(validity) {
        let reason = valid.err();
        checks.push(Check {
            name: "signature".to_owned(),
            ok: reason.is_none(),
            detail: format!(
                "{} · {}",
                bundle.display(),
                match reason {
                    None => "valid".to_owned(),
                    Some(error) =>
                        format!("broken: {error}; `chai patch restore` puts the original back"),
                }
            ),
        });
    }
    checks
}

#[cfg(not(target_os = "macos"))]
fn signature_checks() -> Vec<Check> {
    Vec::new()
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
