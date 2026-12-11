//! Writing configuration files: one key at a time, atomically.
//!
//! Every writer keeps the lines it does not understand, so a hand-edited file
//! survives `chipai relay add` and the installer alike.

use std::fmt::Write as _;

use super::TEMPLATE;

/// Turns the daily self-update on or off in a configuration file.
pub(crate) fn set_auto_update(path: &std::path::Path, enabled: bool) -> std::io::Result<()> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| TEMPLATE.to_owned());
    let value = if enabled { "yes" } else { "no" };
    let mut out = String::new();
    let mut replaced = false;
    for line in text.lines() {
        let key = line
            .split_once('=')
            .map(|(key, _)| key.trim().to_ascii_lowercase());
        if matches!(key.as_deref(), Some("auto_update" | "self_update")) {
            let _ = writeln!(out, "auto_update = {value}");
            replaced = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !replaced {
        let _ = writeln!(out, "auto_update = {value}");
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("conf.tmp");
    std::fs::write(&temporary, out)?;
    std::fs::rename(&temporary, path)
}

/// Replaces the `relay` line in the configuration, keeping every other line.
///
/// An empty list removes the line: the file falls back to Smart DNS only, which
/// is exactly what `chipai relay remove` means when the last address is removed.
pub(crate) fn set_relays(path: &std::path::Path, relays: &[String]) -> std::io::Result<()> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| TEMPLATE.to_owned());
    let value = relays.join(", ");
    let mut out = String::new();
    let mut written = false;
    for line in text.lines() {
        let key = line
            .split_once('=')
            .map(|(key, _)| key.trim().to_ascii_lowercase());
        if key.as_deref() == Some("relay") {
            if !written && !value.is_empty() {
                let _ = writeln!(out, "relay = {value}");
                written = true;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !written && !value.is_empty() {
        let _ = writeln!(out, "relay = {value}");
    }
    write_text(path, &out)
}

/// Writes the default configuration to an arbitrary path.
pub(crate) fn write_template(path: &std::path::Path) -> std::io::Result<()> {
    write_text(path, TEMPLATE)
}

/// Writes a file atomically, creating its directory.
fn write_text(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("conf.tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
}
