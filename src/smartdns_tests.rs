use super::*;

#[test]
fn private_and_zero_addresses_are_rejected() {
    assert!(usable(Ipv4Addr::new(45, 131, 64, 204)));
    assert!(!usable(Ipv4Addr::UNSPECIFIED));
    assert!(!usable(Ipv4Addr::LOCALHOST));
    assert!(!usable(Ipv4Addr::new(10, 0, 0, 1)));
    assert!(!usable(Ipv4Addr::new(192, 168, 1, 1)));
    assert!(!usable(Ipv4Addr::new(169, 254, 1, 1)));
}

#[test]
fn google_ranges_are_not_mistaken_for_relays() {
    assert!(google_range(Ipv4Addr::new(142, 250, 1, 1)));
    assert!(google_range(Ipv4Addr::new(172, 217, 0, 1)));
    assert!(google_range(Ipv4Addr::new(216, 58, 220, 1)));
    assert!(!google_range(Ipv4Addr::new(212, 109, 195, 93)));
    assert!(!google_range(Ipv4Addr::new(48, 102, 213, 179)));
    assert!(!google_range(Ipv4Addr::new(193, 233, 112, 88)));
}

#[test]
fn every_smart_group_is_asked() {
    let anchors = anchors();
    let smart = crate::web::GROUPS
        .iter()
        .filter(|group| group.smart)
        .count();
    assert_eq!(anchors.len(), smart);
    for (name, _) in &anchors {
        assert!(crate::web::GROUPS.iter().any(|group| group.name == *name));
    }
    assert!(anchors.iter().any(|(name, _)| *name == "ChatGPT"));
    assert!(!anchors.iter().any(|(name, _)| *name == "Copilot"));
    assert!(!anchors.iter().any(|(name, _)| *name == "Grok"));
}

#[test]
fn config_providers_override_the_built_in_list() {
    let mut config = Config {
        smart_dns_providers: vec!["1.1.1.1".to_owned()],
        ..Config::default()
    };
    assert_eq!(providers(&config), vec!["1.1.1.1".to_owned()]);
    config.smart_dns_providers.clear();
    assert_eq!(providers(&config).len(), crate::providerlist::BUILTIN.len());
}

#[test]
fn provider_names_come_from_the_built_in_list() {
    assert_eq!(provider_name("153.80.200.170"), "Pereval (US)");
    assert_eq!(provider_name("212.109.195.93"), "Comss.one");
    assert_eq!(provider_name("203.0.113.7"), "custom");
}

#[test]
fn relay_lookup_skips_unknown_hosts_and_disabled_smart_dns() {
    let mut config = Config {
        smart_dns: false,
        smart_dns_fallback: false,
        ..Config::default()
    };
    assert!(relay_for(&config, "daily-cloudcode-pa.googleapis.com", 1).is_none());
    config.smart_dns = true;
    assert!(relay_for(&config, "example.com", 1).is_none());
}

#[test]
fn fallback_activates_only_while_a_relay_is_set_aside() {
    let config = Config {
        smart_dns: false,
        smart_dns_fallback: true,
        ..Config::default()
    };
    assert!(!active_with(&config, false));
    assert!(active_with(&config, true));
    let off = Config {
        smart_dns: false,
        smart_dns_fallback: false,
        ..Config::default()
    };
    assert!(!active_with(&off, true));
}
