//! Status panel shared by `chai status`, `chai service status` and the menu.

use crate::config::Config;
use crate::journal;
use crate::provider;
use crate::service;
use crate::ui::Style;
use crate::web;

/// Draws the current state and returns the service status.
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

    if service.active {
        rows.push((
            'o',
            "proxy",
            format!("127.0.0.1:{} · HTTPS_PROXY ready", config.proxy_port),
        ));
    } else {
        rows.push(('i', "proxy", "off".to_owned()));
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

    rows.push((
        'i',
        "relay",
        format!("{} · checked with curl", config.relays.join(", ")),
    ));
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
