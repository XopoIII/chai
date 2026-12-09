//! `chai support`: collect a diagnostics file without secrets.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};

use crate::service;
use crate::ui::Style;

const LOG_TAIL: usize = 60;

/// Writes `chai-support.txt` and prints its path.
pub(crate) fn run(style: &Style) -> ExitCode {
    style.banner("support file");
    let mut report = String::new();
    let _ = writeln!(
        report,
        "chai {} · {} · {}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );

    for section in ["status", "doctor"] {
        let _ = writeln!(report, "== chai {section} ==");
        match capture(&[section, "--plain"]) {
            Ok(text) => {
                let _ = writeln!(report, "{text}");
            }
            Err(error) => {
                let _ = writeln!(report, "failed: {error}\n");
            }
        }
    }

    let _ = writeln!(report, "== environment ==");
    for key in ["HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY", "CLOUD_CODE_URL"] {
        let _ = writeln!(report, "{key}={}", describe(key));
    }
    let status = service::status();
    let _ = writeln!(
        report,
        "service: installed={} active={}\n",
        status.installed, status.active
    );

    let matrix = crate::config::data_dir().join("matrix.tsv");
    if let Ok(text) = std::fs::read_to_string(&matrix) {
        let _ = writeln!(report, "== protocol matrix ==");
        for line in text.lines().take(200) {
            let _ = writeln!(report, "{line}");
        }
        let _ = writeln!(report);
    }

    let _ = writeln!(report, "== log tail ==");
    let log = service::log_path();
    match std::fs::read_to_string(&log) {
        Ok(text) => {
            let lines: Vec<&str> = text.lines().collect();
            let start = lines.len().saturating_sub(LOG_TAIL);
            for line in &lines[start..] {
                let _ = writeln!(report, "{line}");
            }
        }
        Err(error) => {
            let _ = writeln!(report, "cannot read {}: {error}", log.display());
        }
    }

    let path = destination();
    match std::fs::write(&path, report) {
        Ok(()) => {
            style.ok("written", &path.display().to_string());
            style.hint("attach this file to an issue; it has no tokens or messages");
            ExitCode::SUCCESS
        }
        Err(error) => {
            style.err("write", &error.to_string());
            ExitCode::from(1)
        }
    }
}

/// Prints proxy variables without exposing any credentials they may hold.
fn describe(key: &str) -> String {
    match std::env::var(key) {
        Err(_) => "unset".to_owned(),
        Ok(value) if key == "CLOUD_CODE_URL" && !value.contains('@') => value,
        Ok(value) => format!("set ({} chars)", value.len()),
    }
}

fn destination() -> PathBuf {
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("chai-support.txt")
}

fn capture(args: &[&str]) -> Result<String, String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("cannot find the current executable: {error}"))?;
    let output = Command::new(executable)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned())
}
