//! Windows system proxy and PAC settings left by another tool.
//!
//! chai routes browsers with scoped DNS rules and never writes `WinINET` proxy
//! settings. A local PAC script such as Nova's `nova.pac` or an enabled system
//! proxy still takes browser traffic away from that DNS path, and Antigravity's
//! Go backend reads the same registry values directly, so `chai doctor` reports
//! them without changing them.

use crate::checks::Check;

/// `WinINET` settings that affect browser routing.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Settings {
    /// PAC URL or local path from `AutoConfigURL`.
    pub(crate) auto_config_url: String,
    /// Whether `ProxyEnable` is set.
    pub(crate) proxy_enabled: bool,
    /// `ProxyServer` value such as `127.0.0.1:8080`.
    pub(crate) proxy_server: String,
}

/// Returns a doctor row when Windows has an active system PAC or proxy.
pub(crate) fn check() -> Option<Check> {
    let settings = read_settings()?;
    describe(&settings)
}

/// Turns non-empty `WinINET` settings into a failed environment row.
fn describe(settings: &Settings) -> Option<Check> {
    let pac = settings.auto_config_url.trim();
    let proxy = settings.proxy_server.trim();
    let proxy = settings
        .proxy_enabled
        .then_some(proxy)
        .filter(|value| !value.is_empty());
    let mut parts = Vec::new();
    if !pac.is_empty() {
        parts.push(format!("PAC {pac}"));
    }
    if let Some(proxy) = proxy {
        parts.push(format!("proxy {proxy}"));
    }
    if parts.is_empty() {
        return None;
    }
    let kind = match (pac.is_empty(), proxy.is_some()) {
        (false, true) => "system PAC and proxy",
        (false, false) => "system PAC",
        (true, true) => "system proxy",
        (true, false) => return None,
    };
    Some(Check {
        name: "system proxy".to_owned(),
        ok: false,
        detail: format!(
            "Windows {kind} is active ({}); browser traffic and Antigravity's Go backend \
             follow it instead of chai's scoped DNS path - chai never edits system proxy \
             settings",
            parts.join(", ")
        ),
    })
}

/// True when a `ProxyEnable` registry value means enabled.
#[cfg(any(windows, test))]
fn is_enabled(data: &str) -> bool {
    let value = data.trim();
    value == "1" || value.eq_ignore_ascii_case("0x1")
}

#[cfg(windows)]
const INTERNET_SETTINGS: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";

/// Reads the `WinINET` values through `reg query`, ignoring missing values.
#[cfg(windows)]
fn read_settings() -> Option<Settings> {
    let auto_config_url = registry_value(INTERNET_SETTINGS, "AutoConfigURL").unwrap_or_default();
    let proxy_enabled =
        registry_value(INTERNET_SETTINGS, "ProxyEnable").is_some_and(|value| is_enabled(&value));
    let proxy_server = registry_value(INTERNET_SETTINGS, "ProxyServer").unwrap_or_default();
    Some(Settings {
        auto_config_url,
        proxy_enabled,
        proxy_server,
    })
}

/// Reads one string or DWORD value from a registry key.
#[cfg(windows)]
fn registry_value(key: &str, name: &str) -> Option<String> {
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
    let kind = parts.next()?;
    if !kind.starts_with("REG_") {
        return None;
    }
    let (_, rest) = line.trim_start().split_once(kind)?;
    Some(rest.trim().to_owned())
}

#[cfg(not(windows))]
fn read_settings() -> Option<Settings> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_nova_pac_is_reported() {
        let settings = Settings {
            auto_config_url: "file:///C:/Users/me/nova.pac".to_owned(),
            proxy_enabled: false,
            proxy_server: String::new(),
        };
        let row = describe(&settings).expect("a PAC row");
        assert_eq!(row.name, "system proxy");
        assert!(!row.ok);
        assert!(row.detail.contains("nova.pac"), "{}", row.detail);
        assert!(row.detail.contains("system PAC"), "{}", row.detail);
        assert!(row.detail.contains("Go backend"), "{}", row.detail);
    }

    #[test]
    fn an_enabled_system_proxy_is_reported() {
        let settings = Settings {
            auto_config_url: String::new(),
            proxy_enabled: true,
            proxy_server: "127.0.0.1:8080".to_owned(),
        };
        let row = describe(&settings).expect("a proxy row");
        assert!(row.detail.contains("127.0.0.1:8080"), "{}", row.detail);
        assert!(row.detail.contains("system proxy"), "{}", row.detail);
    }

    #[test]
    fn a_disabled_proxy_without_a_pac_is_silent() {
        let settings = Settings {
            auto_config_url: String::new(),
            proxy_enabled: false,
            proxy_server: "127.0.0.1:8080".to_owned(),
        };
        assert!(describe(&settings).is_none());
    }

    #[test]
    fn an_enabled_proxy_without_a_server_is_silent() {
        let settings = Settings {
            auto_config_url: String::new(),
            proxy_enabled: true,
            proxy_server: String::new(),
        };
        assert!(describe(&settings).is_none());
    }

    #[test]
    fn proxy_enable_values_are_parsed() {
        assert!(is_enabled("0x1"));
        assert!(is_enabled("1"));
        assert!(!is_enabled("0x0"));
        assert!(!is_enabled("0"));
    }
}
