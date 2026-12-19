//! Relay discovery and per-surface checks used by chai relay scan|check.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

use crate::cli::Args;
use crate::config::Config;
use crate::egress::RelayCheck;
use crate::ui::Style;

use super::parse_relay;

/// Address to the provider that supplied it and the groups it served.
type Coverage = BTreeMap<String, (&'static str, Vec<&'static str>)>;

/// Merges scan results per address; one provider can serve several surfaces.
fn coverage(found: &[crate::smartdns::ScanResult]) -> Coverage {
    let mut by_address: Coverage = BTreeMap::new();
    for result in found {
        by_address
            .entry(result.address.to_string())
            .or_insert_with(|| (result.provider, Vec::new()))
            .1
            .push(result.group);
    }
    for (_, groups) in by_address.values_mut() {
        groups.sort_unstable();
        groups.dedup();
    }
    by_address
}

/// Asks Smart DNS providers now, verifies every answer and prints the result.
pub(super) fn scan(style: &Style, config: &Config, args: &Args) -> ExitCode {
    if !args.json {
        style.banner("relay scan");
    }
    let found = crate::smartdns::scan(config, config.timeout);
    if found.is_empty() {
        if args.json {
            println!("{{\"relays\":[]}}");
        } else {
            style.warn(
                "relay",
                "no provider relay answered; `relay =` remains the fallback",
            );
        }
        return ExitCode::from(1);
    }
    let coverage = coverage(&found);
    if args.json {
        println!("{}", coverage_json(&coverage));
    } else {
        let owned: Vec<(char, String, String)> = coverage
            .iter()
            .map(|(address, (provider, groups))| {
                (
                    'o',
                    address.clone(),
                    format!("{provider} · {}", groups.join(", ")),
                )
            })
            .collect();
        let rows: Vec<(char, &str, &str)> = owned
            .iter()
            .map(|(kind, address, detail)| (*kind, address.as_str(), detail.as_str()))
            .collect();
        style.rows(crate::ui::LABEL, &rows);
        let best = coverage.keys().cloned().collect::<Vec<_>>().join(", ");
        style.hint(&format!("relay = {best}"));
        style.hint("or save the list and point `relay_list =` at it");
    }
    if let Some(path) = args.write.as_deref() {
        match write_list(Path::new(path), &coverage) {
            Ok(()) => {
                if !args.json {
                    style.ok("written", path);
                }
            }
            Err(error) => {
                if args.json {
                    eprintln!("chai relay scan: {error}");
                } else {
                    style.err("write", &error);
                }
                return ExitCode::from(1);
            }
        }
    }
    ExitCode::SUCCESS
}

/// One address and the probe result for every group.
type GroupProbes = Vec<(&'static str, RelayCheck)>;
/// Address plus its per-group probes.
type Report<'a> = Vec<(&'a str, GroupProbes)>;

/// Tests addresses found anywhere against every routed surface.
pub(super) fn check(style: &Style, config: &Config, args: &Args) -> ExitCode {
    let addresses: Vec<String> = args
        .passthrough
        .iter()
        .filter_map(|value| parse_relay(value))
        .take(MAX_CHECK)
        .collect();
    if addresses.is_empty() {
        if args.json {
            println!("{{\"relays\":[]}}");
        } else {
            style.err("relay", "no public IPv4 address to check");
            style.hint("chai relay check 45.91.138.24 91.218.247.249");
        }
        return ExitCode::from(2);
    }
    if !args.json {
        style.banner("relay check");
    }
    let timeout = config.timeout.min(8);
    let report: Report<'_> = addresses
        .iter()
        .map(|address| (address.as_str(), probe_groups(address, timeout)))
        .collect();

    if args.json {
        println!("{}", check_json(&report));
    } else {
        for (address, probes) in &report {
            style.title(address, "");
            let owned: Vec<(char, String, String)> = probes
                .iter()
                .map(|(group, result)| {
                    (
                        if result.ok { 'o' } else { '!' },
                        (*group).to_owned(),
                        probe_detail(result),
                    )
                })
                .collect();
            let rows: Vec<(char, &str, &str)> = owned
                .iter()
                .map(|(kind, group, detail)| (*kind, group.as_str(), detail.as_str()))
                .collect();
            style.rows(crate::ui::LABEL, &rows);
        }
    }

    let working: Vec<&str> = report
        .iter()
        .filter(|(_, probes)| probes.iter().any(|(_, result)| result.ok))
        .map(|(address, _)| *address)
        .collect();
    if working.is_empty() {
        if !args.json {
            style.warn("relay", "none of these addresses passed a TLS check");
        }
        ExitCode::from(1)
    } else {
        if !args.json {
            style.hint(&format!("relay = {}", working.join(", ")));
        }
        ExitCode::SUCCESS
    }
}

/// Maximum candidate addresses accepted by `relay check`.
const MAX_CHECK: usize = 16;

