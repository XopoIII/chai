//! Configuration loading and defaults.

use std::path::PathBuf;

/// Runtime configuration, read from `config.conf`.
#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub(crate) relays: Vec<String>,
    pub(crate) hosts: Vec<String>,
    pub(crate) cloud_code_url: Option<String>,
    pub(crate) timeout: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            relays: vec!["45.131.64.204".to_owned()],
            hosts: vec![
                "daily-cloudcode-pa.googleapis.com".to_owned(),
                "aicode.googleapis.com".to_owned(),
                "generativelanguage.googleapis.com".to_owned(),
            ],
            cloud_code_url: Some("https://daily-cloudcode-pa.googleapis.com".to_owned()),
            timeout: 12,
        }
    }
}

/// The current user's home directory.
pub(crate) fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// Directory for the configuration file.
pub(crate) fn config_dir() -> PathBuf {
    if let Some(base) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(base).join("chai");
    }
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("chai");
    }
    home().join(".config").join("chai")
}

/// Directory for journals and other local state.
pub(crate) fn data_dir() -> PathBuf {
    if let Some(base) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(base).join("chai");
    }
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("chai");
    }
    home().join(".local").join("share").join("chai")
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

    /// Writes a commented default file when none exists.
    pub(crate) fn write_default_if_missing() {
        let path = config_path();
        if path.exists() {
            return;
        }
        let _ = std::fs::create_dir_all(config_dir());
        let template = "# chai configuration\n\
#\n\
# relay - address(es) of an SNI-compatible relay for Antigravity hosts.\n\
# Several addresses may be comma-separated; the fastest healthy one wins.\n\
relay = 45.131.64.204\n\
#\n\
# hosts - domains routed through the relay. Everything else goes direct.\n\
hosts = daily-cloudcode-pa.googleapis.com, aicode.googleapis.com, generativelanguage.googleapis.com\n\
#\n\
# endpoint - CLOUD_CODE_URL for the child process when the shell does not set it.\n\
cloud_code_url = https://daily-cloudcode-pa.googleapis.com\n\
#\n\
# timeout - seconds allowed for a relay check.\n\
timeout = 12\n";
        let _ = std::fs::write(path, template);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(config.relays, vec!["45.131.64.204".to_owned()]);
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
    fn clamps_timeout() {
        let low = Config::parse("timeout = 1\n");
        assert_eq!(low.timeout, 3);
        let high = Config::parse("timeout = 9999\n");
        assert_eq!(high.timeout, 120);
    }
}
