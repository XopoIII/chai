use super::*;

fn temporary() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.subsec_nanos());
    std::env::temp_dir().join(format!("chai-config-{}-{nanos}.conf", std::process::id()))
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
fn a_user_config_path_follows_the_platform_layout() {
    let home = std::env::temp_dir().join(format!("chai-user-home-{}", std::process::id()));
    let path = user_config_path(&home);
    #[cfg(windows)]
    assert!(
        path.ends_with(
            Path::new("AppData")
                .join("Roaming")
                .join("chai")
                .join("config.conf")
        ),
        "{}",
        path.display()
    );
    #[cfg(not(windows))]
    assert!(
        path.ends_with(Path::new(".config").join("chai").join("config.conf")),
        "{}",
        path.display()
    );
}

#[test]
fn parses_relays_hosts_and_timeout() {
    let config = Config::parse("relay = 1.1.1.1, 2.2.2.2\nhosts = A.com, b.com\ntimeout = 30\n");
    assert_eq!(config.relays, vec!["1.1.1.1", "2.2.2.2"]);
    assert_eq!(config.hosts, vec!["a.com", "b.com"]);
    assert_eq!(config.timeout, 30);
}

#[test]
fn only_a_long_enough_wsl_token_is_accepted() {
    let short = Config::parse("wsl_token = short\n");
    assert!(short.wsl_token.is_none());
    let token = "0123456789abcdef0123456789abcdef";
    let long = Config::parse(&format!("wsl_token = {token}\n"));
    assert_eq!(long.wsl_token.as_deref(), Some(token));
}

#[cfg(windows)]
#[test]
fn the_wsl_token_is_written_once_and_keeps_every_other_line() {
    let path = temporary();
    std::fs::write(
        &path,
        "relay = 1.1.1.1\nwsl_token = old\nhosts = a.example\n",
    )
    .unwrap();
    set_wsl_token(&path, "0123456789abcdef0123456789abcdef").unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches("wsl_token =").count(), 1);
    assert!(text.contains("wsl_token = 0123456789abcdef0123456789abcdef"));
    assert!(!text.contains("= old"));
    assert!(text.contains("relay = 1.1.1.1"));
    assert!(text.contains("hosts = a.example"));
    let _ = std::fs::remove_file(&path);
}

#[cfg(unix)]
#[test]
fn the_configuration_is_private_to_its_owner() {
    use std::os::unix::fs::PermissionsExt;
    let path = temporary();
    std::fs::write(&path, "relay = 1.1.1.1\n").unwrap();
    restrict(&path);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let _ = std::fs::remove_file(&path);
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
            "assistant-aiplatform.googleapis.com".to_owned(),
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
    let path = std::env::temp_dir().join("chai-config-test.conf");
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
fn reads_an_explicit_auto_update_only_when_set() {
    assert_eq!(explicit_auto_update("hosts = a.example\n"), None);
    assert_eq!(explicit_auto_update("# auto_update = yes\n"), None);
    assert_eq!(explicit_auto_update("auto_update = no\n"), Some(false));
    assert_eq!(explicit_auto_update("auto_update = yes\n"), Some(true));
    assert_eq!(explicit_auto_update("self_update = on\n"), Some(true));
    assert_eq!(
        explicit_auto_update("auto_update = yes\nauto_update = no\n"),
        Some(false)
    );
}

#[test]
fn reads_an_explicit_auto_update_from_a_file() {
    let path = temporary();
    std::fs::write(&path, "relay = 1.1.1.1\nauto_update = no\n").unwrap();
    assert_eq!(explicit_auto_update_at(&path), Some(false));
    let _ = std::fs::remove_file(&path);
    assert_eq!(explicit_auto_update_at(&path), None);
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

#[test]
fn reads_the_relay_rotate_command() {
    assert!(Config::default().relay_rotate.is_none());
    let config = Config::parse("relay_rotate = /bin/sh /tmp/rotate.sh --now\n");
    assert_eq!(
        config.relay_rotate.as_deref(),
        Some("/bin/sh /tmp/rotate.sh --now")
    );
    assert_eq!(
        Config::parse("rotate_command = /tmp/rotate\n")
            .relay_rotate
            .as_deref(),
        Some("/tmp/rotate")
    );
    assert!(Config::parse("relay_rotate =\n").relay_rotate.is_none());
}

#[test]
fn smart_dns_defaults_off_and_can_be_enabled() {
    assert!(!Config::default().smart_dns);
    assert!(!Config::default().smart_dns_fallback);
    assert!(Config::parse("smart_dns = yes\n").smart_dns);
    assert!(!Config::parse("smart_dns = no\n").smart_dns);
    assert!(!Config::parse("smart_dns_fallback = no\n").smart_dns_fallback);
    assert!(Config::parse("smart_dns_fallback = yes\n").smart_dns_fallback);
    assert!(Config::parse("relay_fallback = on\n").smart_dns_fallback);
    assert!(!Config::parse("relay_fallback = off\n").smart_dns_fallback);
}

#[test]
fn tun_bypass_is_opt_in() {
    assert!(!Config::default().tun_bypass);
    assert!(Config::parse("tun_bypass = yes\n").tun_bypass);
    assert!(Config::parse("tun_split = on\n").tun_bypass);
    assert!(!Config::parse("tun_bypass = no\n").tun_bypass);
}

#[test]
fn smart_dns_and_fallback_are_written_once_and_keep_other_lines() {
    let path = temporary();
    std::fs::write(
        &path,
        "relay = 1.1.1.1\nsmart_dns = no\nsmart_dns_fallback = no\nhosts = a.example\n",
    )
    .unwrap();
    set_smart_dns(&path, true, true).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches("smart_dns =").count(), 1);
    assert_eq!(text.matches("smart_dns_fallback =").count(), 1);
    assert!(text.contains("smart_dns = yes"));
    assert!(text.contains("smart_dns_fallback = yes"));
    assert!(text.contains("relay = 1.1.1.1"));
    assert!(text.contains("hosts = a.example"));
    set_smart_dns(&path, false, false).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("smart_dns = no"));
    assert!(text.contains("smart_dns_fallback = no"));
    let _ = std::fs::remove_file(&path);
}