/// Probes one address on every group anchor; the six checks run in parallel.
pub(super) fn probe_groups(address: &str, timeout: u64) -> GroupProbes {
    let found: std::sync::Mutex<BTreeMap<&'static str, RelayCheck>> =
        std::sync::Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for group in crate::web::GROUPS {
            let found = &found;
            scope.spawn(move || {
                let result = crate::egress::probe(address, group.anchor, timeout);
                if let Ok(mut all) = found.lock() {
                    all.insert(group.name, result);
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap_or_default();
    crate::web::GROUPS
        .iter()
        .filter_map(|group| found.remove(group.name).map(|result| (group.name, result)))
        .collect()
}

pub(super) fn probe_detail(result: &RelayCheck) -> String {
    if result.ok {
        format!("HTTP {} · {} ms", result.code, result.latency_ms)
    } else if let Some(error) = &result.error {
        error.clone()
    } else {
        format!("no response · {} ms", result.latency_ms)
    }
}

fn coverage_json(coverage: &Coverage) -> String {
    let mut out = String::from("{\"relays\":[");
    for (index, (address, (provider, groups))) in coverage.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let groups = groups
            .iter()
            .map(|group| format!("\"{}\"", json(group)))
            .collect::<Vec<_>>()
            .join(",");
        let _ = write!(
            out,
            "{{\"address\":\"{}\",\"provider\":\"{}\",\"groups\":[{}]}}",
            json(address),
            json(provider),
            groups
        );
    }
    out.push_str("]}");
    out
}

fn check_json(report: &Report<'_>) -> String {
    let mut out = String::from("{\"relays\":[");
    for (index, (address, probes)) in report.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"address\":\"{}\",\"groups\":[", json(address));
        for (position, (group, result)) in probes.iter().enumerate() {
            if position > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"name\":\"{}\",\"ok\":{},\"code\":{},\"ms\":{}}}",
                json(group),
                result.ok,
                result.code,
                result.latency_ms
            );
        }
        out.push_str("]}");
    }
    out.push_str("]}");
    out
}

fn json(text: &str) -> String {
    crate::checks::json_escape(text)
}

/// Saves a `relay_list` file: public IPv4 addresses, comments explain the source.
fn write_list(path: &Path, coverage: &Coverage) -> Result<(), String> {
    let mut text = String::from("# chai relay list\n");
    text.push_str("# Generated by `chai relay scan --write`; providers rotate these addresses.\n");
    for (address, (provider, groups)) in coverage {
        let _ = writeln!(text, "# {provider}: {}", groups.join(", "));
        text.push_str(address);
        text.push('\n');
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        crate::config::private_dir(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, text)
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!("cannot replace {}: {error}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn sample() -> Vec<crate::smartdns::ScanResult> {
        vec![
            crate::smartdns::ScanResult {
                group: "Gemini",
                provider: "Pereval (US)",
                address: Ipv4Addr::new(45, 91, 138, 24),
            },
            crate::smartdns::ScanResult {
                group: "ChatGPT",
                provider: "Pereval (US)",
                address: Ipv4Addr::new(45, 91, 138, 24),
            },
            crate::smartdns::ScanResult {
                group: "Accounts",
                provider: "cached answer",
                address: Ipv4Addr::new(91, 218, 247, 249),
            },
        ]
    }

    #[test]
    fn coverage_merges_groups_per_address() {
        let coverage = coverage(&sample());
        assert_eq!(coverage.len(), 2);
        let (provider, groups) = &coverage["45.91.138.24"];
        assert_eq!(*provider, "Pereval (US)");
        assert_eq!(groups, &vec!["ChatGPT", "Gemini"]);
        assert_eq!(coverage["91.218.247.249"].0, "cached answer");
    }

    #[test]
    fn writes_a_relay_list_file() {
        let coverage = coverage(&sample());
        let path = std::env::temp_dir().join(format!("chai-relays-{}.txt", std::process::id()));
        write_list(&path, &coverage).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.contains("# chai relay list"));
        assert!(text.contains("# Pereval (US): ChatGPT, Gemini"));
        assert_eq!(
            text.lines().filter_map(parse_relay).collect::<Vec<_>>(),
            vec!["45.91.138.24".to_owned(), "91.218.247.249".to_owned()]
        );
    }

    #[test]
    fn check_json_lists_every_group() {
        let report = vec![(
            "45.91.138.24",
            vec![(
                "Gemini",
                RelayCheck {
                    ip: "45.91.138.24".to_owned(),
                    code: 200,
                    latency_ms: 12,
                    ok: true,
                    throttled: false,
                    unsupported: false,
                    refusal: crate::egress::Refusal::None,
                    error: None,
                },
            )],
        )];
        let json = check_json(&report);
        assert!(json.contains("\"address\":\"45.91.138.24\""));
        assert!(json.contains("\"name\":\"Gemini\""));
        assert!(json.contains("\"ok\":true"));
        assert!(json.contains("\"code\":200"));
    }

    #[test]
    fn coverage_json_is_machine_readable() {
        let coverage = coverage(&sample());
        let json = coverage_json(&coverage);
        assert!(json.starts_with("{\"relays\":["));
        assert!(json.contains("\"address\":\"45.91.138.24\""));
        assert!(json.contains("\"groups\":[\"ChatGPT\",\"Gemini\"]"));
        assert!(json.ends_with("]}"));
    }
}
