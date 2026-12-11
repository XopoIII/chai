//! A doctor row with a stable code, the zone it belongs to and one advice line.
//!
//! The code is the contract. A human sentence may be rewritten between releases
//! and an address appears in a name, so neither is safe to branch on. `code` and
//! `zone` are stable, which is what makes `chai doctor --from report.json` able
//! to replay somebody else's report on this machine without touching the network.

use std::fmt::Write as _;

use crate::checks::{Check, json_escape};
use crate::ui::Style;

/// Which part of the machine a row describes.
///
/// The zone decides who can fix it, the same way the error index sorts client
/// messages: a network row is chai's, an account row is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Zone {
    Network,
    Environment,
    Service,
    Client,
    Account,
    Setup,
    Unknown,
}

impl Zone {
    /// The word used in JSON and in the summary line.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Environment => "environment",
            Self::Service => "service",
            Self::Client => "client",
            Self::Account => "account",
            Self::Setup => "setup",
            Self::Unknown => "unknown",
        }
    }
}

/// One row of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) name: String,
    pub(crate) code: String,
    pub(crate) zone: Zone,
    pub(crate) severity: &'static str,
    pub(crate) ok: bool,
    pub(crate) detail: String,
    pub(crate) advice: &'static str,
}

/// How serious a failed row is.
///
/// `critical` is reserved for the rows that make every later check meaningless:
/// a dead proxy, a stopped service or a tunnel that owns DNS.
fn severity(code: &str, ok: bool) -> &'static str {
    if ok {
        return "ok";
    }
    match code {
        "service" | "proxy" | "fake_ip_tun" => "critical",
        _ => "warning",
    }
}

/// The stable code, zone and advice for a row name.
///
/// Prefix matching keeps this independent of the address or count embedded in
/// the name; an unknown row still becomes a row.
fn classify(name: &str) -> (&'static str, Zone, &'static str) {
    match name {
        "relay region" => (
            "relay_region_refused",
            Zone::Network,
            "remove the address from `relay =`",
        ),
        "uplink" => (
            "uplink",
            Zone::Network,
            "no resolver answers; check the network first",
        ),
        "set aside" => (
            "relay_set_aside",
            Zone::Network,
            "`chai relay clear` tries the addresses again",
        ),
        "local dns" => (
            "dns_rules",
            Zone::Environment,
            "run `chai web` again and free port 53 if another process owns it",
        ),
        "fake-ip tun" => (
            "fake_ip_tun",
            Zone::Environment,
            "exclude 198.18.0.0/15 from the tunnel's fake-ip pool, or pause the tunnel",
        ),
        "proxy env" => (
            "proxy_env",
            Zone::Environment,
            "the shell exports a proxy that is not running; start it or remove the variable",
        ),
        "resolver rules" => (
            "resolver_rules",
            Zone::Environment,
            "another tool owns these rules; `chai install` offers to clean them",
        ),
        "hosts" => (
            "hosts_pins",
            Zone::Environment,
            "`chai doctor --fix` comments the pins out after a yes",
        ),
        "other tools" => (
            "foreign_tools",
            Zone::Environment,
            "check what the other tool left behind; `chai doctor --fix` cleans chai's part",
        ),
        "journal" => (
            "unfinished_change",
            Zone::Setup,
            "`chai revert` restores the files the unfinished change touched",
        ),
        "service" => (
            "service",
            Zone::Service,
            "`chai service restart`, or `chai install` when the unit is missing",
        ),
        "proxy" => (
            "proxy",
            Zone::Service,
            "the loopback port is taken; change `proxy_port` and run `chai install`",
        ),
        "curl" => (
            "setup",
            Zone::Setup,
            "install curl: relay and model checks need it",
        ),
        "config" => ("setup", Zone::Setup, "`chai install` writes it"),
        "CLOUD_CODE_URL" => (
            "setup",
            Zone::Setup,
            "an endpoint named here overrides the config; unset it to use the file",
        ),
        "agy" | "agy installs" => (
            "client_build",
            Zone::Client,
            "install the CLI, or fix `PATH` so chai finds the build you run",
        ),
        "patch" | "ide patch" => (
            "client_patch",
            Zone::Client,
            "`chai patch apply` patches every copy it finds",
        ),
        "model" => (
            "model_access",
            Zone::Account,
            "`chai check` makes one real request and names the class",
        ),
        _ if name.starts_with("relay ") => (
            "relay_probe",
            Zone::Network,
            "`chai relay update` refreshes the list; `chai relay add` pins an address",
        ),
        _ if name.starts_with("browser") => (
            "browser",
            Zone::Environment,
            "`chai web` writes the rules the browser needs",
        ),
        _ => ("other", Zone::Unknown, ""),
    }
}

