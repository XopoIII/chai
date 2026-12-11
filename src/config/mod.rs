//! Configuration loading and defaults.

use std::path::PathBuf;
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
    /// Provider DNS servers; the built-in list is used when empty.
    pub(crate) smart_dns_providers: Vec<String>,
    /// Fall back to a provider's `DoH` endpoint when plain DNS is filtered.
    pub(crate) smart_dns_doh: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            relays: Vec::new(),
            hosts: vec![
                "daily-cloudcode-pa.googleapis.com".to_owned(),
                "aicode.googleapis.com".to_owned(),
                "generativelanguage.googleapis.com".to_owned(),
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
            smart_dns: true,
            smart_dns_providers: Vec::new(),
            smart_dns_doh: true,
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
        || std::env::var_os("CHIPAI_SYSTEM").is_some_and(|value| value == "1")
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
    if let Some(base) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(base).join("chipai");
    }
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("chipai");
    }
    home().join(".config").join("chipai")
}

/// Directory for journals and other local state.
pub(crate) fn data_dir() -> PathBuf {
    if system_mode() {
        return system_data_dir();
    }
    if let Some(base) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(base).join("chipai");
    }
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("chipai");
    }
    home().join(".local").join("share").join("chipai")
}

/// Configuration directory used by the installed service.
#[cfg(target_os = "macos")]
pub(crate) fn system_config_dir() -> PathBuf {
    PathBuf::from("/usr/local/etc/chipai")
}

/// Configuration directory used by the installed service.
#[cfg(target_os = "linux")]
pub(crate) fn system_config_dir() -> PathBuf {
    PathBuf::from("/etc/chipai")
}

/// Configuration directory used by the installed service.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn system_config_dir() -> PathBuf {
    program_data().join("chipai")
}

/// State directory used by the installed service.
#[cfg(target_os = "macos")]
pub(crate) fn system_data_dir() -> PathBuf {
    PathBuf::from("/usr/local/var/chipai")
}

/// State directory used by the installed service.
#[cfg(target_os = "linux")]
pub(crate) fn system_data_dir() -> PathBuf {
    PathBuf::from("/var/lib/chipai")
}

/// State directory used by the installed service.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn system_data_dir() -> PathBuf {
    program_data().join("chipai").join("data")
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
                "smart_dns_doh" => {
                    config.smart_dns_doh = !matches!(
                        value.to_ascii_lowercase().as_str(),
                        "0" | "no" | "false" | "off"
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
            && left_providers == right_providers
    }

    /// Writes a commented default file when none exists.
    pub(crate) fn write_default_if_missing() {
        let path = config_path();
        if path.exists() {
            return;
        }
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(&path, TEMPLATE);
    }
}

/// Path of the configuration read by the installed service.
pub(crate) fn system_config_path() -> PathBuf {
    system_config_dir().join("config.conf")
}

mod write;

pub(crate) use write::{set_auto_update, set_relays, write_template};

