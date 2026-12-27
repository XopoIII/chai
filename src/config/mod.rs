//! Configuration loading and defaults.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Runtime configuration, read from `config.conf`.
#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the configuration file is a flat list with one switch per key"
)]
pub(crate) struct Config {
    pub(crate) relays: Vec<String>,
    pub(crate) hosts: Vec<String>,
    pub(crate) cloud_code_url: Option<String>,
    pub(crate) timeout: u64,
    pub(crate) proxy_port: u16,
    pub(crate) auto_update: bool,
    /// ECS subnet advertised for CDNs that need one; `None` keeps the default.
    pub(crate) ecs_subnet: Option<String>,
    /// When true, domains that load directly are left there. Off by default:
    /// a front page can load while the APIs behind it stay blocked.
    pub(crate) direct_first: bool,
    /// Optional URL or path with extra relay addresses.
    pub(crate) relay_list: Option<String>,
    /// Optional URL or path with extra Smart DNS providers (format v1).
    pub(crate) providers_list: Option<String>,
    /// Optional URL or path with one versioned catalog for relays and providers.
    pub(crate) catalog: Option<String>,
    /// Ask public Smart DNS providers for their relay addresses.
    pub(crate) smart_dns: bool,
    /// Let Smart DNS rescue a configured relay that a region check rejected.
    pub(crate) smart_dns_fallback: bool,
    /// Optional command the service runs to rotate the relay egress after a
    /// region refusal or repeated connection failures.
    pub(crate) relay_rotate: Option<String>,
    /// Provider DNS servers; the built-in list is used when empty.
    pub(crate) smart_dns_providers: Vec<String>,
    /// Fall back to a provider's `DoH` endpoint when plain DNS is filtered.
    pub(crate) smart_dns_doh: bool,
    /// Never fall back to the real network path: protected browser names keep
    /// their last relay or answer no address, and the proxy refuses a host with
    /// no relay instead of dialling it directly.
    pub(crate) fail_closed: bool,
    /// Windows only: keep relay and Smart DNS addresses outside a TUN default
    /// route by pinning /32 routes through the physical gateway.
    pub(crate) tun_bypass: bool,
    /// Secret a WSL distribution presents when it reaches the proxy over the
    /// host interface. Loopback peers never need it.
    pub(crate) wsl_token: Option<String>,
    /// Optional loopback SOCKS5 listener of an external WARP MASQUE client
    /// (for example `usque socks5`). Relay TCP connections go through it.
    pub(crate) warp_proxy: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            relays: Vec::new(),
            hosts: vec![
                "daily-cloudcode-pa.googleapis.com".to_owned(),
                "aicode.googleapis.com".to_owned(),
                "generativelanguage.googleapis.com".to_owned(),
                "assistant-aiplatform.googleapis.com".to_owned(),
            ],
            cloud_code_url: Some("https://daily-cloudcode-pa.googleapis.com".to_owned()),
            timeout: 12,
            proxy_port: 8899,
            auto_update: false,
            ecs_subnet: None,
            direct_first: false,
            relay_list: None,
            providers_list: None,
            catalog: None,
            smart_dns: false,
            smart_dns_fallback: false,
            relay_rotate: None,
            smart_dns_providers: Vec::new(),
            smart_dns_doh: true,
            fail_closed: false,
            tun_bypass: false,
            wsl_token: None,
            warp_proxy: None,
        }
    }
}

static SYSTEM_MODE: AtomicBool = AtomicBool::new(false);

/// Switches paths to the system-wide locations used by the installed service.
pub(crate) fn set_system_mode(enabled: bool) {
    SYSTEM_MODE.store(enabled, Ordering::Relaxed);
}

/// Returns true when running from the installed service, which reads system paths.
pub(crate) fn system_mode() -> bool {
    SYSTEM_MODE.load(Ordering::Relaxed)
        || std::env::var_os("CHAI_SYSTEM").is_some_and(|value| value == "1")
}

/// The current user's home directory.
pub(crate) fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// Directory for the configuration file.
pub(crate) fn config_dir() -> PathBuf {
    if system_mode() {
        return system_config_dir();
    }
    user_config_dir(&home())
}