/// Turns raw checks into rows.
pub(crate) fn rows(checks: &[Check]) -> Vec<Row> {
    checks
        .iter()
        .map(|check| {
            let (code, zone, advice) = classify(&check.name);
            Row {
                name: check.name.clone(),
                code: code.to_owned(),
                zone,
                severity: severity(code, check.ok),
                ok: check.ok,
                detail: check.detail.clone(),
                advice,
            }
        })
        .collect()
}

/// Keeps the code read from a file, and the classified one when the file has none.
fn adopt_code(name: &str, code: Option<String>) -> String {
    code.unwrap_or_else(|| classify(name).0.to_owned())
}

/// Which zones have a failed row, in report order and without repeats.
pub(crate) fn failing_zones(rows: &[Row]) -> Vec<&'static str> {
    let mut zones: Vec<&'static str> = Vec::new();
    for row in rows.iter().filter(|row| !row.ok) {
        let zone = row.zone.as_str();
        if !zones.contains(&zone) {
            zones.push(zone);
        }
    }
    zones
}

/// The advice of the first failed row, which is the closest one to the root.
pub(crate) fn first_advice(rows: &[Row]) -> Option<&'static str> {
    rows.iter()
        .find(|row| !row.ok && !row.advice.is_empty())
        .map(|row| row.advice)
}

/// Renders rows the way the screen always has: one label, one sentence.
pub(crate) fn render_text(style: &Style, rows: &[Row]) {
    for row in rows {
        if row.ok {
            style.ok(&row.name, &row.detail);
        } else {
            style.err(&row.name, &row.detail);
        }
    }
}

/// Renders rows as one JSON document.
pub(crate) fn to_json(rows: &[Row]) -> String {
    let mut out = String::from("{\"schema\":1,\"checks\":[");
    for (position, row) in rows.iter().enumerate() {
        if position > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"name\":\"{}\",\"code\":\"{}\",\"zone\":\"{}\",\"severity\":\"{}\",\"ok\":{},\
             \"detail\":\"{}\"",
            json_escape(&row.name),
            json_escape(&row.code),
            row.zone.as_str(),
            row.severity,
            row.ok,
            json_escape(&row.detail)
        );
        // The remedy belongs to a failure; an `ok` row has nothing to do.
        if !row.ok {
            let _ = write!(out, ",\"advice\":\"{}\"", json_escape(row.advice));
        }
        out.push('}');
    }
    out.push_str("]}");
    out
}

/// Reads a report written by [`to_json`].
///
/// This is not a JSON parser: it understands exactly the document above, which
/// is flat, string-and-bool only, and was produced by this program. Anything
/// else is refused with a sentence instead of being half-read.
pub(crate) fn parse(text: &str) -> Result<Vec<Row>, String> {
    let bytes = text.as_bytes();
    let mut index = text
        .find("\"checks\":")
        .ok_or_else(|| "the file has no `checks` array; run `chai doctor --json`".to_owned())?
        + "\"checks\":".len();
    index = skip_space(bytes, index);
    if bytes.get(index) != Some(&b'[') {
        return Err("`checks` is not an array".to_owned());
    }
    index += 1;
    let mut rows = Vec::new();
    loop {
        index = skip_space(bytes, index);
        match bytes.get(index) {
            Some(b']') => break,
            Some(b',') => {
                index += 1;
                continue;
            }
            Some(b'{') => {}
            Some(_) => return Err("a row is not an object".to_owned()),
            None => return Err("the file ends inside the `checks` array".to_owned()),
        }
        let end = object_end(bytes, index)?;
        rows.push(parse_row(&text[index..end])?);
        index = end;
    }
    if rows.is_empty() {
        return Err("the report has no rows".to_owned());
    }
    Ok(rows)
}

/// The byte position of `"<key>"` in a flat object.
fn key_position(text: &str, key: &str) -> Option<usize> {
    text.find(&format!("\"{key}\""))
}

/// Walks past whitespace.
fn skip_space(bytes: &[u8], mut index: usize) -> usize {
    while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
        index += 1;
    }
    index
}

/// The index just past the `}` that closes the object starting at `start`.
fn object_end(bytes: &[u8], start: usize) -> Result<usize, String> {
    let mut depth = 0usize;
    let mut index = start;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'"' {
            index = string_end(bytes, index)?;
            continue;
        }
        if byte == b'{' {
            depth += 1;
        } else if byte == b'}' {
            depth -= 1;
            if depth == 0 {
                return Ok(index + 1);
            }
        }
        index += 1;
    }
    Err("a row is not closed".to_owned())
}

