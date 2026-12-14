//! Windows registry settings that keep scoped DNS working.
//!
//! Windows 11 may upgrade system DNS to DNS-over-HTTPS, and Chrome or Edge can
//! use their own secure DNS; both bypass NRPT. These values turn that off and
//! `chai uninstall` restores whatever was there before.

use std::path::Path;
use std::process::Command;

use crate::config;
use crate::ui::Style;

struct Setting {
    /// Human name of the program the value belongs to.
    scope: &'static str,
    key: &'static str,
    name: &'static str,
    kind: &'static str,
    data: &'static str,
}

const SETTINGS: &[Setting] = &[
    Setting {
        scope: "Windows DNS",
        key: r"HKLM\SYSTEM\CurrentControlSet\Services\Dnscache\Parameters",
        name: "EnableAutoDoh",
        kind: "REG_DWORD",
        data: "0",
    },
    Setting {
        scope: "Chrome",
        key: r"HKLM\SOFTWARE\Policies\Google\Chrome",
        name: "DnsOverHttpsMode",
        kind: "REG_SZ",
        data: "off",
    },
    Setting {
        scope: "Edge",
        key: r"HKLM\SOFTWARE\Policies\Microsoft\Edge",
        name: "DnsOverHttpsMode",
        kind: "REG_SZ",
        data: "off",
    },
];

fn journal_path() -> std::path::PathBuf {
    config::system_data_dir().join("registry.tsv")
}

fn chrome_installed() -> bool {
    [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    ]
    .iter()
    .any(|path| Path::new(path).exists())
}

fn edge_installed() -> bool {
    [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ]
    .iter()
    .any(|path| Path::new(path).exists())
}

fn applies(setting: &Setting) -> bool {
    if setting.key.contains("Google\\Chrome") {
        return chrome_installed();
    }
    if setting.key.contains("Microsoft\\Edge") {
        return edge_installed();
    }
    true
}

fn read(key: &str, name: &str) -> Option<(String, String)> {
    let output = crate::provider::system_command("reg")
        .args(["query", key, "/v", name])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text
        .lines()
        .find(|line| line.split_whitespace().next() == Some(name))?;
    let mut parts = line.split_whitespace();
    parts.next()?;
    let kind = parts.next()?.to_owned();
    let data = parts.collect::<Vec<_>>().join(" ");
    Some((kind, data))
}

fn write_value(key: &str, name: &str, kind: &str, data: &str) -> bool {
    crate::provider::system_command("reg")
        .args(["add", key, "/v", name, "/t", kind, "/d", data, "/f"])
        .output()
        .is_ok_and(|output| output.status.success())
}

fn delete_value(key: &str, name: &str) {
    let _ = crate::provider::system_command("reg")
        .args(["delete", key, "/v", name, "/f"])
        .output();
}

/// Turns secure DNS off where it would bypass NRPT.
pub(crate) fn apply(style: &Style) {
    let mut journal = String::new();
    let mut changed = 0;
    for setting in SETTINGS.iter().filter(|setting| applies(setting)) {
        let record = match read(setting.key, setting.name) {
            Some((kind, data)) => {
                format!("{}\t{}\t{kind}\t{data}\n", setting.key, setting.name)
            }
            None => format!("{}\t{}\tmissing\n", setting.key, setting.name),
        };
        journal.push_str(&record);
        if write_value(setting.key, setting.name, setting.kind, setting.data) {
            changed += 1;
            style.ok(
                "secure dns",
                &format!("{}: {} {} set", setting.scope, setting.name, setting.data),
            );
        } else {
            style.warn(
                "secure dns",
                &format!("cannot set {} for {}", setting.name, setting.scope),
            );
        }
    }
    let path = journal_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, journal);
    if changed > 0 {
        style.hint("restart Chrome and Edge so the policy applies");
    }
}

/// Puts the previous registry values back.
pub(crate) fn restore(style: &Style) {
    let path = journal_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    for line in text.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        let (Some(key), Some(name)) = (parts.first(), parts.get(1)) else {
            continue;
        };
        match parts.get(2) {
            Some(&"missing") => delete_value(key, name),
            Some(kind) => {
                let data = parts.get(3).copied().unwrap_or_default();
                write_value(key, name, kind, data);
            }
            None => {}
        }
    }
    let _ = std::fs::remove_file(&path);
    style.ok("secure dns", "registry values restored");
}
