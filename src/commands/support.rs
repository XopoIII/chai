//! `chipai support`: collect a diagnostics file without secrets.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};

use crate::service;
use crate::ui::Style;

const LOG_TAIL: usize = 60;

/// Writes `chipai-support.txt` and prints its path.
pub(crate) fn run(style: &Style, args: &crate::cli::Args) -> ExitCode {
    if args.report {
        return report(style);
    }
    style.banner("support file");
    let mut report = String::new();
    let _ = writeln!(
        report,
        "chipai {} · {} · {}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );

    for section in ["status", "doctor"] {
        let _ = writeln!(report, "== chipai {section} ==");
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

    let counters = crate::relaystats::entries();
    if !counters.is_empty() {
        let _ = writeln!(report, "== relay counters ==");
        for (relay, ok, fail, last_ms) in counters {
            let _ = writeln!(report, "{relay}\tok={ok}\tfail={fail}\tlast_ms={last_ms}");
        }
        let _ = writeln!(report);
    }

    let aside = crate::quarantine::aside();
    if !aside.is_empty() {
        let _ = writeln!(report, "== set aside after a region rejection ==");
        for (relay, seconds, reason) in aside {
            let _ = writeln!(report, "{relay}\t{seconds}s left\t{reason}");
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

/// Writes a compact JSON report: the same facts, no logs and no prompts.
///
/// Meant for scripts and for pasting into a bug report without redaction work:
/// versions, service state, relay counters, set-aside addresses and the config
/// in effect. Nothing here goes to the network.
fn report(style: &Style) -> ExitCode {
    let config = crate::config::Config::load();
    let status = service::status();
    let aside = crate::quarantine::aside();
    let stats = crate::relaystats::entries();

    let mut relays: Vec<String> = config.relays.clone();
    for (relay, _, _, _) in &stats {
        if !relays.contains(relay) {
            relays.push(relay.clone());
        }
    }
    relays.sort();
    let mut relay_rows = Vec::new();
    for relay in &relays {
        let (ok, fail, last_ms) = stats
            .iter()
            .find(|(address, _, _, _)| address == relay)
            .map_or((0, 0, 0), |(_, ok, fail, last_ms)| (*ok, *fail, *last_ms));
        let set_aside = aside.iter().any(|(address, _, _)| address == relay);
        relay_rows.push(format!(
            "{{\"ip\":\"{}\",\"ok\":{ok},\"fail\":{fail},\"last_ms\":{last_ms},\"set_aside\":{set_aside}}}",
            crate::checks::json_escape(relay)
        ));
    }
    let mut quarantined = Vec::new();
    for (relay, seconds, reason) in &aside {
        quarantined.push(format!(
            "{{\"ip\":\"{}\",\"seconds_left\":{seconds},\"reason\":\"{}\"}}",
            crate::checks::json_escape(relay),
            crate::checks::json_escape(reason)
        ));
    }
    let model = crate::modelstamp::last().map_or_else(
        || "null".to_owned(),
        |(seconds_ago, models)| format!("{{\"seconds_ago\":{seconds_ago},\"models\":{models}}}"),
    );

    let text = format!(
        concat!(
            "{{\n",
            "  \"schema\": 1,\n",
            "  \"chipai\": \"{}\",\n",
            "  \"os\": \"{}\",\n",
            "  \"arch\": \"{}\",\n",
            "  \"service\": {{\"installed\":{},\"active\":{}}},\n",
            "  \"model\": {},\n",
            "  \"config\": {{\"relays\":[{}],\"hosts\":[{}],\"smart_dns\":{},\"proxy_port\":{}}},\n",
            "  \"relays\": [{}],\n",
            "  \"quarantine\": [{}],\n",
            "  \"environment\": {{\"https_proxy\":\"{}\",\"cloud_code_url\":\"{}\"}}\n",
            "}}\n"
        ),
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        status.installed,
        status.active,
        model,
        string_list(&config.relays),
        string_list(&config.hosts),
        config.smart_dns,
        config.proxy_port,
        relay_rows.join(","),
        quarantined.join(","),
        describe("HTTPS_PROXY"),
        describe("CLOUD_CODE_URL"),
    );

    let path = destination().with_extension("json");
    match std::fs::write(&path, text) {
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

/// Renders a string list for the JSON report.
fn string_list(items: &[String]) -> String {
    items
        .iter()
        .map(|item| format!("\"{}\"", crate::checks::json_escape(item)))
        .collect::<Vec<_>>()
        .join(",")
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
        .join("chipai-support.txt")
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