/// The index just past the closing quote of a string starting at `start`.
fn string_end(bytes: &[u8], start: usize) -> Result<usize, String> {
    let mut index = start + 1;
    while let Some(&byte) = bytes.get(index) {
        match byte {
            b'\\' => index += 2,
            b'"' => return Ok(index + 1),
            _ => index += 1,
        }
    }
    Err("a string is not closed".to_owned())
}

/// One row from one object.
fn parse_row(object: &str) -> Result<Row, String> {
    let name = string_field(object, "name").ok_or_else(|| {
        "a row has no `name`; the report is not from `chai doctor --json`".to_owned()
    })?;
    let ok = bool_field(object, "ok").unwrap_or(true);
    let code = adopt_code(&name, string_field(object, "code"));
    let (_, zone, advice) = classify(&name);
    Ok(Row {
        severity: severity(&code, ok),
        name,
        code,
        zone,
        ok,
        detail: string_field(object, "detail").unwrap_or_default(),
        advice,
    })
}

/// A string value for `key` in a flat object, with the escapes this writer emits.
fn string_field(object: &str, key: &str) -> Option<String> {
    let bytes = object.as_bytes();
    let mut index = skip_space(bytes, key_position(object, key)? + key.len() + 2);
    if bytes.get(index) != Some(&b':') {
        return None;
    }
    index = skip_space(bytes, index + 1);
    if bytes.get(index) != Some(&b'"') {
        return None;
    }
    let end = string_end(bytes, index).ok()?;
    object.get(index + 1..end - 1).map(unescape)
}

/// A bool value for `key`, or `None` when it is missing or not a bool.
fn bool_field(object: &str, key: &str) -> Option<bool> {
    let bytes = object.as_bytes();
    let mut index = skip_space(bytes, key_position(object, key)? + key.len() + 2);
    if bytes.get(index) != Some(&b':') {
        return None;
    }
    index = skip_space(bytes, index + 1);
    let rest = object.get(index..)?;
    if rest.starts_with("true") {
        return Some(true);
    }
    if rest.starts_with("false") {
        return Some(false);
    }
    None
}

/// Reverses the escapes `json_escape` writes.
fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut characters = raw.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match characters.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let digits: String = characters.by_ref().take(4).collect();
                if let Ok(code) = u32::from_str_radix(&digits, 16)
                    && let Some(plain) = char::from_u32(code)
                {
                    out.push(plain);
                }
            }
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str, ok: bool, detail: &str) -> Check {
        Check {
            name: name.to_owned(),
            ok,
            detail: detail.to_owned(),
        }
    }

    #[test]
    fn a_relay_row_keeps_a_stable_code_whatever_the_address() {
        let rows = rows(&[check("relay 45.91.138.24", false, "no response")]);
        assert_eq!(rows[0].code, "relay_probe");
        assert_eq!(rows[0].zone, Zone::Network);
        assert_eq!(rows[0].severity, "warning");
    }

    #[test]
    fn a_dead_service_is_critical_and_a_model_row_is_an_account_row() {
        let rows = rows(&[
            check("service", false, "stopped"),
            check("model", false, "none"),
        ]);
        assert_eq!(rows[0].severity, "critical");
        assert_eq!(rows[1].zone, Zone::Account);
        assert_eq!(rows[1].severity, "warning");
    }

    #[test]
    fn a_report_round_trips_through_json() {
        let original = rows(&[
            check("relay 45.91.138.24", true, "TLS ok · HTTP 404 · 846 ms"),
            check("fake-ip tun", false, "the resolver answered 198.18.0.1"),
        ]);
        let parsed = parse(&to_json(&original)).expect("the report is valid");
        assert_eq!(parsed, original);
    }

    #[test]
    fn an_escaped_sentence_survives_the_round_trip() {
        let original = rows(&[check(
            "config",
            true,
            "a \"quoted\" path\twith a tab\\slash",
        )]);
        let parsed = parse(&to_json(&original)).expect("the report is valid");
        assert_eq!(parsed[0].detail, original[0].detail);
    }

    #[test]
    fn a_pretty_printed_report_is_read_too() {
        let text = "{\n  \"schema\": 1,\n  \"checks\": [\n    { \"name\": \"service\", \"ok\": true }\n  ]\n}\n";
        let parsed = parse(text).expect("the report is valid");
        assert_eq!(parsed[0].name, "service");
        assert_eq!(parsed[0].zone, Zone::Service);
    }

    #[test]
    fn a_file_that_is_not_a_report_is_refused() {
        assert!(parse("{\"schema\":1}").is_err());
        assert!(parse("not json at all").is_err());
        assert!(parse("{\"checks\":[]}").is_err());
        assert!(parse("{\"checks\":[{\"ok\":true}]}").is_err());
    }
}