/// Path of the invoking user's configuration under an explicit home.
///
/// Mirrors `config_dir` for the current home, including redirected
/// `XDG_CONFIG_HOME`/`APPDATA`, while a different home (sudo's `SUDO_USER` or
/// a test fixture) keeps the platform layout under that home.
pub(crate) fn user_config_path(home: &Path) -> PathBuf {
    user_config_dir(home).join("config.conf")
}

fn user_config_dir(home: &Path) -> PathBuf {
    if home == self::home() {
        if let Some(base) = std::env::var_os("XDG_CONFIG_HOME") {
            return PathBuf::from(base).join("chai");
        }
        #[cfg(windows)]
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("chai");
        }
    }
    #[cfg(windows)]
    {
        home.join("AppData").join("Roaming").join("chai")
    }
    #[cfg(not(windows))]
    {
        home.join(".config").join("chai")
    }
}

/// Directory for journals and other local state.
pub(crate) fn data_dir() -> PathBuf {
    if system_mode() {
        return system_data_dir();
    }
    if let Some(base) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(base).join("chai");
    }
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("chai");
    }
    home().join(".local").join("share").join("chai")
}

/// Configuration directory used by the installed service.
#[cfg(target_os = "macos")]
pub(crate) fn system_config_dir() -> PathBuf {
    PathBuf::from("/usr/local/etc/chai")
}

/// Configuration directory used by the installed service.
#[cfg(target_os = "linux")]
pub(crate) fn system_config_dir() -> PathBuf {
    PathBuf::from("/etc/chai")
}

/// Configuration directory used by the installed service.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn system_config_dir() -> PathBuf {
    program_data().join("chai")
}

/// State directory used by the installed service.
#[cfg(target_os = "macos")]
pub(crate) fn system_data_dir() -> PathBuf {
    PathBuf::from("/usr/local/var/chai")
}

/// State directory used by the installed service.
#[cfg(target_os = "linux")]
pub(crate) fn system_data_dir() -> PathBuf {
    PathBuf::from("/var/lib/chai")
}

/// State directory used by the installed service.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn system_data_dir() -> PathBuf {
    program_data().join("chai").join("data")
}

/// Windows program data root, or a relative fallback elsewhere.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn program_data() -> PathBuf {
    std::env::var_os("ProgramData").map_or_else(|| PathBuf::from("C:\\ProgramData"), PathBuf::from)
}

/// Path to the configuration file.
pub(crate) fn config_path() -> PathBuf {
    config_dir().join("config.conf")
}

impl Config {
    /// Loads the configuration, falling back to defaults when absent.
    pub(crate) fn load() -> Config {
        match std::fs::read_to_string(config_path()) {
            Ok(text) => Config::parse(&text),
            Err(_) => Config::default(),
        }
    }

