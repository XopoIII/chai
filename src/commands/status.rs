//! Status screen shared by `chai status`, `chai service status` and the menu.
//!
//! The default view is short: what works now, the tools chai looked for and the
//! files it keeps. Full paths and secondary details appear with `--verbose`.

use std::fmt::Write as _;
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use crate::config::Config;
use crate::journal;
use crate::provider;
use crate::service;
use crate::ui::Style;
use crate::web;

const PROBE: Duration = Duration::from_millis(300);

/// One status row: mark, label and value.
type Row = (char, &'static str, String);

/// A titled group of rows.
type Section = (&'static str, Vec<Row>);

/// Probes the loopback proxy and returns its row.
fn proxy_row(config: &Config) -> (char, String) {
    let address = SocketAddr::from(([127, 0, 0, 1], config.proxy_port));
    if TcpStream::connect_timeout(&address, PROBE).is_ok() {
        ('o', format!("127.0.0.1:{}", config.proxy_port))
    } else {
        (
            '!',
            format!("not listening on 127.0.0.1:{}", config.proxy_port),
        )
    }
}

/// Shortens the home and data directories so paths fit beside their label.
fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    #[cfg(windows)]
    for (variable, prefix) in [("APPDATA", "%APPDATA%"), ("ProgramData", "%ProgramData%")] {
        if let Some(value) = std::env::var_os(variable) {
            let value = value.to_string_lossy();
            if let Some(rest) = text.strip_prefix(value.as_ref()) {
                return format!("{prefix}{rest}");
            }
        }
    }
    let home = crate::config::home().display().to_string();
    if let Some(rest) = text.strip_prefix(&home) {
        return format!("~{rest}");
    }
    text
}

/// Draws the status screen and returns the service state for the caller.
///
/// `json` prints the same rows as a machine-readable object and skips the hint:
/// that is what scripts and remote checks consume, and it keeps the human screen
/// unchanged.
pub(crate) fn show(style: &Style, verbose: bool, json: bool) -> service::Status {
    let user = Config::load();
    let state = service::status();
    let system = std::fs::read_to_string(crate::config::system_config_path())
        .ok()
        .map(|text| Config::parse(&text));
    // The service reads the system copy; before installation the user copy is
    // the only one that exists.
    let active = if state.installed {
        system.as_ref().unwrap_or(&user)
    } else {
        &user
    };
    let newest = crate::commands::update::available();
    let sections = [
        ("NOW", now_rows(active, state, newest.as_deref())),
        ("TOOLS", tool_rows(active, verbose)),
        (
            "FILES",
            file_rows(state.installed, &user, system.as_ref(), verbose),
        ),
    ];

    if json {
        print_json(&sections, state);
        return state;
    }
    let (kind, detail) = match (state.installed, state.active) {
        (true, true) => (
            'o',
            format!("running \u{b7} proxy 127.0.0.1:{}", active.proxy_port),
        ),
        (true, false) => ('!', "installed \u{b7} not serving".to_owned()),
        (false, _) => ('i', "not installed".to_owned()),
    };
    style.heading(kind, &detail);
    print_rows(style, &sections);
    if let Some(action) = next_action(state) {
        style.blank();
        style.hint(action);
    }
    state
}

/// Prints the same rows as JSON: one object, no colour, no hints.
fn print_json(sections: &[Section], state: service::Status) {
    let mut out = String::from("{\"schema\":1,\"chai\":\"");
    out.push_str(env!("CARGO_PKG_VERSION"));
    out.push_str("\",\"service\":{\"installed\":");
    out.push_str(if state.installed { "true" } else { "false" });
    out.push_str(",\"active\":");
    out.push_str(if state.active { "true" } else { "false" });
    out.push_str("},\"rows\":[");
    let mut first = true;
    for (section, rows) in sections {
        for (mark, name, detail) in rows {
            if !first {
                out.push(',');
            }
            first = false;
            let level = match mark {
                'o' => "ok",
                '!' => "warn",
                _ => "info",
            };
            let _ = write!(
                out,
                "{{\"section\":\"{}\",\"level\":\"{level}\",\"name\":\"{}\",\"detail\":\"{}\"}}",
                crate::checks::json_escape(section),
                crate::checks::json_escape(name),
                crate::checks::json_escape(detail)
            );
        }
    }
    out.push_str("]}");
    println!("{out}");
}

fn now_rows(config: &Config, state: service::Status, newest: Option<&str>) -> Vec<Row> {
    let mut rows = Vec::new();
    rows.push((
        match (state.installed, state.active) {
            (true, true) => 'o',
            (true, false) => '!',
            (false, _) => 'i',
        },
        "service",
        match (state.installed, state.active) {
            (true, true) => "running · starts at boot".to_owned(),
            (true, false) => "installed · not serving".to_owned(),
            (false, _) => "not installed".to_owned(),
        },
    ));
    if state.installed {
        let (kind, detail) = proxy_row(config);
        rows.push((kind, "proxy", detail));
    }
    let applied = web::applied_count();
    rows.push(if applied > 0 {
        (
            'o',
            "browser",
            format!("{} routed", crate::ui::domains(applied)),
        )
    } else {
        ('i', "browser", "no rules yet".to_owned())
    });
    rows.push(match crate::modelstamp::last() {
        Some((seconds, models)) => (
            'o',
            "model",
            format!("answered {} ago · {models} models", crate::ui::age(seconds)),
        ),
        None => (
            'i',
            "model",
            "no successful request yet; run `chai check`".to_owned(),
        ),
    });
    if state.installed
        && let Some(seconds) = crate::planner::held_for(&crate::config::system_data_dir())
    {
        rows.push((
            '!',
            "uplink",
            format!(
                "down · holding the last good rules for {}",
                crate::ui::age(seconds)
            ),
        ));
    }
    if state.installed {
        rows.push((
            'i',
            "updates",
            if config.auto_update {
                "daily".to_owned()
            } else {
                "manual · chai update".to_owned()
            },
        ));
    }
    if let Some(version) = newest {
        rows.push(('!', "update", format!("v{version} available · chai update")));
    }
    rows
}

/// A short human age for the hold row.
fn tool_rows(config: &Config, verbose: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    match provider::detect_agy() {
        Ok(agy) => {
            let installs = provider::installed().len();
            rows.push((
                'o',
                "agy",
                if verbose {
                    format!(
                        "v{} · {:.0} MB · {}",
                        agy.version,
                        agy.size as f64 / 1_000_000.0,
                        agy.path.display()
                    )
                } else if installs > 1 {
                    format!(
                        "v{} · {:.0} MB · {installs} installs",
                        agy.version,
                        agy.size as f64 / 1_000_000.0
                    )
                } else {
                    format!("v{} · {:.0} MB", agy.version, agy.size as f64 / 1_000_000.0)
                },
            ));
        }
        Err(error) => rows.push(('!', "agy", error)),
    }
    rows.push(relay_row(config));
    rows
}

fn file_rows(
    installed: bool,
    user: &Config,
    system: Option<&Config>,
    verbose: bool,
) -> Vec<(char, &'static str, String)> {
    let mut rows = Vec::new();
    if verbose {
        let uses_system = installed && system.is_some();
        let drift = uses_system && system.is_some_and(|system| !user.same_settings(system));
        let path = if uses_system {
            crate::config::system_config_path()
        } else {
            crate::config::config_path()
        };
        let detail = if drift {
            format!("{} (user copy differs)", display_path(&path))
        } else {
            display_path(&path)
        };
        rows.push(('i', "config", detail));
    }
    rows.push(if journal::is_dirty() {
        (
            '!',
            "journal",
            "unfinished changes · chai revert".to_owned(),
        )
    } else {
        ('i', "journal", "clean".to_owned())
    });
    rows
}

/// Prints sections with one shared label column across all of them.
fn print_rows(style: &Style, sections: &[Section]) {
    let width = sections
        .iter()
        .flat_map(|(_, rows)| rows.iter())
        .map(|(_, label, _)| crate::term::width(label))
        .max()
        .unwrap_or(0)
        .max(crate::ui::LABEL);
    for (index, (title, rows)) in sections.iter().enumerate() {
        if index > 0 {
            style.blank();
        }
        style.section(title);
        let borrowed: Vec<(char, &str, &str)> = rows
            .iter()
            .map(|(kind, label, value)| (*kind, *label, value.as_str()))
            .collect();
        style.rows(width, &borrowed);
    }
}

/// The one thing worth doing next, when something is off.
fn next_action(state: service::Status) -> Option<&'static str> {
    if !state.installed {
        return Some("chai install");
    }
    if !state.active {
        return Some("chai service restart");
    }
    if journal::is_dirty() {
        return Some("chai revert");
    }
    None
}

