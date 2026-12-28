//! Doctor checks for the DNS path, OAuth, optional WARP transport and updates.

use crate::checks::Check;
use crate::config::Config;
/// One row about the daily update check: whether it is enabled, when it last
/// ran, and whether the last attempt failed.
pub(super) fn updates_check(config: &Config) -> Check {
    use std::fmt::Write as _;
    let service_config = if crate::service::is_installed() {
        std::fs::read_to_string(crate::config::system_config_path())
            .ok()
            .map(|text| Config::parse(&text))
    } else {
        None
    };
    let auto = service_config
        .as_ref()
        .map_or(config.auto_update, |service| service.auto_update);
    if auto
        && let Some((age, error)) = crate::commands::update::last_failure()
        && age < 24 * 60 * 60
    {
        let retry = crate::commands::update::failure_retry_secs()
            .map_or_else(String::new, |wait| {
                format!("; next attempt in {}", crate::ui::age(wait))
            });
        return Check {
            name: "updates".to_owned(),
            ok: false,
            detail: format!(
                "auto-update failed {} ago: {error}{retry}",
                crate::ui::age(age)
            ),
        };
    }
    let mut detail = if auto {
        "daily".to_owned()
    } else {
        "manual (auto_update = no)".to_owned()
    };
    match crate::commands::update::last_check_secs() {
        Some(age) => {
            let _ = write!(detail, " · last check {} ago", crate::ui::age(age));
        }
        None => detail.push_str(" · not checked yet"),
    }
    if let Some(version) = crate::commands::update::available() {
        let _ = write!(detail, " · v{version} available; `chai update`");
    }
    Check {
        name: "updates".to_owned(),
        ok: true,
        detail,
    }
}

/// The routed host used by the DNS rows: the configured API host when it is
/// part of the browser rules, otherwise the first browser group.
fn web_anchor(config: &Config) -> String {
    if let Some(host) = config.hosts.first()
        && crate::web::GROUPS.iter().any(|group| {
            group.anchor.eq_ignore_ascii_case(host)
                || group
                    .domains
                    .iter()
                    .any(|domain| domain.eq_ignore_ascii_case(host))
        })
    {
        return host.clone();
    }
    crate::web::GROUPS
        .first()
        .map_or("gemini.google.com", |group| group.anchor)
        .to_owned()
}

/// A label for the active tunnel, default route or Windows split route.
fn tunnel_label() -> Option<String> {
    crate::tun::describe().or_else(crate::tun::split_route)
}

/// Names the layer when the local DNS relay did not return the anchor answer.
fn local_dns_unanswered(
    anchor: &str,
    control_ok: bool,
    service_active: bool,
    tunnel: Option<&str>,
    owner: Option<&str>,
) -> Check {
    if !control_ok {
        if service_active {
            let via = tunnel.map_or_else(String::new, |tun| format!(" while TUN {tun} is active"));
            return Check {
                name: "dns delivery".to_owned(),
                ok: false,
                detail: format!(
                    "the service is running{via}, but 127.0.0.1:53 did not answer the local \
                     UDP control query after a bind; a VPN/WFP filter may drop loopback \
                     UDP/53 - add chai, agy and Antigravity to its split-tunnel/per-app \
                     direct list"
                ),
            };
        }
        let detail = if let Some(tun) = tunnel {
            format!(
                "rules exist but 127.0.0.1:53 does not answer while TUN {tun} is active; \
                 a VPN/WFP filter may block UDP/53 on loopback - add chai, agy and Antigravity \
                 to its split-tunnel/per-app direct list"
            )
        } else if let Some(owner) = owner {
            format!("rules exist but 127.0.0.1:53 does not answer; the port belongs to {owner}")
        } else {
            "rules exist but 127.0.0.1:53 does not answer; `chai service start` or `chai revert`"
                .to_owned()
        };
        return Check {
            name: "local dns".to_owned(),
            ok: false,
            detail,
        };
    }
    Check {
        name: "local dns".to_owned(),
        ok: false,
        detail: format!(
            "the relay answers the local control query, but returned no A record for \
             {anchor}; check the routing rules with `chai web`"
        ),
    }
}

