//! Read-only detection of other tools that touch the same names.
//!
//! chipai never removes them: it only reports them so the user can decide.

#[cfg(target_os = "macos")]
use std::path::Path;

/// Returns short descriptions of conflicting configuration, if any.
#[cfg(target_os = "macos")]
pub(crate) fn findings(hosts: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    let pinned = pinned_hosts(hosts);
    if pinned > 0 {
        found.push(format!("/etc/hosts pins {pinned} Antigravity names"));
    }
    let mut labels = Vec::new();
    for directory in ["/Library/LaunchDaemons", "/Library/LaunchAgents"] {
        collect_labels(Path::new(directory), &mut labels);
    }
    if let Some(home) = std::env::var_os("HOME") {
        let agents = Path::new(&home).join("Library/LaunchAgents");
        collect_labels(&agents, &mut labels);
    }
    if !labels.is_empty() {
        found.push(format!("other launch agents: {}", labels.join(", ")));
    }
    found
}

/// Returns short descriptions of conflicting configuration, if any.
#[cfg(not(target_os = "macos"))]
pub(crate) fn findings(_hosts: &[String]) -> Vec<String> {
    Vec::new()
}

#[cfg(target_os = "macos")]
fn pinned_hosts(hosts: &[String]) -> usize {
    let Ok(text) = std::fs::read_to_string("/etc/hosts") else {
        return 0;
    };
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter(|line| {
            let mut parts = line.split_whitespace();
            parts.next().is_some()
                && parts.any(|name| {
                    hosts
                        .iter()
                        .any(|host| name.eq_ignore_ascii_case(host.as_str()))
                })
        })
        .count()
}

#[cfg(target_os = "macos")]
fn collect_labels(directory: &Path, labels: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("dev.chipai.") {
            continue;
        }
        let is_plist = entry
            .path()
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("plist"));
        if is_plist && (name.contains("antigravity") || name.contains("bypass")) {
            labels.push(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findings_do_not_panic_without_files() {
        let _ = findings(&["example.invalid".to_owned()]);
    }
}
