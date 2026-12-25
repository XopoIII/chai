//! Opt-in Windows TUN bypass for relay and Smart DNS addresses.
//!
//! A TUN client owns `0.0.0.0/0`, so chai's relay connections can be sniffed
//! by SNI and sent through the VPN exit. With `tun_bypass = yes` the service
//! pins a host route for every active relay, Smart DNS provider and `DoH`
//! bootstrap through the physical default gateway. Routes live in the active
//! store only, are tracked in a state file and are removed when the tunnel,
//! the option or the service goes away.

#[cfg(any(windows, test))]
use std::net::Ipv4Addr;
#[cfg(windows)]
use std::path::PathBuf;

#[cfg(any(windows, test))]
use std::fmt::Write as _;

use crate::config::Config;
use crate::ui::Style;

#[cfg(windows)]
const STATE_FILE: &str = "tun-routes.tsv";

/// One bypass route pinned to the physical gateway.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct Route {
    address: String,
    interface: String,
    next_hop: String,
}

/// Every state file a service or elevated command may have written.
#[cfg(windows)]
fn state_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for directory in [crate::config::data_dir(), crate::config::system_data_dir()] {
        let path = directory.join(STATE_FILE);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// The addresses that should stay outside the tunnel, sorted and unique.
#[cfg(any(windows, test))]
fn desired_addresses(relay_addresses: &[String], config: &Config) -> Vec<String> {
    let mut all = Vec::new();
    let mut candidates: Vec<String> = relay_addresses.to_vec();
    if config.smart_dns || config.smart_dns_fallback {
        candidates.extend(crate::smartdns::provider_addresses(config));
        candidates.extend(crate::smartdns::doh_bootstraps());
    }
    for address in candidates {
        if let Some(valid) = crate::relaylist::parse_relay(&address)
            && !all.contains(&valid)
        {
            all.push(valid);
        }
    }
    all.sort();
    all
}

#[cfg(any(windows, test))]
fn parse_state(text: &str) -> Vec<Route> {
    let mut routes = Vec::new();
    for line in text.lines() {
        let mut fields = line.split('\t');
        let (Some(address), Some(interface), Some(next_hop)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let Some(address) = crate::relaylist::parse_relay(address) else {
            continue;
        };
        if interface.is_empty() || !interface.chars().all(|ch| ch.is_ascii_digit()) {
            continue;
        }
        let Ok(next_hop) = next_hop.trim().parse::<Ipv4Addr>() else {
            continue;
        };
        if next_hop.is_unspecified() {
            continue;
        }
        routes.push(Route {
            address,
            interface: interface.to_owned(),
            next_hop: next_hop.to_string(),
        });
    }
    routes
}

#[cfg(any(windows, test))]
fn render_state(routes: &[Route]) -> String {
    let mut text = String::new();
    for route in routes {
        let _ = writeln!(
            text,
            "{}\t{}\t{}",
            route.address, route.interface, route.next_hop
        );
    }
    text
}

#[cfg(windows)]
fn load_routes() -> Vec<Route> {
    let mut all = Vec::new();
    for path in state_paths() {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        for route in parse_state(&text) {
            if !all.contains(&route) {
                all.push(route);
            }
        }
    }
    all
}

#[cfg(windows)]
fn save_routes(routes: &[Route]) -> Result<(), String> {
    let path = crate::config::data_dir().join(STATE_FILE);
    if let Some(parent) = path.parent() {
        crate::config::private_dir(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    crate::atomic::write_atomic(&path, render_state(routes).as_bytes())
}

/// Removes every tracked state file after the routes were removed.
#[cfg(windows)]
fn clear_state() {
    for path in state_paths() {
        let _ = std::fs::remove_file(path);
    }
}

/// Builds the PowerShell script that applies the route differences.
#[cfg(any(windows, test))]
fn route_script(add: &[Route], remove: &[Route]) -> String {
    let mut script = String::from("$ErrorActionPreference='Stop'; ");
    for route in remove {
        let _ = write!(
            script,
            "Remove-NetRoute -DestinationPrefix '{}/32' -InterfaceIndex {} -NextHop '{}' \
             -PolicyStore ActiveStore -Confirm:$false -ErrorAction SilentlyContinue; ",
            route.address, route.interface, route.next_hop
        );
    }
    for route in add {
        let _ = write!(
            script,
            "New-NetRoute -DestinationPrefix '{}/32' -InterfaceIndex {} -NextHop '{}' \
             -RouteMetric 1 -PolicyStore ActiveStore -ErrorAction Stop; ",
            route.address, route.interface, route.next_hop
        );
    }
    script
}

#[cfg(any(windows, test))]
fn parse_gateway(text: &str) -> Option<(String, String)> {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| line.contains('|'))?;
    let (next_hop, interface) = line.split_once('|')?;
    let next_hop = next_hop.trim();
    let interface = interface.trim();
    let parsed = next_hop.parse::<Ipv4Addr>().ok()?;
    if parsed.is_unspecified() || interface.is_empty() {
        return None;
    }
    if !interface.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    Some((parsed.to_string(), interface.to_owned()))
}

/// Tracks the bypass routes on the running service.
///
/// Off Windows or without `tun_bypass`, this is a no-op. With the option on,
/// it reconciles the active routes every time the relay set or tunnel state
/// changes; failures are reported but never stop the proxy.
pub(crate) fn maintain(style: &Style, config: &Config, relay_addresses: &[String]) {
    #[cfg(windows)]
    maintain_windows(style, config, relay_addresses);
    #[cfg(not(windows))]
    {
        let _ = (style, config, relay_addresses);
    }
}

#[cfg(windows)]
fn maintain_windows(style: &Style, config: &Config, relay_addresses: &[String]) {
    let saved = load_routes();
    let active = config.tun_bypass
        && (crate::tun::detect().is_some() || crate::tun::split_route().is_some());
    if !active {
        if !saved.is_empty() {
            remove_all(style, &saved);
        }
        return;
    }
    let Some((next_hop, interface)) = physical_gateway() else {
        if !saved.is_empty() {
            style.warn(
                "tun route",
                "no physical default gateway found; keeping the current bypass routes",
            );
        }
        return;
    };
    let target: Vec<Route> = desired_addresses(relay_addresses, config)
        .into_iter()
        .map(|address| Route {
            address,
            interface: interface.clone(),
            next_hop: next_hop.clone(),
        })
        .collect();
    if target == saved {
        return;
    }
    let remove: Vec<Route> = saved
        .iter()
        .filter(|route| !target.contains(route))
        .cloned()
        .collect();
    let add: Vec<Route> = target
        .iter()
        .filter(|route| !saved.contains(route))
        .cloned()
        .collect();
    if add.is_empty() && remove.is_empty() {
        return;
    }
    match crate::resolver::powershell(&route_script(&add, &remove)) {
        Ok(_) => {
            if let Err(error) = save_routes(&target) {
                style.warn("tun route", &error);
            }
            if target.is_empty() {
                style.info("tun route", "bypass routes removed");
            } else {
                style.info(
                    "tun route",
                    &format!(
                        "{} address(es) bypass the tunnel via {next_hop} (interface {interface})",
                        target.len()
                    ),
                );
            }
        }
        Err(error) => style.warn(
            "tun route",
            &format!("cannot update bypass routes: {error}"),
        ),
    }
}

#[cfg(windows)]
fn physical_gateway() -> Option<(String, String)> {
    let script = "$r=Get-NetRoute -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue \
        | Where-Object {$_.NextHop -ne '0.0.0.0'} | Sort-Object RouteMetric,InterfaceMetric; \
        foreach($x in @($r)){ $a=Get-NetAdapter -InterfaceIndex $x.InterfaceIndex \
        -ErrorAction SilentlyContinue; if($a -and $a.Status -eq 'Up' -and $a.HardwareInterface -eq $true)\
        {Write-Output ($x.NextHop + '|' + $x.InterfaceIndex); break}}";
    crate::resolver::powershell(script)
        .ok()
        .and_then(|text| parse_gateway(&text))
}

#[cfg(windows)]
fn remove_all(style: &Style, routes: &[Route]) {
    match crate::resolver::powershell(&route_script(&[], routes)) {
        Ok(_) => {
            clear_state();
            style.info(
                "tun route",
                &format!("{} bypass route(s) removed", routes.len()),
            );
        }
        Err(error) => style.warn(
            "tun route",
            &format!("cannot remove bypass routes: {error}"),
        ),
    }
}

/// Removes every tracked bypass route before the service or install goes away.
pub(crate) fn cleanup(style: &Style) {
    #[cfg(windows)]
    {
        let saved = load_routes();
        if !saved.is_empty() {
            remove_all(style, &saved);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = style;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(address: &str) -> Route {
        Route {
            address: address.to_owned(),
            interface: "12".to_owned(),
            next_hop: "192.168.1.1".to_owned(),
        }
    }

    #[test]
    fn state_round_trips_and_rejects_bad_rows() {
        let routes = vec![route("45.91.138.24"), route("153.80.200.170")];
        let text = render_state(&routes);
        assert_eq!(parse_state(&text), routes);
        let broken = "not-an-ip\t12\t192.168.1.1\n45.91.138.24\tbad\t192.168.1.1\n\
                      45.91.138.24\t12\t0.0.0.0\n";
        assert_eq!(parse_state(broken).len(), 0);
    }

    #[test]
    fn the_script_removes_old_routes_before_adding_new_ones() {
        let script = route_script(&[route("45.91.138.24")], &[route("5.6.7.8")]);
        let remove_at = script.find("Remove-NetRoute").expect("remove");
        let add_at = script.find("New-NetRoute").expect("add");
        assert!(remove_at < add_at);
        assert!(script.contains("'45.91.138.24/32'"));
        assert!(script.contains("-PolicyStore ActiveStore"));
    }

    #[test]
    fn the_physical_gateway_parser_rejects_loopback_and_junk() {
        assert_eq!(
            parse_gateway("192.168.1.1|12\n"),
            Some(("192.168.1.1".to_owned(), "12".to_owned()))
        );
        assert_eq!(parse_gateway("0.0.0.0|12"), None);
        assert_eq!(parse_gateway("192.168.1.1|x"), None);
        assert_eq!(parse_gateway(""), None);
    }

    #[test]
    fn desired_addresses_include_relays_providers_and_doh_bootstraps() {
        let config = Config {
            smart_dns: true,
            ..Config::default()
        };
        let addresses = desired_addresses(&["45.91.138.24".to_owned()], &config);
        assert!(addresses.iter().any(|address| address == "45.91.138.24"));
        assert!(addresses.iter().any(|address| address == "153.80.200.170"));
        assert!(addresses.iter().any(|address| address == "217.144.190.216"));
    }
}