const TEMPLATE: &str = "# chipai configuration\n\
#\n\
# relay - optional address(es) of an SNI-compatible relay for Antigravity hosts.\n\
# A Smart DNS provider relay is used first when one is verified for the name;\n\
# these addresses stay as the fallback. Several may be comma-separated.\n\
# relay = 45.131.64.204\n\
#\n\
# hosts - domains routed through the relay. Everything else goes direct.\n\
hosts = daily-cloudcode-pa.googleapis.com, aicode.googleapis.com, generativelanguage.googleapis.com\n\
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
# they work from this network. Falls back to the relay path above.\n\
smart_dns = yes\n\
# smart_dns_providers - comma-separated provider DNS servers; the built-in\n\
# list is used when empty.\n\
# smart_dns_providers = 193.233.112.88, 212.109.195.93\n\
#\n\
# providers_list - HTTPS URL or local file with extra Smart DNS providers, one\n\
# public IPv4 address per line and a `# chipai providers v1` header. The built-in\n\
# list stays as the fallback.\n\
# providers_list = https://example.org/chipai-providers.txt\n\
#\n\
# catalog - HTTPS URL or local file with one versioned catalog for both lists:\n\
# a `# chipai catalog v1` header, then `relay = <ip>` and `provider = <ip>` lines.\n\
# When set, it replaces relay_list and providers_list at install time.\n\
# catalog = https://raw.githubusercontent.com/XopoIII/chipai/main/catalog.txt\n";

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary() -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.subsec_nanos());
        std::env::temp_dir().join(format!("chipai-config-{}-{nanos}.conf", std::process::id()))
    }

    #[test]
    fn a_relay_line_is_replaced_and_removed() {
        let path = temporary();
        std::fs::write(&path, "relay = 1.1.1.1\nhosts = a.example\n").unwrap();
        set_relays(&path, &["2.2.2.2".to_owned(), "3.3.3.3".to_owned()]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("relay = 2.2.2.2, 3.3.3.3"));
        assert!(text.contains("hosts = a.example"));
        assert!(!text.contains("1.1.1.1"));
        set_relays(&path, &[]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("relay ="));
        assert!(text.contains("hosts = a.example"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn parses_relays_hosts_and_timeout() {
        let config =
            Config::parse("relay = 1.1.1.1, 2.2.2.2\nhosts = A.com, b.com\ntimeout = 30\n");
        assert_eq!(config.relays, vec!["1.1.1.1", "2.2.2.2"]);
        assert_eq!(config.hosts, vec!["a.com", "b.com"]);
        assert_eq!(config.timeout, 30);
    }

    #[test]
    fn keeps_defaults_when_empty() {
        let config = Config::parse("# empty\n");
        assert_eq!(config.relays.len(), 0);
        assert_eq!(
            config.hosts,
            vec![
                "daily-cloudcode-pa.googleapis.com".to_owned(),
                "aicode.googleapis.com".to_owned(),
                "generativelanguage.googleapis.com".to_owned(),
            ]
        );
    }

    #[test]
    fn direct_first_is_opt_in() {
        assert!(!Config::default().direct_first);
        assert!(Config::parse("direct_first = yes\n").direct_first);
        assert!(!Config::parse("route_all = yes\n").direct_first);
        assert!(Config::parse("route_all = no\n").direct_first);
    }

    #[test]
    fn clamps_timeout() {
        let low = Config::parse("timeout = 1\n");
        assert_eq!(low.timeout, 3);
        let high = Config::parse("timeout = 9999\n");
        assert_eq!(high.timeout, 120);
    }

    #[test]
    fn parses_and_writes_the_auto_update_flag() {
        assert!(!Config::default().auto_update);
        assert!(Config::parse("auto_update = yes\n").auto_update);
        assert!(!Config::parse("auto_update = no\n").auto_update);
        let path = std::env::temp_dir().join("chipai-config-test.conf");
        let _ = std::fs::remove_file(&path);
        set_auto_update(&path, true).unwrap();
        let first = std::fs::read_to_string(&path).unwrap();
        assert!(first.contains("auto_update = yes"));
        set_auto_update(&path, false).unwrap();
        let second = std::fs::read_to_string(&path).unwrap();
        assert!(second.contains("auto_update = no"));
        assert_eq!(
            second
                .lines()
                .filter(|line| line.trim_start().starts_with("auto_update"))
                .count(),
            1
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn compares_settings_by_value() {
        let base = Config::default();
        let mut other = Config::default();
        assert!(base.same_settings(&other));
        other.hosts.reverse();
        assert!(base.same_settings(&other));
        other.proxy_port = 9000;
        assert!(!base.same_settings(&other));
    }

    #[test]
    fn reads_the_proxy_port_and_rejects_privileged_ones() {
        assert_eq!(Config::parse("proxy_port = 9100\n").proxy_port, 9100);
        assert_eq!(Config::parse("proxy_port = 80\n").proxy_port, 8899);
        assert_eq!(Config::parse("proxy_port = nope\n").proxy_port, 8899);
        assert_eq!(Config::default().proxy_port, 8899);
    }
}
