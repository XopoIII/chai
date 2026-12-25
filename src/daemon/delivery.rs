//! Reports loopback UDP DNS delivery changes from the relay's own probe.

use crate::dns::DnsRelay;
use crate::dns::delivery::DeliveryEvent;
use crate::ui::Style;

/// Writes one line per delivery state change; a silent socket is not a bind error.
pub(crate) fn report(style: &Style, resolver: Option<&DnsRelay>) {
    let Some(active) = resolver else {
        return;
    };
    while let Some(event) = active.try_delivery_event() {
        match event {
            DeliveryEvent::Blocked { addr, error } => style.warn(
                "dns",
                &format!(
                    "no expected UDP reply from {addr} after a bind: {error}; a VPN/WFP \
                     filter may drop loopback UDP/53 - add chai, agy and Antigravity to its \
                     split-tunnel/per-app direct list"
                ),
            ),
            DeliveryEvent::Recovered { addr } => {
                style.ok("dns", &format!("UDP replies from {addr} are back"));
            }
        }
    }
}
