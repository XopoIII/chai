//! Protocol matrix: what each relay answers for each browser surface.
//!
//! One probe per domain, relay and pinned protocol version. The matrix answers
//! "which relays and protocols work from here", which a single TLS check cannot.

use std::net::Ipv4Addr;
use std::process::ExitCode;
use std::sync::Mutex;

use crate::config::Config;
use crate::egress::{self, RelayCheck, Variant, Verdict};
use crate::plan::{self, Plan};
use crate::ui::{self, Style};
use crate::web;

mod grid;

use grid::{note, ranking, render, save, show_row};

/// Domains probed at the same time.
const PROBE_THREADS: usize = 10;

/// Matrix probes are shorter than a full relay check.
const MATRIX_TIMEOUT: u64 = 8;

/// One domain on one relay, with one cell per protocol variant.
pub(crate) struct Row {
    pub(crate) domain: String,
    pub(crate) relay: Ipv4Addr,
    /// The address came from a Smart DNS provider, not from the config.
    pub(crate) smart: bool,
    pub(crate) cells: Vec<(Variant, RelayCheck)>,
}

/// One planned probe: a domain and the address that should serve it.
struct Target<'a> {
    domain: &'a str,
    relay: Ipv4Addr,
    smart: bool,
}

impl Row {
    /// A row counts as working when at least one protocol answered and none
    /// failed. A locally unsupported protocol is not a relay fault.
    fn verdict(&self) -> Verdict {
        let mut answered = false;
        let mut stalled = false;
        let mut unsupported = 0;
        for (_, check) in &self.cells {
            match check.verdict() {
                Verdict::Failed => return Verdict::Failed,
                Verdict::Throttled => stalled = true,
                Verdict::Unsupported => unsupported += 1,
                Verdict::Ok => answered = true,
            }
        }
        if answered {
            if stalled {
                Verdict::Throttled
            } else {
                Verdict::Ok
            }
        } else if unsupported == self.cells.len() {
            Verdict::Unsupported
        } else {
            Verdict::Failed
        }
    }

    /// Address and origin of the row, for the one-line report.
    fn origin(&self) -> String {
        if self.smart {
            format!("{} · smart dns", self.relay)
        } else {
            self.relay.to_string()
        }
    }
}

/// `chipai check --matrix`: the full grid over every browser domain.
pub(crate) fn run(style: &Style, config: &Config) -> ExitCode {
    style.banner("protocol matrix");
    let mut relays = relay_addresses(config);
    let mut smart = false;
    if relays.is_empty() {
        relays = provider_relays(config);
        smart = !relays.is_empty();
    }
    if relays.is_empty() {
        style.err(
            "relay",
            "no relay configured and no provider relay answered",
        );
        style.hint("set `relay =` in the config or run `chipai web --dry-run`");
        return ExitCode::from(1);
    }
    let mut domains: Vec<&str> = Vec::new();
    for group in web::GROUPS {
        for domain in group.domains {
            if !domains.contains(domain) {
                domains.push(domain);
            }
        }
    }
    style.info(
        "probes",
        &format!(
            "{} domains × {} relays × {} protocols",
            domains.len(),
            relays.len(),
            Variant::ALL.len()
        ),
    );
    let timeout = MATRIX_TIMEOUT.min(config.timeout);
    let mut targets: Vec<Target> = Vec::new();
    for domain in &domains {
        for relay in &relays {
            targets.push(Target {
                domain,
                relay: *relay,
                smart,
            });
        }
    }
    if config.smart_dns && !smart {
        style.info(
            "smart dns",
            "Google groups may use provider relays; this grid probes the configured relays only",
        );
    }
    let rows = ui::spin(style, "probing protocols", || measure(&targets, timeout));
    render(style, &rows);
    note(style, &rows);
    ranking(style, &rows);
    if let Some(path) = save(&rows) {
        style.info("saved", &path.display().to_string());
    }
    let working = rows
        .iter()
        .filter(|row| row.cells.iter().any(|(_, check)| check.ok))
        .count();
    if working == 0 {
        style.err("matrix", "no relay answered any domain");
        return ExitCode::from(1);
    }
    style.ok(
        "matrix",
        &format!("{working} of {} checks answered", rows.len()),
    );
    ExitCode::SUCCESS
}

