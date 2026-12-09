//! Protocol matrix: what each relay answers for each browser surface.
//!
//! One probe per domain, relay and pinned protocol version. The matrix answers
//! "which relays and protocols work from here", which a single TLS check cannot.

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::Config;
use crate::egress::{self, RelayCheck, Variant, Verdict};
use crate::plan::{self, Plan};
use crate::ui::{self, Style};
use crate::web;

/// Domains probed at the same time.
const PROBE_THREADS: usize = 10;

/// Matrix probes are shorter than a full relay check.
const MATRIX_TIMEOUT: u64 = 8;

/// One domain on one relay, with one cell per protocol variant.
pub(crate) struct Row {
    pub(crate) domain: String,
    pub(crate) relay: Ipv4Addr,
    pub(crate) cells: Vec<(Variant, RelayCheck)>,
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
}

/// `chai check --matrix`: the full grid over every browser domain.
pub(crate) fn run(style: &Style, config: &Config) -> ExitCode {
    style.banner("protocol matrix");
    let relays = relay_addresses(config);
    if relays.is_empty() {
        style.err("relay", "no usable IPv4 relay address in the config");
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
    let rows = ui::spin(style, "probing protocols", || {
        measure(&relays, &domains, timeout)
    });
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
    let relays = relay_addresses(config);
    if relays.is_empty() {
        style.warn("matrix", "no usable IPv4 relay address in the config");
        return;
    }
    let anchors: Vec<&str> = web::GROUPS.iter().map(|group| group.anchor).collect();
    let timeout = MATRIX_TIMEOUT.min(config.timeout);
    style.section("CHECKING THE NETWORK");
    let rows = ui::spin(style, "probing protocols", || {
        measure(&relays, &anchors, timeout)
    });
    for row in rows.iter().filter(|row| row.verdict() != Verdict::Ok) {
        show_row(style, row);
    }
    note(style, &rows);
    ranking(style, &rows);

    let relays = crate::relaylist::merged(config);
    let plan = ui::spin(style, "checking browser surfaces", || {
        plan::plan(&relays, config.timeout, config.direct_first)
    });
    println!();
    plan::panel(style, "what works", &plan);
    report(style, &plan);
    if let Some(path) = save(&rows) {
        style.info("matrix", &path.display().to_string());
    }
}

fn relay_addresses(config: &Config) -> Vec<Ipv4Addr> {
    crate::relaylist::merged(config)
        .iter()
        .filter_map(|relay| relay.parse::<Ipv4Addr>().ok())
        .collect()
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

/// Probes each domain on every relay and every protocol, in parallel.
fn measure(relays: &[Ipv4Addr], domains: &[&str], timeout: u64) -> Vec<Row> {
    let found: Mutex<Vec<Row>> = Mutex::new(Vec::new());
    let chunk = domains.len().div_ceil(PROBE_THREADS).max(1);
    std::thread::scope(|scope| {
        for slice in domains.chunks(chunk) {
            let found = &found;
            scope.spawn(move || {
                for domain in slice {
                    probe_domain(found, relays, domain, timeout);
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

/// Probes one domain on every relay.
fn probe_domain(found: &Mutex<Vec<Row>>, relays: &[Ipv4Addr], domain: &str, timeout: u64) {
    for relay in relays {
        store(found, probe_row(*relay, domain, timeout));
    }
}

/// Stores one row, ignoring a poisoned lock.
fn store(found: &Mutex<Vec<Row>>, row: Row) {
    if let Ok(mut all) = found.lock() {
        all.push(row);
    }
}

fn probe_row(relay: Ipv4Addr, domain: &str, timeout: u64) -> Row {
    let address = relay.to_string();
    let cells = Variant::ALL
        .iter()
        .map(|variant| {
            (
                *variant,
                egress::probe_variant(&address, domain, timeout, *variant),
            )
        })
        .collect();
    Row {
        domain: domain.to_owned(),
        relay,
        cells,
    }
}

/// Prints one line per domain and relay.
fn render(style: &Style, rows: &[Row]) {
    for row in rows {
        show_row(style, row);
    }
}

/// Prints one row with its protocol verdicts.
fn show_row(style: &Style, row: &Row) {
    let detail = row
        .cells
        .iter()
        .map(|(variant, check)| format!("{} {}", variant.label(), token(check.verdict())))
        .collect::<Vec<_>>()
        .join(" · ");
    let detail = format!("{} · {detail}", row.relay);
    match row.verdict() {
        Verdict::Ok => style.ok(&row.domain, &detail),
        Verdict::Unsupported => style.info(&row.domain, &detail),
        Verdict::Throttled => style.warn(&row.domain, &detail),
        Verdict::Failed => style.err(&row.domain, &detail),
    }
}

/// Explains that a local `curl` build may lack a protocol flag.
fn note(style: &Style, rows: &[Row]) {
    let missing = rows
        .iter()
        .flat_map(|row| &row.cells)
        .any(|(_, check)| check.unsupported);
    if missing {
        style.info(
            "note",
            "n/a means this curl build lacks the protocol flag, not that the relay refused it",
        );
    }
}

/// Orders relays by how many cells answered, for a multi-relay config.
fn ranking(style: &Style, rows: &[Row]) {
    let mut score: std::collections::BTreeMap<Ipv4Addr, usize> = std::collections::BTreeMap::new();
    for row in rows {
        if row.verdict() == Verdict::Ok {
            *score.entry(row.relay).or_default() += 1;
        }
    }
    let mut ordered: Vec<(Ipv4Addr, usize)> = score.into_iter().collect();
    ordered.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    if let Some((_, top)) = ordered.first()
        && ordered.len() > 1
    {
        let total = rows.len();
        let places: Vec<String> = ordered
            .iter()
            .map(|(relay, count)| format!("{relay} {count}/{total}"))
            .collect();
        style.hint(&format!(
            "relay order by answered checks: {}",
            places.join(", ")
        ));
        let _ = top;
    }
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

fn token(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Ok => "ok",
        Verdict::Unsupported => "n/a",
        Verdict::Throttled => "stalled",
        Verdict::Failed => "failed",
    }
}

/// Saves the grid as tab-separated rows for a bug report.
fn save(rows: &[Row]) -> Option<PathBuf> {
    use std::fmt::Write as _;
    let mut text = String::new();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    let _ = writeln!(text, "# chai {} matrix {stamp}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(text, "domain\trelay\tprotocol\tverdict\tcode\tmilliseconds");
    for row in rows {
        for (variant, check) in &row.cells {
            let _ = writeln!(
                text,
                "{}\t{}\t{}\t{}\t{}\t{}",
                row.domain,
                row.relay,
                variant.label(),
                token(check.verdict()),
                check.code,
                check.latency_ms
            );
        }
    }
    let path = crate::config::data_dir().join("matrix.tsv");
    if let Some(parent) = path.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return None;
    }
    std::fs::write(&path, text).ok().map(|()| path)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            cells: vec![
                (Variant::Http1, check(true, false)),
                (Variant::Tls12, check(true, false)),
                (Variant::Tls13, check(false, true)),
            ],
        };
        assert_eq!(row.verdict(), Verdict::Ok);
    }
}