    /// Parses a `key = value` configuration document.
    #[expect(
        clippy::too_many_lines,
        clippy::cognitive_complexity,
        reason = "one flat match keeps every key visible"
    )]
    pub(crate) fn parse(text: &str) -> Config {
        let mut config = Config::default();
        let mut relays: Vec<String> = Vec::new();
        let mut hosts: Vec<String> = Vec::new();
        let mut cloud: Option<String> = None;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim().trim_matches('"').to_owned();
            match key.as_str() {
                "relay" | "relays" => {
                    relays.extend(
                        value
                            .split(',')
                            .map(str::trim)
                            .filter(|relay| !relay.is_empty())
                            .map(str::to_owned),
                    );
                }
                "hosts" | "host" => {
                    hosts.extend(
                        value
                            .split(',')
                            .map(str::trim)
                            .filter(|host| !host.is_empty())
                            .map(str::to_ascii_lowercase),
                    );
                }
                "cloud_code_url" | "endpoint" => cloud = Some(value),
                "timeout" => {
                    if let Ok(seconds) = value.parse::<u64>() {
                        config.timeout = seconds.clamp(3, 120);
                    }
                }
                "auto_update" | "self_update" => {
                    config.auto_update = matches!(
                        value.to_ascii_lowercase().as_str(),
                        "1" | "yes" | "true" | "on"
                    );
                }
                "ecs_subnet" => {
                    if !value.is_empty() {
                        config.ecs_subnet = Some(value);
                    }
                }
                "direct_first" | "route_all" => {
                    config.direct_first = match key.as_str() {
                        "route_all" => !matches!(
                            value.to_ascii_lowercase().as_str(),
                            "1" | "yes" | "true" | "on"
                        ),
                        _ => matches!(
                            value.to_ascii_lowercase().as_str(),
                            "1" | "yes" | "true" | "on"
                        ),
                    };
                }
                "relay_list" | "relay_source" => {
                    if !value.is_empty() {
                        config.relay_list = Some(value);
                    }
                }
                "catalog" | "catalog_list" => {
                    if !value.is_empty() {
                        config.catalog = Some(value);
                    }
                }
                "providers_list" | "provider_source" => {
                    if !value.is_empty() {
                        config.providers_list = Some(value);
                    }
                }
                "smart_dns" => {
                    config.smart_dns = matches!(
                        value.to_ascii_lowercase().as_str(),
                        "1" | "yes" | "true" | "on"
                    );
                }
                "smart_dns_fallback" | "relay_fallback" => {
                    config.smart_dns_fallback = !matches!(
                        value.to_ascii_lowercase().as_str(),
                        "0" | "no" | "false" | "off"
                    );
                }
                "relay_rotate" | "rotate_command" => {
                    if !value.is_empty() {
                        config.relay_rotate = Some(value);
                    }
                }
                "smart_dns_doh" => {
                    config.smart_dns_doh = !matches!(
                        value.to_ascii_lowercase().as_str(),
                        "0" | "no" | "false" | "off"
                    );
                }
                "fail_closed" | "strict" | "kill_switch" => {
                    config.fail_closed = matches!(
                        value.to_ascii_lowercase().as_str(),
                        "1" | "yes" | "true" | "on"
                    );
                }
                "tun_bypass" | "tun_split" => {
                    config.tun_bypass = matches!(
                        value.to_ascii_lowercase().as_str(),
                        "1" | "yes" | "true" | "on"
                    );
                }
                "smart_dns_provider" | "smart_dns_providers" => {
                    config.smart_dns_providers.extend(
                        value
                            .split(',')
                            .map(str::trim)
                            .filter(|provider| !provider.is_empty())
                            .map(str::to_owned),
                    );
                }
                "proxy_port" | "port" => {
                    if let Ok(port) = value.parse::<u16>()
                        && port >= 1024
                    {
                        config.proxy_port = port;
                    }
                }
                "wsl_token" if value.len() >= crate::auth::MIN_LEN => {
                    config.wsl_token = Some(value);
                }
                "warp_proxy" | "warp_socks5" if !value.is_empty() => {
                    config.warp_proxy = Some(value.clone());
                }
                _ => {}
            }
        }
        if !relays.is_empty() {
            config.relays = relays;
        }
        if !hosts.is_empty() {
            config.hosts = hosts;
        }
        if let Some(url) = cloud {
            config.cloud_code_url = Some(url);
        }
        config
    }

    /// Returns true when two configurations route traffic the same way.
    pub(crate) fn same_settings(&self, other: &Config) -> bool {
        let mut left_hosts = self.hosts.clone();
        let mut right_hosts = other.hosts.clone();
        left_hosts.sort();
        right_hosts.sort();
        let mut left_relays = self.relays.clone();
        let mut right_relays = other.relays.clone();
        left_relays.sort();
        right_relays.sort();
        let mut left_providers = self.smart_dns_providers.clone();
        let mut right_providers = other.smart_dns_providers.clone();
        left_providers.sort();
        right_providers.sort();
        left_hosts == right_hosts
            && left_relays == right_relays
            && self.cloud_code_url == other.cloud_code_url
            && self.proxy_port == other.proxy_port
            && self.timeout == other.timeout
            && self.ecs_subnet == other.ecs_subnet
            && self.direct_first == other.direct_first
            && self.relay_list == other.relay_list
            && self.providers_list == other.providers_list
            && self.catalog == other.catalog
            && self.smart_dns == other.smart_dns
            && self.smart_dns_fallback == other.smart_dns_fallback
            && self.relay_rotate == other.relay_rotate
            && self.fail_closed == other.fail_closed
            && self.tun_bypass == other.tun_bypass
            && left_providers == right_providers
    }

    /// Writes a commented default file when none exists.
    pub(crate) fn write_default_if_missing() {
        let path = config_path();
        if path.exists() {
            return;
        }
        let _ = private_dir(&config_dir());
        let _ = write_template(&path);
    }
}

