//! Reading and writing the doctor report.
//!
//! The rows are the machine-readable half of `chipai doctor`: a stable code per
//! row, the zone it belongs to and one advice line. Replaying a report uses the
//! same renderer as a live run, so a support file looks exactly like a screen.

use std::process::ExitCode;

use crate::diagnosis::{self, Row};
use crate::ui::Style;

/// Replays a report written by `chipai doctor --json` somewhere else.
///
/// Nothing is probed: the rows carry what was measured, so a support report can
/// be read here without reproducing the network it came from.
pub(super) fn replay(style: &Style, args: &crate::cli::Args, path: &str) -> ExitCode {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            style.err("report", &format!("cannot read {path}: {error}"));
            return ExitCode::from(1);
        }
    };
    let rows = match diagnosis::parse(&text) {
        Ok(rows) => rows,
        Err(error) => {
            style.err("report", &error);
            return ExitCode::from(1);
        }
    };
    if !args.json {
        style.banner("report replay");
        style.info("file", path);
    }
    render(style, args.json, &rows);
    let failed = rows.iter().any(|row| !row.ok);
    if !args.json {
        close(style, &rows, failed);
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// Prints the rows as a table or as one JSON document.
pub(super) fn render(style: &Style, json: bool, rows: &[Row]) {
    if json {
        println!("{}", diagnosis::to_json(rows));
    } else {
        diagnosis::render_text(style, rows);
    }
}

/// The closing line: which zones need attention and the first advice for them.
pub(super) fn close(style: &Style, rows: &[Row], failed: bool) {
    if !failed {
        style.blank();
        style.hint("everything is ready: run `chipai` with no arguments");
        return;
    }
    let zones = diagnosis::failing_zones(rows);
    style.blank();
    style.hint(&format!(
        "{} row(s) need attention: {}",
        rows.iter().filter(|row| !row.ok).count(),
        zones.join(", ")
    ));
    if let Some(advice) = diagnosis::first_advice(rows) {
        style.hint(advice);
    }
}
