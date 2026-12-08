use std::path::PathBuf;

#[derive(Clone)]
pub struct Config {
    pub relays: Vec<String>,
    pub hosts: Vec<String>,
    pub cloud_code_url: Option<String>,
    pub timeout: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            relays: vec!["45.131.64.204".to_string()],
            hosts: vec![
                "daily-cloudcode-pa.googleapis.com".to_string(),
                "aicode.googleapis.com".to_string(),
                "generativelanguage.googleapis.com".to_string(),
            ],
            cloud_code_url: Some("https://daily-cloudcode-pa.googleapis.com".to_string()),
            timeout: 12,
        }
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_dir() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(x).join("chai");
    }
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("chai");
    }
    home().join(".config").join("chai")
}

pub fn data_dir() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(x).join("chai");
    }
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("chai");
    }
    home().join(".local").join("share").join("chai")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.conf")
}

impl Config {
    pub fn load() -> Config {
        match std::fs::read_to_string(config_path()) {
            Ok(text) => Config::parse(&text),
            Err(_) => Config::default(),
        }
    }

    pub fn parse(text: &str) -> Config {
        let mut cfg = Config::default();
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
            let value = value.trim().trim_matches('"').to_string();
            match key.as_str() {
                "relay" | "relays" => {
                    for ip in value.split(',') {
                        let ip = ip.trim();
                        if !ip.is_empty() {
                            relays.push(ip.to_string());
                        }
                    }
                }
                "hosts" | "host" => {
                    for h in value.split(',') {
                        let h = h.trim();
                        if !h.is_empty() {
                            hosts.push(h.to_ascii_lowercase());
                        }
                    }
                }
                "cloud_code_url" | "endpoint" => cloud = Some(value),
                "timeout" => {
                    if let Ok(t) = value.parse::<u64>() {
                        cfg.timeout = t.clamp(3, 120);
                    }
                }
                _ => {}
            }
        }
        if !relays.is_empty() {
            cfg.relays = relays;
        }
        if !hosts.is_empty() {
            cfg.hosts = hosts;
        }
        if let Some(cloud) = cloud {
            cfg.cloud_code_url = Some(cloud);
        }
        cfg
    }

    pub fn write_default_if_missing() {
        let path = config_path();
        if path.exists() {
            return;
        }
        let _ = std::fs::create_dir_all(config_dir());
        let template = "# chai — конфигурация\n\
#\n\
# relay — IP(адреса) SNI-совместимого релея для хостов Antigravity.\n\
# Можно несколько через запятую; chai выберет самый быстрый живой.\n\
relay = 45.131.64.204\n\
#\n\
# hosts — какие домены гнать через релей. Остальное идёт напрямую.\n\
hosts = daily-cloudcode-pa.googleapis.com, aicode.googleapis.com, generativelanguage.googleapis.com\n\
#\n\
# endpoint — значение CLOUD_CODE_URL для дочернего процесса (если не задано в оболочке).\n\
cloud_code_url = https://daily-cloudcode-pa.googleapis.com\n\
#\n\
# timeout — сколько секунд ждать проверку релея.\n\
timeout = 12\n";
        let _ = std::fs::write(path, template);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_relays_hosts_timeout() {
        let cfg = Config::parse("relay = 1.1.1.1, 2.2.2.2\nhosts = A.com, b.com\ntimeout = 30\n");
        assert_eq!(cfg.relays, vec!["1.1.1.1", "2.2.2.2"]);
        assert_eq!(cfg.hosts, vec!["a.com", "b.com"]);
        assert_eq!(cfg.timeout, 30);
    }

    #[test]
    fn keeps_defaults_when_empty() {
        let cfg = Config::parse("# empty\n");
        assert!(!cfg.relays.is_empty());
        assert!(!cfg.hosts.is_empty());
    }

    #[test]
    fn clamps_timeout() {
        let cfg = Config::parse("timeout = 1\n");
        assert_eq!(cfg.timeout, 3);
        let cfg = Config::parse("timeout = 9999\n");
        assert_eq!(cfg.timeout, 120);
    }
}
