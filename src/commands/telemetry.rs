//! `chai telemetry`: inspect, disable and restore client telemetry switches.

use std::process::ExitCode;

use crate::ui::Style;

/// Runs the telemetry subcommand for the requested action.
pub(crate) fn run(style: &Style, action: Option<&str>, strict: bool) -> ExitCode {
    match action.unwrap_or("status") {
        "status" => status(style),
        "off" => off(style, strict),
        "restore" | "on" => restore(style),
        other => {
            style.err("telemetry", &format!("unknown action: {other}"));
            style.hint("use status, off or restore");
            ExitCode::from(2)
        }
    }
}

fn status(style: &Style) -> ExitCode {
    let status = crate::telemetry::status();
    let detail = if !status.exists {
        "no Codex config found · `chai telemetry off` creates one".to_owned()
    } else if status.strict_off {
        format!("{} · telemetry off (strict)", status.path.display())
    } else if status.standard_off {
        format!("{} · telemetry off", status.path.display())
    } else {
        format!(
            "{} · telemetry still on · `chai telemetry off` disables it",
            status.path.display()
        )
    };
    let kind = if status.standard_off { 'o' } else { 'i' };
    style.heading(kind, &detail);
    let mut rows: Vec<(char, &str, String)> = Vec::new();
    for entry in &status.entries {
        let kind = if entry.ok { 'o' } else { 'i' };
        let actual = entry.actual.as_deref().unwrap_or("not set");
        rows.push((
            kind,
            "codex",
            format!("{} = {actual} (want {})", entry.label, entry.desired),
        ));
    }
    rows.push((
        'o',
        "agy",
        "ANTIGRAVITY_DISABLE_TELEMETRY=1 via chai shell block and child environment".to_owned(),
    ));
    for (kind, label, detail) in rows {
        match kind {
            'o' => style.ok(label, &detail),
            'i' => style.info(label, &detail),
            _ => style.warn(label, &detail),
        }
    }
    if !status.standard_off {
        style.hint("run `chai telemetry off` to disable Codex analytics, OTLP and feedback");
    } else if !status.strict_off {
        style.hint("`chai telemetry off --strict` also disables Statsig feature gates");
    } else {
        style.hint("`chai telemetry restore` puts the original Codex config back");
    }
    ExitCode::SUCCESS
}

fn off(style: &Style, strict: bool) -> ExitCode {
    match crate::telemetry::off(strict) {
        Ok(message) => {
            style.ok("telemetry", &message);
            if strict {
                style.info(
                    "strict",
                    "Statsig gates are off; features gated by Statsig may not list",
                );
            }
            style.hint("`chai telemetry restore` puts the original Codex config back");
            ExitCode::SUCCESS
        }
        Err(error) => {
            style.err("telemetry", &error);
            ExitCode::from(1)
        }
    }
}

fn restore(style: &Style) -> ExitCode {
    match crate::telemetry::restore() {
        Ok(message) => {
            style.ok("telemetry", &message);
            ExitCode::SUCCESS
        }
        Err(error) => {
            style.err("telemetry", &error);
            ExitCode::from(1)
        }
    }
}