/// Path of the configuration read by the installed service.
pub(crate) fn system_config_path() -> PathBuf {
    system_config_dir().join("config.conf")
}

mod dirs;
mod query;
mod write;

pub(crate) use dirs::{harden_installed_system_dirs, private_dir};
pub(crate) use query::{explicit_auto_update, explicit_auto_update_at};
#[cfg(windows)]
pub(crate) use write::set_wsl_token;
pub(crate) use write::{restrict, set_auto_update, set_relays, set_smart_dns, write_template};

const TEMPLATE: &str = "# chai configuration\n\
#\n\
# relay - optional address(es) of an SNI-compatible relay for Antigravity hosts.\n\
# A Smart DNS provider relay is used first when one is verified for the name;\n\
# these addresses stay as the fallback. Several may be comma-separated.\n\
# relay = 45.131.64.204\n\
#\n\
# hosts - domains routed through the relay. Everything else goes direct.\n\
hosts = daily-cloudcode-pa.googleapis.com, aicode.googleapis.com, generativelanguage.googleapis.com, assistant-aiplatform.googleapis.com\n\
#\n\
# endpoint - CLOUD_CODE_URL for the child process when the shell does not set it.\n\
cloud_code_url = https://daily-cloudcode-pa.googleapis.com\n\
#\n\
# timeout - seconds allowed for a relay check.\n\
timeout = 12\n\
#\n\
# proxy_port - loopback port used by the installed service.\n\
proxy_port = 8899\n\
#\n\
# auto_update - the service checks for a new release once a day and installs it.\n\
auto_update = no\n\
#\n\
# smart_dns - ask public Smart DNS providers for their relay addresses when\n\
# they work from this network. Off by default; the installer asks explicitly.\n\
# Configured relays come first; providers are the fallback.\n\
smart_dns = no\n\
# smart_dns_fallback - when a configured relay is set aside after a region\n\
# refusal, ask Smart DNS providers for a fallback even if smart_dns is off.\n\
smart_dns_fallback = no\n\
# relay_rotate - optional command the service runs when the active configured\n\
# relay answers a region refusal or repeated connection failures stop working.\n\
# A successful command rotates the egress and keeps the configured relay first.\n\
# relay_rotate = /bin/sh /path/to/rotate-egress.sh\n\
# smart_dns_providers - comma-separated provider DNS servers; the built-in\n\
# list is used when empty.\n\
# smart_dns_providers = 193.233.112.88, 212.109.195.93\n\
#\n\
# providers_list - HTTPS URL or local file with extra Smart DNS providers, one\n\
# public IPv4 address per line and a `# chai providers v1` header. The built-in\n\
# list stays as the fallback.\n\
# providers_list = https://example.org/chai-providers.txt\n\
#\n\
# catalog - HTTPS URL, local file or `dns:<name>` TXT record with one versioned catalog for both lists:\n\
# a `# chai catalog v1` header, then `relay = <ip>` and `provider = <ip>` lines.\n\
# The TXT form is asked through DoH first and plain UDP as a fallback.\n\
# When set, it replaces relay_list and providers_list at install time.\n\
# catalog = https://raw.githubusercontent.com/XopoIII/chai/main/catalog.txt\n\
#\n\
# warp_proxy - optional loopback SOCKS5 listener of an external WARP MASQUE\n\
# client (for example `usque socks5`). Relay TCP connections go through it.\n\
# warp_proxy = 127.0.0.1:1080\n\
#\n\
# fail_closed - never use the real network path for chai names when a relay\n\
# is missing: browser names keep their last relay or answer no address, and\n\
# the proxy returns 502 for a protected host marked blocked instead of\n\
# dialling it direct; unrelated hosts still pass through the proxy.\n\
# fail_closed = no\n\
# tun_bypass - Windows only: when a TUN/VPN default route is active, keep the\n\
# active relay and Smart DNS endpoint addresses outside the tunnel with /32\n\
# routes through the physical gateway. Routes are removed when the tunnel or\n\
# service stops and by `chai uninstall`. Opt-in; full-tunnel VPN stays default.\n\
# tun_bypass = no\n";

#[cfg(test)]
mod tests;