pub(super) fn local_dns_check(config: &Config) -> Option<Check> {
    if crate::web::applied_count() == 0 {
        return None;
    }
    let anchor = web_anchor(config);
    let addresses = crate::dns::query(53, &anchor);
    if addresses.as_ref().is_none_or(Vec::is_empty) {
        let control = crate::dns::delivery::probe(53, std::time::Duration::from_secs(2));
        let tunnel = tunnel_label();
        let owner = crate::environment::port_owner(53);
        return Some(local_dns_unanswered(
            &anchor,
            control.is_ok(),
            crate::service::is_active(),
            tunnel.as_deref(),
            owner.as_deref(),
        ));
    }
    if let Some(v6) = crate::dns::query_aaaa(53, &anchor)
        && !v6.is_empty()
    {
        return Some(Check {
            name: "local dns".to_owned(),
            ok: false,
            detail: format!(
                "127.0.0.1:53 answered AAAA for {anchor} ({}); clients can bypass the IPv4 relay",
                v6.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        });
    }
    let addresses = addresses.unwrap_or_default();
    Some(Check {
        name: "local dns".to_owned(),
        ok: true,
        detail: format!(
            "{anchor} -> {}",
            addresses
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    })
}

/// Verifies the whole DNS path the client actually uses: the OS resolver must
/// be registered to chai, the system lookup must return the relay address and
/// no IPv6 leak may slip past the IPv4 relay.
pub(super) fn dns_path_check(config: &Config) -> Option<Check> {
    use std::net::{IpAddr, ToSocketAddrs as _};
    if crate::web::applied_count() == 0 {
        return None;
    }
    let anchor = web_anchor(config);
    let expected = crate::dns::query(53, &anchor)
        .filter(|addresses| !addresses.is_empty())
        .unwrap_or_default();
    if expected.is_empty() {
        return Some(Check {
            name: "dns path".to_owned(),
            ok: false,
            detail: format!(
                "127.0.0.1:53 did not answer an A record for {anchor}; the browser path is down"
            ),
        });
    }
    if !crate::web::registered(&anchor) {
        return Some(Check {
            name: "dns path".to_owned(),
            ok: false,
            detail: format!(
                "rules exist but the system resolver does not route {anchor} to 127.0.0.1; \
                 re-run `chai web`"
            ),
        });
    }
    let system: Vec<IpAddr> = (anchor.as_str(), 443u16)
        .to_socket_addrs()
        .map_or_default(|addresses| addresses.map(|address| address.ip()).collect());
    if system.is_empty() {
        return Some(Check {
            name: "dns path".to_owned(),
            ok: false,
            detail: format!("the system resolver returned no address for {anchor}"),
        });
    }
    let leaked: Vec<IpAddr> = system
        .iter()
        .copied()
        .filter(|address| match address {
            IpAddr::V4(v4) => !expected.contains(v4),
            IpAddr::V6(_) => true,
        })
        .collect();
    if !leaked.is_empty() {
        return Some(Check {
            name: "dns path".to_owned(),
            ok: false,
            detail: format!(
                "the system resolver returned {} for {anchor}, expected only {}; \
                 IPv6 leaks or the resolver bypasses chai",
                leaked
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
                expected
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        });
    }
    Some(Check {
        name: "dns path".to_owned(),
        ok: true,
        detail: format!(
            "{anchor} resolves through the system resolver to {}",
            expected
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    })
}

/// Optional WARP MASQUE transport: the configured loopback SOCKS5 listener
/// must at least accept a TCP connection.
pub(super) fn warp_check(config: &Config) -> Option<Check> {
    let value = config.warp_proxy.as_deref()?;
    let Some(proxy) = crate::warp::parse_proxy(value) else {
        return Some(Check {
            name: "warp proxy".to_owned(),
            ok: false,
            detail: format!("{value} is not a loopback host:port address (use 127.0.0.1:1080)"),
        });
    };
    let alive =
        std::net::TcpStream::connect_timeout(&proxy, std::time::Duration::from_millis(500)).is_ok();
    Some(Check {
        name: "warp proxy".to_owned(),
        ok: alive,
        detail: if alive {
            format!("SOCKS5 listener {proxy} accepts connections; relay TCP uses WARP MASQUE")
        } else {
            format!("{proxy} is configured but does not accept connections; start the WARP client")
        },
    })
}

/// Probes the OAuth userinfo host through the configured relays: a relay that
/// serves the API can still fail the first sign-in flow.
pub(super) fn oauth_check(config: &Config) -> Option<Check> {
    let timeout = config.timeout.min(8);
    let mut candidates = crate::relaylist::merged(config);
    if let Some(address) =
        crate::smartdns::relay_for(config, "daily-cloudcode-pa.googleapis.com", config.timeout)
    {
        let text = address.to_string();
        if !candidates.iter().any(|known| known == &text) {
            candidates.push(text);
        }
    }
    let checks = crate::route::oauth_ranked(config, &candidates, timeout);
    if checks.is_empty() {
        return None;
    }
    if let Some(ok) = checks.iter().find(|check| check.ok) {
        return Some(Check {
            name: "oauth".to_owned(),
            ok: true,
            detail: format!(
                "www.googleapis.com/oauth2/v2/userinfo answers via {} · {} ms",
                ok.ip, ok.latency_ms
            ),
        });
    }
    let failures: Vec<String> = checks
        .iter()
        .take(3)
        .map(|check| {
            format!(
                "{}: {}",
                check.ip,
                check
                    .error
                    .clone()
                    .unwrap_or_else(|| format!("HTTP {}", check.code))
            )
        })
        .collect();
    Some(Check {
        name: "oauth".to_owned(),
        ok: false,
        detail: format!(
            "no relay reached the OAuth userinfo endpoint ({})",
            failures.join("; ")
        ),
    })
}

/// Probes AICode/Mendel separately: a relay can serve the daily endpoint and
/// still have the newer Gemini 4 models refused by region inside TLS.
pub(super) fn aicode_check(config: &Config) -> Option<Check> {
    let timeout = config.timeout.min(8);
    let mut candidates = crate::relaylist::merged(config);
    if let Some(address) =
        crate::smartdns::relay_for(config, "aicode.googleapis.com", config.timeout)
    {
        let text = address.to_string();
        if !candidates.iter().any(|known| known == &text) {
            candidates.push(text);
        }
    }
    if candidates.is_empty() {
        return None;
    }
    let mut checks = crate::route::probe_all(&candidates, "aicode.googleapis.com", timeout);
    checks.sort_by_key(|check| (!check.ok, check.latency_ms));
    aicode_check_from(&checks)
}

fn aicode_check_from(checks: &[crate::egress::RelayCheck]) -> Option<Check> {
    checks.first()?;
    if let Some(ok) = checks.iter().find(|check| check.ok) {
        return Some(Check {
            name: "aicode".to_owned(),
            ok: true,
            detail: format!(
                "aicode.googleapis.com (AICode/Mendel) answers via {} · HTTP {} · {} ms",
                ok.ip, ok.code, ok.latency_ms
            ),
        });
    }
    let failures: Vec<String> = checks
        .iter()
        .take(3)
        .map(|check| {
            format!(
                "{}: {}",
                check.ip,
                check
                    .error
                    .clone()
                    .unwrap_or_else(|| format!("HTTP {}", check.code))
            )
        })
        .collect();
    Some(Check {
        name: "aicode".to_owned(),
        ok: false,
        detail: format!(
            "no relay reached AICode/Mendel (aicode.googleapis.com): {}; \
             Gemini 4 Neon/Carbon can be refused by region while daily models work",
            failures.join("; ")
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relay(ip: &str, ok: bool, code: u16, latency_ms: u128) -> crate::egress::RelayCheck {
        crate::egress::RelayCheck {
            ip: ip.to_owned(),
            code,
            latency_ms,
            ok,
            throttled: false,
            unsupported: false,
            refusal: crate::egress::Refusal::None,
            error: (!ok).then(|| "TLS connect error".to_owned()),
        }
    }

    #[test]
    fn aicode_check_reports_the_relay_that_answers_it() {
        let checks = vec![
            relay("2.2.2.2", false, 0, 0),
            relay("1.1.1.1", true, 404, 25),
        ];
        let check = aicode_check_from(&checks).expect("check");
        assert!(check.ok);
        assert_eq!(check.name, "aicode");
        assert!(check.detail.contains("1.1.1.1"));
        assert!(check.detail.contains("AICode/Mendel"));
    }

    #[test]
    fn aicode_check_names_the_model_layer_when_no_relay_answers() {
        let checks = vec![relay("2.2.2.2", false, 0, 0)];
        let check = aicode_check_from(&checks).expect("check");
        assert!(!check.ok);
        assert!(check.detail.contains("Gemini 4 Neon/Carbon"));
        let rows = crate::diagnosis::rows(std::slice::from_ref(&check));
        assert_eq!(rows[0].code, "aicode_path");
        assert_eq!(rows[0].zone, crate::diagnosis::Zone::Network);
        assert!(aicode_check_from(&[]).is_none());
    }

    #[test]
    fn a_bound_socket_that_drops_udp_is_named_as_delivery() {
        let check = local_dns_unanswered(
            "gemini.google.com",
            false,
            true,
            Some("Happ (Happ TUN Driver)"),
            None,
        );
        assert_eq!(check.name, "dns delivery");
        assert!(!check.ok);
        assert!(check.detail.contains("Happ"));
        assert!(check.detail.contains("loopback UDP/53"));
        let rows = crate::diagnosis::rows(std::slice::from_ref(&check));
        assert_eq!(rows[0].code, "dns_udp_delivery");
    }

    #[test]
    fn a_silent_foreground_relay_still_points_at_the_tunnel() {
        let check = local_dns_unanswered("gemini.google.com", false, false, Some("Happ"), None);
        assert_eq!(check.name, "local dns");
        assert!(check.detail.contains("Happ"));
        let rows = crate::diagnosis::rows(std::slice::from_ref(&check));
        assert_eq!(rows[0].code, "dns_rules");
    }

    #[test]
    fn a_control_answer_without_the_anchor_names_the_rules() {
        let check = local_dns_unanswered("gemini.google.com", true, true, None, None);
        assert_eq!(check.name, "local dns");
        assert!(check.detail.contains("no A record"));
        assert!(check.detail.contains("chai web"));
    }
}
