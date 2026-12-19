//! Rendering and saving the protocol grid.
//!
//! Kept apart from the probes so the measurement file stays readable; this is
//! the part that prints one line per domain and writes `matrix.tsv`.

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::egress::Verdict;
use crate::ui::Style;

use super::Row;

/// Prints one line per domain and relay.
pub(super) fn render(style: &Style, rows: &[Row]) {
    for row in rows {
        show_row(style, row);
    }
}

/// Prints one row with its protocol verdicts.
pub(super) fn show_row(style: &Style, row: &Row) {
    let cells = row
        .cells
        .iter()
        .map(|(variant, check)| format!("{} {}", variant.label(), token(check.verdict())))
        .collect::<Vec<_>>()
        .join(" · ");
    let origin = row.origin();
    let mut detail = format!("{origin} · {cells}");
    if row.verdict() != Verdict::Ok
        && let Some(reason) = row.reason()
    {
        detail.push_str(" · ");
        detail.push_str(&one_line(reason));
    }
    match row.verdict() {
        Verdict::Ok => style.ok(&row.domain, &detail),
        Verdict::Unsupported => style.info(&row.domain, &detail),
        Verdict::Challenged | Verdict::Throttled => style.warn(&row.domain, &detail),
        Verdict::Failed => style.err(&row.domain, &detail),
    }
}

/// Explains that a local `curl` build may lack a protocol flag.
pub(super) fn note(style: &Style, rows: &[Row]) {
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
    let challenged = rows
        .iter()
        .flat_map(|row| &row.cells)
        .any(|(_, check)| check.verdict() == Verdict::Challenged);
    if challenged {
        style.info(
            "note",
            "challenge means the site answered with its captcha page for that pinned protocol, \
             not that the relay refused the name",
        );
    }
}

/// Collapses whitespace so a reason fits on one line and one TSV column.
fn one_line(reason: &str) -> String {
    reason.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Orders the configured relays by how many cells answered, for a multi-relay
/// config. Smart DNS addresses are left out: they are not a relay choice.
pub(super) fn ranking(style: &Style, rows: &[Row]) {
    let mut score: std::collections::BTreeMap<Ipv4Addr, usize> = std::collections::BTreeMap::new();
    for row in rows.iter().filter(|row| !row.smart) {
        if row.verdict() == Verdict::Ok {
            *score.entry(row.relay).or_default() += 1;
        }
    }
    let mut ordered: Vec<(Ipv4Addr, usize)> = score.into_iter().collect();
    ordered.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    if let Some((_, top)) = ordered.first()
        && ordered.len() > 1
    {
        let total = rows.iter().filter(|row| !row.smart).count();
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

/// Saves the grid as tab-separated rows for a bug report.
pub(super) fn save(rows: &[Row]) -> Option<PathBuf> {
    use std::fmt::Write as _;
    let mut text = String::new();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    let _ = writeln!(text, "# chai {} matrix {stamp}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(
        text,
        "domain\trelay\tprotocol\tverdict\tcode\tmilliseconds\treason"
    );
    for row in rows {
        for (variant, check) in &row.cells {
            let reason = check.error.as_deref().map_or_else(String::new, one_line);
            let _ = writeln!(
                text,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                row.domain,
                row.relay,
                variant.label(),
                token(check.verdict()),
                check.code,
                check.latency_ms,
                reason
            );
        }
    }
    let path = crate::config::data_dir().join("matrix.tsv");
    if let Some(parent) = path.parent()
        && crate::config::private_dir(parent).is_err()
    {
        return None;
    }
    std::fs::write(&path, text).ok().map(|()| path)
}

fn token(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Ok => "ok",
        Verdict::Unsupported => "n/a",
        Verdict::Challenged => "challenge",
        Verdict::Throttled => "stalled",
        Verdict::Failed => "failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_stays_on_one_tab_free_line() {
        assert_eq!(
            one_line("curl: (7) Failed\n\tconnection refused"),
            "curl: (7) Failed connection refused"
        );
        assert_eq!(one_line("  "), "");
    }
}