/// Runs before the service is installed and reports what works from here.
pub(crate) fn assess(style: &Style, config: &Config) {
    if !crate::provider::has_cmd("curl") {
        style.warn("matrix", "curl is missing; relay checks are unavailable");
        return;
    }
    let timeout = MATRIX_TIMEOUT.min(config.timeout);
    let smart = crate::smartdns::resolve(config, timeout);
    if let Some((answered, total)) = crate::smartdns::provider_summary(config, timeout) {
        if answered == 0 {
            style.warn(
                "smart dns",
                &format!(
                    "no provider answered from this network (0/{total}); \
                     the relay path is used instead"
                ),
            );
        } else if answered < total {
            style.warn(
                "smart dns",
                &format!(
                    "{answered}/{total} providers answered; the rest are blocked \
                     by the network or have moved"
                ),
            );
        } else {
            style.ok(
                "smart dns",
                &format!("{answered}/{total} providers answered"),
            );
        }
    }
    let targets = assess_targets(&smart, &relay_addresses(config));
    let rows = if targets.is_empty() {
        style.warn(
            "matrix",
            "no relay configured and no provider relay answered; checking the plan only",
        );
        Vec::new()
    } else {
        style.section("CHECKING THE NETWORK");
        ui::spin(style, "probing protocols", || measure(&targets, timeout))
    };
    if !rows.is_empty() {
        let failed: Vec<&Row> = rows
            .iter()
            .filter(|row| row.verdict() != Verdict::Ok)
            .collect();
        for row in &failed {
            show_row(style, row);
        }
        if failed.is_empty() {
            style.ok(
                "protocols",
                &format!(
                    "{} measured surfaces answered on the planned path",
                    rows.len()
                ),
            );
        } else {
            note(style, &rows);
        }
        ranking(style, &rows);
    }

    let relays = crate::relaylist::merged(config);
    let plan = ui::spin(style, "checking browser surfaces", || {
        plan::plan(&relays, config, config.direct_first)
    });
    style.blank();
    plan::panel(style, "what works", &plan);
    report(style, &plan);
    if !rows.is_empty()
        && let Some(path) = save(&rows)
    {
        style.info("matrix", &path.display().to_string());
    }
}

/// Verified provider relays, for a grid without a configured address.
fn provider_relays(config: &Config) -> Vec<Ipv4Addr> {
    let mut addresses: Vec<Ipv4Addr> =
        crate::smartdns::resolve(config, MATRIX_TIMEOUT.min(config.timeout))
            .into_values()
            .flatten()
            .collect();
    addresses.sort();
    addresses.dedup();
    addresses
}

fn relay_addresses(config: &Config) -> Vec<Ipv4Addr> {
    crate::relaylist::merged(config)
        .iter()
        .filter_map(|relay| relay.parse::<Ipv4Addr>().ok())
        .collect()
}

/// Measures each group on the address the plan will actually use: the Smart
/// DNS relay when the group is served through a provider, the configured
/// relays otherwise. Probing the config relay for a group that already moved
/// to a provider reports a failure the plan does not have.
fn assess_targets(
    smart: &std::collections::BTreeMap<String, Vec<Ipv4Addr>>,
    relays: &[Ipv4Addr],
) -> Vec<Target<'static>> {
    let mut targets = Vec::new();
    for group in web::GROUPS {
        match smart.get(group.name).filter(|list| !list.is_empty()) {
            Some(addresses) => {
                for address in addresses {
                    targets.push(Target {
                        domain: group.anchor,
                        relay: *address,
                        smart: true,
                    });
                }
            }
            None => {
                for relay in relays {
                    targets.push(Target {
                        domain: group.anchor,
                        relay: *relay,
                        smart: false,
                    });
                }
            }
        }
    }
    targets
}

/// Three names plus a count, so one line stays readable.
fn short(names: &[String]) -> String {
    let head = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    if names.len() > 3 {
        format!("{head} and {} more", names.len() - 3)
    } else {
        head
    }
}

fn report(style: &Style, plan: &Plan) {
    if !plan.direct.is_empty() {
        style.info(
            "direct",
            &format!(
                "{} domains already work directly: {}",
                plan.direct.len(),
                short(&plan.direct)
            ),
        );
    }
    if !plan.skipped.is_empty() {
        style.info(
            "skipped",
            &format!(
                "{} relay-unsupported domains stay direct: {}",
                plan.skipped.len(),
                short(&plan.skipped)
            ),
        );
    }
    if !plan.throttled.is_empty() {
        style.warn(
            "throttled",
            &format!(
                "{} domains answered and then stalled: {}",
                plan.throttled.len(),
                short(&plan.throttled)
            ),
        );
    }
    if !plan.online {
        style.err("uplink", "no internet and no relay answered");
    }
}

