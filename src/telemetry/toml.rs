//! Conservative edits for the flat telemetry switches in Codex `config.toml`.
//!
//! The project has no TOML crate, so this module only understands the shapes
//! Codex users write for these tables: a top-level `[table]` with `key = value`
//! lines, or dotted root keys such as `analytics.enabled = true`. Inline tables
//! and duplicate definitions are refused instead of rewritten, because a
//! half-edited configuration is worse than a clear refusal.

use std::fmt::Write as _;

/// One telemetry switch to enforce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Setting {
    pub(crate) table: &'static str,
    pub(crate) key: &'static str,
    /// TOML literal: `false` or `"none"`.
    pub(crate) value: &'static str,
}

/// A scalar found in the configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Scalar {
    Bool(bool),
    Str(String),
    Other(String),
}

impl Scalar {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::Str(value) => format!("\"{value}\""),
            Self::Other(value) => value.clone(),
        }
    }
}

#[derive(Debug)]
struct Header {
    name: String,
    array: bool,
}

fn split_ending(line: &str) -> (&str, &str) {
    if let Some(content) = line.strip_suffix("\r\n") {
        (content, "\r\n")
    } else if let Some(content) = line.strip_suffix('\n') {
        (content, "\n")
    } else if let Some(content) = line.strip_suffix('\r') {
        (content, "\r")
    } else {
        (line, "")
    }
}

fn leading_whitespace(line: &str) -> &str {
    let end = line
        .char_indices()
        .find(|(_, character)| !matches!(character, ' ' | '\t'))
        .map_or(line.len(), |(index, _)| index);
    &line[..end]
}

fn header(content: &str) -> Option<Header> {
    let trimmed = content.trim_start();
    if !trimmed.starts_with('[') {
        return None;
    }
    let array = trimmed.starts_with("[[");
    let open = if array { 2 } else { 1 };
    let close = if array { "]]" } else { "]" };
    let end = trimmed[open..].find(close)? + open;
    let after = trimmed[end + close.len()..].trim();
    if !after.is_empty() && !after.starts_with('#') {
        return None;
    }
    let raw = trimmed[open..end].trim();
    let name = raw
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .or_else(|| {
            raw.strip_prefix('\'')
                .and_then(|rest| rest.strip_suffix('\''))
        })
        .unwrap_or(raw)
        .trim()
        .to_owned();
    Some(Header { name, array })
}

/// Removes a trailing comment that is outside a quoted string.
fn strip_comment(value: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, character) in value.char_indices() {
        if let Some(active) = quote {
            if active == '"' && character == '\\' && !escaped {
                escaped = true;
                continue;
            }
            if character == active && !escaped {
                quote = None;
            }
            escaped = false;
            continue;
        }
        if character == '"' || character == '\'' {
            quote = Some(character);
        } else if character == '#' {
            return &value[..index];
        }
    }
    value
}

fn split_assignment(content: &str) -> Option<(&str, &str)> {
    let trimmed = content.trim_start();
    if trimmed.starts_with('[') || trimmed.starts_with('#') {
        return None;
    }
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, character) in trimmed.char_indices() {
        if let Some(active) = quote {
            if active == '"' && character == '\\' && !escaped {
                escaped = true;
                continue;
            }
            if character == active && !escaped {
                quote = None;
            }
            escaped = false;
            continue;
        }
        match character {
            '"' | '\'' => quote = Some(character),
            '=' => {
                let key = trimmed[..index].trim();
                let value = strip_comment(&trimmed[index + 1..]).trim();
                if key.is_empty() {
                    return None;
                }
                return Some((key, value));
            }
            _ => {}
        }
    }
    None
}

fn bare_key(key: &str) -> &str {
    key.trim()
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .or_else(|| {
            key.trim()
                .strip_prefix('\'')
                .and_then(|rest| rest.strip_suffix('\''))
        })
        .unwrap_or_else(|| key.trim())
}

/// Parses a TOML scalar as one of the simple values used here.
pub(crate) fn parse_scalar(raw: &str) -> Scalar {
    let raw = raw.trim();
    match raw {
        "true" => Scalar::Bool(true),
        "false" => Scalar::Bool(false),
        _ if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') => {
            Scalar::Str(raw[1..raw.len() - 1].to_owned())
        }
        _ if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') => {
            Scalar::Str(raw[1..raw.len() - 1].to_owned())
        }
        _ => Scalar::Other(raw.to_owned()),
    }
}

/// Reads a scalar from the top level, either as `[table]` or `table.key = ...`.
pub(crate) fn read(text: &str, table: &str, key: &str) -> Option<Scalar> {
    let mut current: Option<Option<String>> = None;
    for line in text.lines() {
        let content = split_ending(line).0;
        if let Some(found) = header(content) {
            current = Some((!found.array).then_some(found.name));
            continue;
        }
        let Some((name, value)) = split_assignment(content) else {
            continue;
        };
        match current.as_ref() {
            None => {
                if bare_key(name) == format!("{table}.{key}") {
                    return Some(parse_scalar(value));
                }
            }
            Some(Some(section)) if section == table && bare_key(name) == key => {
                return Some(parse_scalar(value));
            }
            _ => {}
        }
    }
    None
}

