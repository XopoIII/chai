//! Writing configuration files: one key at a time, atomically.
//!
//! Every writer keeps the lines it does not understand, so a hand-edited file
//! survives `chai relay add` and the installer alike.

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
    write_text(path, &out)
}

/// Sets Smart DNS and its fallback in a configuration file.
pub(crate) fn set_smart_dns(
    path: &std::path::Path,
    smart_dns: bool,
    fallback: bool,
) -> std::io::Result<()> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| TEMPLATE.to_owned());
    let smart = if smart_dns { "yes" } else { "no" };
    let fallback_value = if fallback { "yes" } else { "no" };
    let mut out = String::new();
    let mut wrote_smart = false;
    let mut wrote_fallback = false;
    for line in text.lines() {
        let key = line
            .split_once('=')
            .map(|(key, _)| key.trim().to_ascii_lowercase());
        match key.as_deref() {
            Some("smart_dns") => {
                if !wrote_smart {
                    let _ = writeln!(out, "smart_dns = {smart}");
                    wrote_smart = true;
                }
            }
            Some("smart_dns_fallback" | "relay_fallback") => {
                if !wrote_fallback {
                    let _ = writeln!(out, "smart_dns_fallback = {fallback_value}");
                    wrote_fallback = true;
                }
            }
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    if !wrote_smart {
        let _ = writeln!(out, "smart_dns = {smart}");
    }
    if !wrote_fallback {
        let _ = writeln!(out, "smart_dns_fallback = {fallback_value}");
    }
    write_text(path, &out)
}

/// Replaces the `relay` line in the configuration, keeping every other line.
///
/// An empty list removes the line: the file falls back to Smart DNS only, which
/// is exactly what `chai relay remove` means when the last address is removed.
pub(crate) fn set_relays(path: &std::path::Path, relays: &[String]) -> std::io::Result<()> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| TEMPLATE.to_owned());
    let value = relays.join(", ");
    let mut out = String::new();
    let mut written = false;
    for line in text.lines() {
        let key = line
            .split_once('=')
            .map(|(key, _)| key.trim().to_ascii_lowercase());
        if matches!(key.as_deref(), Some("relay" | "relays")) {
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

/// Sets the token the WSL block presents, keeping every other line.
#[cfg(windows)]
pub(crate) fn set_wsl_token(path: &std::path::Path, token: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| TEMPLATE.to_owned());
    let mut out = String::new();
    let mut written = false;
    for line in text.lines() {
        let key = line
            .split_once('=')
            .map(|(key, _)| key.trim().to_ascii_lowercase());
        if key.as_deref() == Some("wsl_token") {
            if !written {
                let _ = writeln!(out, "wsl_token = {token}");
                written = true;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !written {
        let _ = writeln!(out, "wsl_token = {token}");
    }
    write_text(path, &out).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

/// Writes a file atomically, creating its directory.
fn write_text(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    crate::atomic::ensure_replaceable(path).map_err(std::io::Error::other)?;
    if let Some(parent) = path.parent() {
        crate::config::private_dir(parent)?;
    }
    let temporary = path.with_extension("conf.tmp");
    std::fs::write(&temporary, text)?;
    restrict(&temporary);
    std::fs::rename(&temporary, path)?;
    if let Some(parent) = path.parent()
        && parent == crate::config::system_config_dir()
    {
        crate::config::harden_installed_system_dirs();
    }
    Ok(())
}

/// Makes a file readable only by its owner, where the platform has modes.
///
/// The configuration carries the relay list and, on Windows, the token a WSL
/// distribution presents to the proxy. Neither belongs to another local user.
pub(crate) fn restrict(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}