/// Probes every target and every protocol, in parallel.
fn measure(targets: &[Target], timeout: u64) -> Vec<Row> {
    let found: Mutex<Vec<Row>> = Mutex::new(Vec::new());
    let chunk = targets.len().div_ceil(PROBE_THREADS).max(1);
    std::thread::scope(|scope| {
        for slice in targets.chunks(chunk) {
            let found = &found;
            scope.spawn(move || {
                for target in slice {
                    store(found, probe_row(target, timeout));
                }
            });
        }
    });
    let mut rows = found.into_inner().unwrap_or_default();
    rows.sort_by(|left, right| {
        left.domain
            .cmp(&right.domain)
            .then(left.relay.cmp(&right.relay))
    });
    rows
}

/// Stores one row, ignoring a poisoned lock.
fn store(found: &Mutex<Vec<Row>>, row: Row) {
    if let Ok(mut all) = found.lock() {
        all.push(row);
    }
}

fn probe_row(target: &Target, timeout: u64) -> Row {
    let address = target.relay.to_string();
    let cells = Variant::ALL
        .iter()
        .map(|variant| {
            (
                *variant,
                egress::probe_variant(&address, target.domain, timeout, *variant),
            )
        })
        .collect();
    Row {
        domain: target.domain.to_owned(),
        relay: target.relay,
        smart: target.smart,
        cells,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smart_group_is_measured_on_the_provider_relay() {
        let smart = std::collections::BTreeMap::from([(
            "Gemini".to_owned(),
            vec![Ipv4Addr::new(45, 91, 138, 24)],
        )]);
        let relays = [Ipv4Addr::new(45, 131, 64, 204)];
        let targets = assess_targets(&smart, &relays);

        let gemini: Vec<&Target> = targets
            .iter()
            .filter(|target| target.domain == "gemini.google.com")
            .collect();
        assert_eq!(gemini.len(), 1);
        assert!(gemini[0].smart);
        assert_eq!(gemini[0].relay, Ipv4Addr::new(45, 91, 138, 24));

        let accounts: Vec<&Target> = targets
            .iter()
            .filter(|target| target.domain == "accounts.google.com")
            .collect();
        assert_eq!(accounts.len(), 1);
        assert!(!accounts[0].smart);
        assert_eq!(accounts[0].relay, Ipv4Addr::new(45, 131, 64, 204));
    }

    #[test]
    fn a_smart_dns_row_is_marked_in_the_output() {
        let check = RelayCheck {
            ip: "45.91.138.24".to_owned(),
            code: 302,
            latency_ms: 10,
            ok: true,
            throttled: false,
            unsupported: false,
            error: None,
        };
        let row = Row {
            domain: "accounts.google.com".to_owned(),
            relay: Ipv4Addr::new(45, 91, 138, 24),
            smart: true,
            cells: vec![(Variant::Http1, check)],
        };
        assert_eq!(row.origin(), "45.91.138.24 · smart dns");
    }

    #[test]
    fn a_row_reports_the_worst_cell() {
        let check = |ok: bool| RelayCheck {
            ip: "45.131.64.204".to_owned(),
            code: if ok { 200 } else { 0 },
            latency_ms: 10,
            ok,
            throttled: false,
            unsupported: false,
            error: (!ok).then(|| "refused".to_owned()),
        };
        let row = Row {
            domain: "chatgpt.com".to_owned(),
            relay: Ipv4Addr::new(45, 131, 64, 204),
            smart: false,
            cells: vec![
                (Variant::Http1, check(true)),
                (Variant::Tls12, check(true)),
                (Variant::Tls13, check(false)),
            ],
        };
        assert_eq!(row.verdict(), Verdict::Failed);
    }

    #[test]
    fn a_locally_unsupported_protocol_does_not_fail_the_row() {
        let check = |ok: bool, unsupported: bool| RelayCheck {
            ip: "45.131.64.204".to_owned(),
            code: if ok { 200 } else { 0 },
            latency_ms: 10,
            ok,
            throttled: false,
            unsupported,
            error: (!ok).then(|| "refused".to_owned()),
        };
        let row = Row {
            domain: "gemini.google.com".to_owned(),
            relay: Ipv4Addr::new(45, 131, 64, 204),
            smart: false,
            cells: vec![
                (Variant::Http1, check(true, false)),
                (Variant::Tls12, check(true, false)),
                (Variant::Tls13, check(false, true)),
            ],
        };
        assert_eq!(row.verdict(), Verdict::Ok);
    }
}
