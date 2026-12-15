//! Google's "unusual traffic" check for a relay address.
//!
//! A relay can pass every TLS probe and still be told to solve a captcha for
//! Gemini. A browser request for `gemini.google.com/` is answered with a
//! redirect to `/sorry/` when Google blocks the address, and with `200` when
//! it does not. The check uses the same curl plumbing as the relay probes.

use std::process::Command;

use crate::checks::Check;
use crate::config::Config;
use crate::ui::Style;

#[cfg(unix)]
const DEV_NULL: &str = "/dev/null";
#[cfg(windows)]
const DEV_NULL: &str = "NUL";

/// A browser user agent, so Google answers the way it answers a browser.
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

/// What Google answered through one relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Health {
    Ok,
    Blocked,
    Unknown,
}

/// Probes `gemini.google.com` through one relay address.
pub(crate) fn health(address: &str, timeout_secs: u64) -> Health {
    let resolve = format!("gemini.google.com:443:{address}");
    let timeout = timeout_secs.to_string();
    let output = Command::new("curl")
        .args([
            "-sS",
            "-o",
            DEV_NULL,
            "-w",
            "%{http_code} %{redirect_url}",
            "--max-time",
            timeout.as_str(),
            "--noproxy",
            "*",
            "-A",
            USER_AGENT,
            "--resolve",
            resolve.as_str(),
            "https://gemini.google.com/",
        ])
        .output();
    match output {
        Ok(output) if output.status.success() => verdict(&String::from_utf8_lossy(&output.stdout)),
        _ => Health::Unknown,
    }
}

/// Reads the curl status line and decides whether Google blocked the address.
fn verdict(line: &str) -> Health {
    let mut parts = line.split_whitespace();
    let Some(code) = parts.next().and_then(|code| code.parse::<u16>().ok()) else {
        return Health::Unknown;
    };
    let redirect = parts.next().unwrap_or_default().to_ascii_lowercase();
    if code == 429
        || (code / 100 == 3
            && (redirect.contains("/sorry") || crate::egress::is_region_redirect(&redirect)))
    {
        Health::Blocked
    } else if code / 100 == 2 || code / 100 == 3 {
        Health::Ok
    } else {
        Health::Unknown
    }
}

/// `chai check --google`: one row per relay.
pub(crate) fn run(style: &Style, config: &Config) -> std::process::ExitCode {
    let relays = crate::relaylist::merged(config);
    if relays.is_empty() {
        style.err("relay", "no relay configured");
        return std::process::ExitCode::from(1);
    }
    style.banner("google check");
    let timeout = config.timeout.min(8);
    let mut failed = false;
    for relay in &relays {
        match health(relay, timeout) {
            Health::Ok => style.ok(
                "relay",
                &format!("{relay} - reaches Gemini (a browser challenge is not checked)"),
            ),
            Health::Blocked => {
                failed = true;
                style.warn(
                    "relay",
                    &format!("{relay} - Google answers with the captcha page"),
                );
            }
            Health::Unknown => style.info("relay", &format!("{relay} - no answer to the check")),
        }
    }
    if failed {
        std::process::ExitCode::from(1)
    } else {
        std::process::ExitCode::SUCCESS
    }
}

/// One `doctor` row: a blocked relay is a real failure for Gemini.
pub(crate) fn doctor_check(config: &Config) -> Option<Check> {
    let relays = crate::relaylist::merged(config);
    if relays.is_empty() {
        return None;
    }
    let timeout = config.timeout.min(8);
    let mut blocked = Vec::new();
    let mut answered = false;
    for relay in &relays {
        match health(relay, timeout) {
            Health::Blocked => blocked.push(relay.clone()),
            Health::Ok => answered = true,
            Health::Unknown => {}
        }
    }
    if !blocked.is_empty() {
        return Some(Check {
            name: "google".to_owned(),
            ok: false,
            detail: format!(
                "{} is sent to the captcha page; Gemini will not load until the relay egress changes",
                blocked.join(", ")
            ),
        });
    }
    answered.then(|| Check {
        name: "google".to_owned(),
        ok: true,
        detail: "the relay reaches Gemini; a browser challenge is not checked".to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_curl_status_line() {
        assert_eq!(verdict("200 "), Health::Ok);
        assert_eq!(verdict("204 "), Health::Ok);
        assert_eq!(
            verdict("302 https://www.google.com/sorry/index?continue=x"),
            Health::Blocked
        );
        assert_eq!(verdict("429 "), Health::Blocked);
        assert_eq!(
            verdict("302 https://www.google.com/search?q=x&location=unsupported"),
            Health::Blocked
        );
        assert_eq!(
            verdict("302 https://flow.google.com/unsupported-country"),
            Health::Blocked
        );
        assert_eq!(verdict("302 https://gemini.google.com/app"), Health::Ok);
        assert_eq!(verdict("500 "), Health::Unknown);
        assert_eq!(verdict(""), Health::Unknown);
    }
}
