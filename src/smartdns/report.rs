//! Provider reports for the installer and `chai doctor`.
//!
//! The count of providers that answered separates two states a support bundle
//! used to confuse: "the network blocks every provider" and "providers answer,
//! but serve a relay that does not pass the TLS check". Only the first one means
//! the browser path is gone, so the report names both numbers.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Mutex;

use crate::config::Config;

use super::{providers, resolve_domain};

/// How many providers answered, for the installer and `chai status`.
///
/// `None` when Smart DNS is off.
pub(crate) fn provider_summary(config: &Config, timeout: u64) -> Option<(usize, usize)> {
    if !config.smart_dns {
        return None;
    }
    Some(providers_answering(
        "gemini.google.com",
        &providers(config),
        timeout,
    ))
}

/// `chai doctor` row: how many provider relays answer right now.
pub(crate) fn doctor_check(config: &Config, timeout: u64) -> Option<crate::checks::Check> {
    if !config.smart_dns {
        return Some(crate::checks::Check {
            name: "smart dns".to_owned(),
            ok: true,
            detail: if config.smart_dns_fallback {
                "off · used as fallback when a relay is set aside".to_owned()
            } else {
                "off".to_owned()
            },
        });
    }
    let providers = providers(config);
    let checked = Mutex::new(BTreeMap::new());
    let (answered, total) = providers_answering("gemini.google.com", &providers, timeout);
    match resolve_domain(
        "gemini.google.com",
        &providers,
        &checked,
        timeout.min(5),
        true,
        config.smart_dns_doh && crate::provider::has_cmd("curl"),
    ) {
        Some(relays) => Some(crate::checks::Check {
            name: "smart dns".to_owned(),
            ok: true,
            detail: format!(
                "gemini.google.com via {} relay{} · {answered}/{total} providers answered",
                relays
                    .first()
                    .map_or("a provider", |(_, provider)| provider),
                if relays.len() == 1 { "" } else { "s" }
            ),
        }),
        // Reporting "ok" when no provider answered is how a broken setup looks
        // healthy in a support bundle: the relay path may still work, but the
        // browser path cannot.
        None if answered == 0 => {
            let doh = config.smart_dns_doh && crate::provider::has_cmd("curl");
            Some(crate::checks::Check {
                name: "smart dns".to_owned(),
                ok: false,
                detail: format!(
                    "no provider answered over udp/53 (0/{total}){}; only the relay \
                     path is left",
                    if doh {
                        ", and the DoH fallback found no relay that passed the TLS check"
                    } else {
                        ""
                    }
                ),
            })
        }
        None => Some(crate::checks::Check {
            name: "smart dns".to_owned(),
            ok: false,
            detail: format!(
                "{answered}/{total} providers answered, but none served \
                 a relay that passed the TLS check"
            ),
        }),
    }
}

/// Counts providers that returned any A record for `domain`, without TLS.
fn providers_answering(domain: &str, providers: &[String], timeout: u64) -> (usize, usize) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let servers: Vec<Ipv4Addr> = providers
        .iter()
        .filter_map(|provider| provider.parse().ok())
        .collect();
    let answered = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for server in &servers {
            let answered = &answered;
            scope.spawn(move || {
                let address = SocketAddr::from((*server, 53));
                if crate::dns::resolve_via_timeout(address, domain, timeout.clamp(1, 3))
                    .is_some_and(|answer| !answer.is_empty())
                {
                    answered.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    (answered.load(Ordering::Relaxed), servers.len())
}
