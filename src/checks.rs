//! Diagnostic check results and their human or JSON rendering.

use std::fmt::Write as _;

use crate::ui::Style;

/// One diagnostic result.
#[derive(Debug)]
pub(crate) struct Check {
    pub(crate) name: String,
    pub(crate) ok: bool,
    pub(crate) detail: String,
}

/// Renders checks as a table, or as JSON when requested.
pub(crate) fn render(style: &Style, json: bool, checks: &[Check]) {
    if json {
        let mut out = String::from("{\"schema\":1,\"checks\":[");
        for (position, check) in checks.iter().enumerate() {
            if position > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"name\":\"{}\",\"ok\":{},\"detail\":\"{}\"}}",
                json_escape(&check.name),
                check.ok,
                json_escape(&check.detail)
            );
        }
        out.push_str("]}");
        println!("{out}");
        return;
    }
    for check in checks {
        if check.ok {
            style.ok(&check.name, &check.detail);
        } else {
            style.err(&check.name, &check.detail);
        }
    }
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
