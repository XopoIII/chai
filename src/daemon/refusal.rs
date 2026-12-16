//! Antigravity log watch: a fresh region refusal switches to Smart DNS.

use crate::config::Config;
use crate::proxy::Proxy;
use crate::ui::Style;

use super::rotate::Rotation;

/// How often the service scans Antigravity logs for a region refusal.
const TICKS: u32 = 5;

/// Polls the Antigravity logs and asks for a rebuild when a refusal arrived.
pub(super) fn due(
    style: &Style,
    config: &Config,
    proxy: Option<&Proxy>,
    rotation: &mut Rotation,
    monitor: &mut crate::logs::Monitor,
    ticks: u32,
) -> bool {
    if !ticks.is_multiple_of(TICKS) {
        return false;
    }
    monitor
        .location_block()
        .is_some_and(|path| handle_refusal(style, config, proxy, rotation, &path))
}

/// Sets the active relay aside after a log reports a region refusal.
///
/// The next rebuild moves the Smart DNS provider ahead of the refused relay,
/// so model calls stop hitting the same address without restarting the service.
fn handle_refusal(
    style: &Style,
    config: &Config,
    proxy: Option<&Proxy>,
    rotation: &mut Rotation,
    log: &std::path::Path,
) -> bool {
    let Some(host) = config.hosts.first() else {
        return false;
    };
    let Some(relay) = proxy.and_then(|active| active.primary_for(host)) else {
        return false;
    };
    if !crate::relaylist::merged(config)
        .iter()
        .any(|known| known == &relay)
    {
        return false;
    }
    if crate::quarantine::aside()
        .iter()
        .any(|(set_aside, _, _)| set_aside == &relay)
    {
        return false;
    }
    if rotation.on_refusal(style, config, &relay) {
        if std::env::var_os("CHAI_DEBUG").is_some() {
            style.info("log", &log.display().to_string());
        }
        return false;
    }
    if !(config.smart_dns || config.smart_dns_fallback) {
        style.warn(
            "relay",
            "Antigravity reported a region refusal; Smart DNS fallback is off",
        );
        return false;
    }
    crate::quarantine::block(&relay, "Antigravity answered `location is not supported`");
    style.warn(
        "relay",
        &format!("{relay} refused by region; switching to Smart DNS"),
    );
    if std::env::var_os("CHAI_DEBUG").is_some() {
        style.info("log", &log.display().to_string());
    }
    true
}
