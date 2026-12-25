//! Diagnostic check results and their human or JSON rendering.

use std::fmt::Write as _;

/// One diagnostic result.
#[derive(Debug)]
pub(crate) struct Check {
    pub(crate) name: String,
    pub(crate) ok: bool,
    pub(crate) detail: String,
}

/// Reads the `Error ID: ...` token a verification refusal prints beside the
/// message. Only one printable token is accepted so a malformed line cannot
/// smuggle arbitrary text into the output.
pub(crate) fn error_id_in(text: &str) -> Option<String> {
    for line in text.lines() {
        let Some((label, value)) = line.trim().split_once(':') else {
            continue;
        };
        if !label.trim().eq_ignore_ascii_case("error id") {
            continue;
        }
        let value = value.trim();
        if !value.is_empty()
            && value.len() <= 128
            && value
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        {
            return Some(value.to_owned());
        }
    }
    None
}

pub(crate) fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if (control as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", control as u32);
            }
            plain => out.push(plain),
        }
    }
    out
}
