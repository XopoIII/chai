//! Status panel shared by `chai status`, `chai service status` and the menu.

use crate::config::Config;
use crate::journal;
use crate::provider;
use crate::service;
use crate::ui::Style;
use crate::web;

/// Draws the current state and returns the service status.
fn proxy_row(config: &Config, active: bool) -> (char, &'static str, String) {
    if !active {
        return ('i', "proxy", "off".to_owned());
    }
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], config.proxy_port));
    let listening =
        std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_millis(300))
            .is_ok();
    if listening {
        (
            'o',
            "proxy",
            format!("127.0.0.1:{} · HTTPS_PROXY ready", config.proxy_port),
        )
    } else {
        (
            '!',
            "proxy",
            format!("not listening on 127.0.0.1:{}", config.proxy_port),
        )
    }
}

fn config_drift(user: &Config) -> bool {
    let system = crate::config::system_config_path();
    let Ok(text) = std::fs::read_to_string(&system) else {
        return false;
    };
    !user.same_settings(&Config::parse(&text))
}

pub(crate) fn show(style: &Style) -> service::Status {
    let config = Config::load();
    let service = service::status();
    let version = env!("CARGO_PKG_VERSION");

    let mut rows: Vec<(char, &str, String)> = Vec::new();
    rows.push((
        'o',
        "chai",
        if service.installed {
            format!("v{version} · installed")
        } else {
            format!("v{version} · not installed")
        },
    ));
    rows.push(match (service.installed, service.active) {
        (true, true) => ('o', "service", "running · starts at boot".to_owned()),
        (true, false) => ('!', "service", "installed but stopped".to_owned()),
        (false, _) => (
            'i',
            "service",
            "not installed · run `chai install`".to_owned(),
        ),
    });

    if service.installed {
        let enabled = std::fs::read_to_string(crate::config::system_config_path())
            .is_ok_and(|text| Config::parse(&text).auto_update);
        rows.push((
            'i',
            "updates",
            if enabled {
                "checked daily and installed".to_owned()
            } else {
                "manual · `chai update`".to_owned()
            },
        ));
    }

    rows.push(proxy_row(&config, service.active));
    if service.installed && config_drift(&config) {
        rows.push((
            '!',
            "config",
            format!(
                "system copy differs · edit {}",
                crate::config::system_config_path().display()
            ),
        ));
    }

    let applied = web::applied_count();
    if applied > 0 {
        rows.push((
            'o',
            "browser",
            format!("{applied} domains routed through chai"),
        ));
    } else {
        rows.push(('i', "browser", "no resolver rules applied".to_owned()));
    }

    rows.push(match provider::detect_agy() {
        Ok(agy) => (
            'o',
            "agy",
            format!(
                "v{} · {:.0} MB · {}",
                agy.version,
                agy.size as f64 / 1_000_000.0,
                agy.path.display()
            ),
        ),
        Err(error) => ('!', "agy", error),
    });

    rows.push(relay_row(&config));
    rows.push((
        'i',
        "journal",
        if journal::is_dirty() {
            "unfinished changes; run `chai revert`".to_owned()
        } else {
            "clean".to_owned()
        },
    ));
    if let Some(version) = crate::commands::update::available() {
        rows.push(('!', "update", format!("v{version} available · chai update")));
    }
    rows.push((
        'i',
        "config",
        crate::config::config_path().display().to_string(),
    ));

    let borrowed: Vec<(char, &str, &str)> = rows
        .iter()
        .map(|(kind, label, detail)| (*kind, *label, detail.as_str()))
        .collect();
    style.panel(&format!("chai {version}"), &borrowed);
    service
}

/// Explains how many relays the service can use and how to add a fallback.
fn relay_row(config: &Config) -> (char, &'static str, String) {
    let detail = if config.relays.len() > 1 {
        format!(
            "{} relays · failover by latency · {}",
            config.relays.len(),
            config.relays.join(", ")
        )
    } else {
        format!(
            "{} · add more with `relay =` for failover",
            config.relays.join(", ")
        )
    };
    ('i', "relay", detail)
}
