//! Reading explicit values from a configuration file.
//!
//! `Config::parse` merges a file with defaults, so callers that need to know
//! whether a setting was actually chosen read the key directly here.

use std::path::Path;

/// Reads an explicit `auto_update` (or legacy `self_update`) value from config text.
///
/// Returns `None` when the file never sets the key, so callers can tell a
/// configured choice from the built-in default.
pub(crate) fn explicit_auto_update(text: &str) -> Option<bool> {
    let mut setting = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if matches!(
            key.trim().to_ascii_lowercase().as_str(),
            "auto_update" | "self_update"
        ) {
            setting = Some(matches!(
                value.trim().trim_matches('"').to_ascii_lowercase().as_str(),
                "1" | "yes" | "true" | "on"
            ));
        }
    }
    setting
}

/// Reads an explicit `auto_update` value from one configuration file.
pub(crate) fn explicit_auto_update_at(path: &Path) -> Option<bool> {
    std::fs::read_to_string(path)
        .ok()
        .as_deref()
        .and_then(explicit_auto_update)
}