/// Explains how many relays the service can use and how to add a fallback.
fn relay_row(config: &Config) -> (char, &'static str, String) {
    let relays = crate::relaylist::merged(config);
    let aside = crate::quarantine::aside();
    let live = relays
        .iter()
        .filter(|relay| !aside.iter().any(|(set_aside, _, _)| set_aside == *relay))
        .count();
    if live < relays.len() {
        return (
            '!',
            "relay",
            format!(
                "{live} of {} relays usable · {} set aside after a region rejection; \
                 `chai relay clear` retries them",
                relays.len(),
                relays.len() - live
            ),
        );
    }
    let detail = if relays.is_empty() {
        "smart dns discovers a relay; add `relay =` to pin your own".to_owned()
    } else if relays.len() > 1 {
        format!(
            "{} relays · failover by latency · {}",
            relays.len(),
            relays.join(", ")
        )
    } else {
        format!(
            "{} · add more with `relay =` for failover",
            relays.join(", ")
        )
    };
    ('i', "relay", detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_legacy_user_config_difference_is_not_a_status_warning() {
        let user = Config::parse("relay = 1.1.1.1\n");
        let system = Config::parse("relay = 2.2.2.2\nwsl_token = 0123456789abcdef\n");
        let rows = file_rows(true, &user, Some(&system), false);
        assert!(rows.iter().all(|(_, label, _)| *label != "config"));
        assert!(rows.iter().all(|(mark, _, _)| *mark != '!'));
    }

    #[test]
    fn verbose_shows_the_effective_config_path() {
        let user = Config::parse("relay = 1.1.1.1\n");
        let system = Config::parse("relay = 2.2.2.2\n");
        let rows = file_rows(true, &user, Some(&system), true);
        let (mark, label, detail) = rows
            .iter()
            .find(|(_, label, _)| *label == "config")
            .expect("config row");
        assert_eq!(*mark, 'i');
        assert_eq!(*label, "config");
        assert!(detail.contains("user copy differs"));
    }
}