/// Applies every setting, leaving already matching values untouched.
pub(crate) fn apply(text: &str, settings: &[Setting]) -> Result<String, String> {
    validate_structure(text, settings)?;
    let mut output = text.to_owned();
    for setting in settings {
        let desired = parse_scalar(setting.value);
        if read(&output, setting.table, setting.key).as_ref() == Some(&desired) {
            continue;
        }
        output = set_one(&output, *setting)?;
    }
    for setting in settings {
        let found = read(&output, setting.table, setting.key);
        if found.as_ref() != Some(&parse_scalar(setting.value)) {
            return Err(format!(
                "editing {}.{} did not leave the expected value",
                setting.table, setting.key
            ));
        }
    }
    Ok(output)
}

/// Refuses shapes this editor cannot safely rewrite.
fn validate_structure(text: &str, settings: &[Setting]) -> Result<(), String> {
    let tables: Vec<&str> = settings.iter().map(|setting| setting.table).collect();
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    let mut section: Option<String> = None;
    for line in text.lines() {
        let content = split_ending(line).0;
        if let Some(found) = header(content) {
            if found.array && tables.contains(&found.name.as_str()) {
                return Err(format!(
                    "{} is written as an array of tables; edit it manually",
                    found.name
                ));
            }
            if tables.contains(&found.name.as_str()) {
                let table = tables
                    .iter()
                    .find(|name| **name == found.name)
                    .copied()
                    .unwrap_or("");
                *counts.entry(table).or_insert(0) += 1;
            }
            section = Some(found.name);
            continue;
        }
        let Some((name, value)) = split_assignment(content) else {
            continue;
        };
        if section.is_none() {
            let key = bare_key(name);
            if tables.contains(&key) {
                return Err(format!(
                    "{key} is an inline table (`{key} = {value}`); edit it manually"
                ));
            }
        }
    }
    for table in tables {
        if counts.get(table).copied().unwrap_or(0) > 1 {
            return Err(format!(
                "[{table}] appears more than once; edit it manually"
            ));
        }
    }
    Ok(())
}

fn newline_of(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// Replaces an existing assignment or inserts a new one at the right place.
#[expect(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    reason = "one linear scan locates the setting and its section; splitting hides the order"
)]
fn set_one(text: &str, setting: Setting) -> Result<String, String> {
    let dotted = format!("{}.{}", setting.table, setting.key);
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
    // `split_inclusive` leaves a final line without a newline out of the
    // vector only when it is empty; a non-empty tail is still present.
    if lines.is_empty() && !text.is_empty() {
        lines.push(text.to_owned());
    }
    let newline = newline_of(text);
    let mut current: Option<String> = None;
    let mut target: Option<(usize, bool)> = None; // (line index, is dotted root key)
    let mut section_header: Option<usize> = None;
    let mut root_dotted: Option<usize> = None;
    let table_prefix = format!("{}.", setting.table);

    for (index, line) in lines.iter().enumerate() {
        let (content, _) = split_ending(line);
        if let Some(found) = header(content) {
            current = Some(found.name.clone());
            if found.name == setting.table && section_header.is_none() {
                section_header = Some(index);
            }
            continue;
        }
        let Some((name, _)) = split_assignment(content) else {
            continue;
        };
        let key = bare_key(name);
        match current.as_deref() {
            None if key == dotted => {
                if target.is_some() {
                    return Err(format!("{dotted} appears more than once; edit it manually"));
                }
                target = Some((index, true));
            }
            None if key.starts_with(&table_prefix) => root_dotted = Some(index),
            Some(section) if section == setting.table && key == setting.key => {
                if target.is_some() {
                    return Err(format!(
                        "{}.{} appears more than once; edit it manually",
                        setting.table, setting.key
                    ));
                }
                target = Some((index, false));
            }
            _ => {}
        }
    }

    if let Some((index, is_dotted)) = target {
        let content = split_ending(&lines[index]).0;
        let indent = leading_whitespace(content);
        let ending = if split_ending(&lines[index]).1.is_empty() {
            ""
        } else {
            split_ending(&lines[index]).1
        };
        let key = if is_dotted { &dotted } else { setting.key };
        lines[index] = format!("{indent}{key} = {}{ending}", setting.value);
        return Ok(lines.concat());
    }

    if let Some(index) = root_dotted {
        let ending = split_ending(&lines[index]).1.to_owned();
        if ending.is_empty() {
            lines[index].push_str(newline);
        }
        let ending = if ending.is_empty() {
            newline.to_owned()
        } else {
            ending
        };
        let inserted = format!("{dotted} = {}{ending}", setting.value);
        lines.insert(index + 1, inserted);
        return Ok(lines.concat());
    }

    if let Some(index) = section_header {
        let mut insert_at = index + 1;
        for (offset, line) in lines.iter().enumerate().skip(index + 1) {
            let content = split_ending(line).0;
            if header(content).is_some() {
                break;
            }
            if !content.trim().is_empty() {
                insert_at = offset + 1;
            }
        }
        let previous_has_newline = split_ending(&lines[insert_at - 1]).1.is_empty();
        if previous_has_newline {
            lines[insert_at - 1].push_str(newline);
        }
        lines.insert(
            insert_at,
            format!("{} = {}{newline}", setting.key, setting.value),
        );
        return Ok(lines.concat());
    }

    let mut output = text.to_owned();
    if !output.is_empty() && !output.ends_with('\n') {
        output.push_str(newline);
    }
    if !output.is_empty() && !output.ends_with(&format!("{newline}{newline}")) {
        output.push_str(newline);
    }
    let _ = write!(
        output,
        "[{}]{newline}{} = {}{newline}",
        setting.table, setting.key, setting.value
    );
    Ok(output)
}

#[cfg(test)]
#[path = "toml_tests.rs"]
mod tests;
