//! Where Antigravity client logs live on disk.

use std::path::{Path, PathBuf};

use super::add_local_homes;

/// Known log roots for the current user and the local accounts a service may run for.
pub(super) fn default_paths() -> Vec<PathBuf> {
    let current_home = crate::users::current_home();
    let mut homes: Vec<PathBuf> = current_home.iter().cloned().collect();
    add_local_homes(&mut homes);
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let platform = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    let mut paths = Vec::new();
    for home in &homes {
        // A profile discovered under another account carries its own Roaming
        // directory; only the current profile may use a redirected `%APPDATA%`.
        let own_appdata;
        let appdata = if current_home.as_deref() == Some(home.as_path()) {
            appdata.as_deref()
        } else {
            own_appdata = home.join("AppData").join("Roaming");
            Some(own_appdata.as_path())
        };
        paths.extend(candidates_for(home, appdata, platform));
    }
    paths.sort();
    paths.dedup();
    paths
}

/// Candidate paths for one home directory, separated for tests.
pub(super) fn candidates_for(home: &Path, appdata: Option<&Path>, platform: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if platform == "macos" {
        push_glob(&mut paths, &home.join("Library/Logs/Antigravity"), "*.log");
        push_glob(
            &mut paths,
            &home.join("Library/Logs/Antigravity IDE"),
            "*.log",
        );
        for base in [
            home.join("Library/Application Support/Antigravity/logs"),
            home.join("Library/Application Support/antigravity/logs"),
        ] {
            push_logs_tree(&mut paths, &base);
        }
        push_logs_deep(
            &mut paths,
            &home.join("Library/Application Support/Antigravity IDE/logs"),
            5,
        );
    } else if platform == "windows" {
        if let Some(appdata) = appdata {
            for base in [
                appdata.join("Antigravity/logs"),
                appdata.join("antigravity/logs"),
                appdata.join("Antigravity/User/logs"),
            ] {
                push_logs_tree(&mut paths, &base);
            }
            // The IDE writes one directory per window under `logs`; the
            // extension host output there carries the same refusal lines.
            push_logs_deep(&mut paths, &appdata.join("Antigravity IDE/logs"), 5);
        }
    } else {
        for base in [
            home.join(".config/Antigravity/logs"),
            home.join(".config/antigravity/logs"),
        ] {
            push_logs_tree(&mut paths, &base);
        }
        push_logs_deep(&mut paths, &home.join(".config/Antigravity IDE/logs"), 5);
    }
    let gemini = home.join(".gemini");
    for sub in ["antigravity", "antigravity-cli"] {
        let log_dir = gemini.join(sub).join("log");
        push_glob(&mut paths, &log_dir, "cli-*.log");
        push_glob(&mut paths, &log_dir, "acp-server-*.log");
        push_glob(&mut paths, &log_dir, "language_server*.log");
    }
    // Orca keeps its `agy` chat homes under the same gemini root. A
    // long-lived `acp-server-*.log` runs beside short-lived `cli-*.log`
    // invocations, so both shapes are scanned in every directory.
    for sub in [
        "Orca/antigravity-agy-chat/antigravity-acp/log",
        "Orca/antigravity-chat/antigravity-acp/log",
    ] {
        let log_dir = gemini.join(sub);
        push_glob(&mut paths, &log_dir, "cli-*.log");
        push_glob(&mut paths, &log_dir, "acp-server-*.log");
    }
    if let Ok(entries) = std::fs::read_dir(gemini.join("Orca/agy-sessions")) {
        for entry in entries.flatten().take(16) {
            let log_dir = entry.path().join("log");
            if log_dir.is_dir() {
                push_glob(&mut paths, &log_dir, "cli-*.log");
                push_glob(&mut paths, &log_dir, "acp-server-*.log");
            }
        }
    }
    // The xdg-style data tree also appears in newer builds.
    for base in [
        home.join(".local/share/Antigravity/logs"),
        home.join(".local/share/antigravity/logs"),
    ] {
        push_logs_tree(&mut paths, &base);
    }
    paths
}

fn push_logs_tree(paths: &mut Vec<PathBuf>, base: &Path) {
    push_glob(paths, base, "*.log");
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            push_glob(paths, &entry.path(), "*.log");
        }
    }
}

/// Collects `.log` files a bounded number of directories below `base`.
fn push_logs_deep(paths: &mut Vec<PathBuf>, base: &Path, depth: u8) {
    push_glob(paths, base, "*.log");
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            push_logs_deep(paths, &entry.path(), depth - 1);
        }
    }
}

fn push_glob(paths: &mut Vec<PathBuf>, dir: &Path, pattern: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .map_or_default(|name| name.to_string_lossy().to_ascii_lowercase());
        if matches_pattern(&name, &pattern.to_ascii_lowercase()) {
            paths.push(path);
        }
    }
}

fn matches_pattern(name: &str, pattern: &str) -> bool {
    match pattern.split_once('*') {
        Some((prefix, suffix)) => {
            name.len() >= prefix.len() + suffix.len()
                && name.starts_with(prefix)
                && name.ends_with(suffix)
        }
        None => name == pattern,
    }
}
