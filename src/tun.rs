//! Detection of an active TUN or virtual default route.
//!
//! chai works through a VPN tunnel in the common case: the relay is reached
//! through whatever interface owns the default route. A TUN client can also
//! intercept DNS on loopback or rewrite TLS destinations by SNI, so naming
//! the active tunnel turns a silent timeout into an actionable diagnosis.
//!
//! A split tunnel never owns `0.0.0.0/0`: `sing-tun` and `sing-box`
//! auto-route can take `0.0.0.0/5` or `128.0.0.0/1` and more specific routes
//! while the default stays on the physical adapter. The split-route probe
//! names that adapter too, so the relay path is not mistaken for a direct one.

#[cfg(any(windows, test))]
use std::net::Ipv4Addr;

/// Returns a short label for the virtual interface owning the default route.
///
/// The label is the interface name on Unix and the adapter name plus
/// description on Windows. `None` means the default route is a physical
/// interface, the check is unsupported, or the probe itself failed.
pub(crate) fn detect() -> Option<String> {
    default_interface()
}

/// Reads the default-route interface and formats the platform label.
#[cfg(target_os = "macos")]
fn default_interface() -> Option<String> {
    let output = std::process::Command::new("route")
        .args(["-n", "get", "default"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_macos_interface(&text).filter(|label| is_tunnel_label(label))
}

#[cfg(target_os = "linux")]
fn default_interface() -> Option<String> {
    let route = std::fs::read_to_string("/proc/net/route").ok()?;
    let iface = parse_linux_default_interface(&route)?;
    let base = format!("/sys/class/net/{iface}");
    let tun = std::path::Path::new(&base).join("tun_flags").exists();
    let physical = std::path::Path::new(&base).join("device").exists();
    (tun || !physical).then_some(iface)
}

#[cfg(windows)]
fn default_interface() -> Option<String> {
    let script = "$r=Get-NetRoute -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue \
        | Sort-Object RouteMetric,InterfaceMetric | Select-Object -First 1; \
        if($r){$a=Get-NetAdapter -InterfaceIndex $r.InterfaceIndex -ErrorAction SilentlyContinue; \
        if($a -and $a.Status -eq 'Up' -and ($a.Virtual -eq $true -or $a.HardwareInterface -eq $false))\
        {Write-Output ($a.Name + '|' + $a.InterfaceDescription)}}";
    crate::resolver::powershell(script)
        .ok()
        .and_then(|text| parse_windows_adapter(&text))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn default_interface() -> Option<String> {
    None
}

/// Interface names that denote a tunnel or VPN adapter on macOS.
#[cfg(any(target_os = "macos", test))]
fn is_tunnel_label(label: &str) -> bool {
    let name = label.trim().to_ascii_lowercase();
    ["utun", "tun", "tap", "wg", "ppp", "ipsec"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

/// Extracts `interface: utun4` from `route -n get default` output.
#[cfg(any(target_os = "macos", test))]
fn parse_macos_interface(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case("interface")
            .then(|| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    })
}

/// Extracts the default-route interface from `/proc/net/route`.
///
/// The destination column is little-endian hex; a default route is
/// `00000000`. The first matching row is the one the kernel uses first.
#[cfg(any(target_os = "linux", test))]
fn parse_linux_default_interface(text: &str) -> Option<String> {
    for line in text.lines().skip(1) {
        let mut fields = line.split_whitespace();
        let iface = fields.next()?;
        let destination = fields.next()?;
        if destination == "00000000" {
            return Some(iface.to_owned());
        }
    }
    None
}

/// Extracts `Name|Description` from the PowerShell adapter probe.
#[cfg(any(windows, test))]
fn parse_windows_adapter(text: &str) -> Option<String> {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && line.contains('|'))?;
    let (name, description) = line.split_once('|')?;
    let name = name.trim();
    let description = description.trim();
    if description.is_empty() {
        Some(name.to_owned()).filter(|value| !value.is_empty())
    } else if name.is_empty() {
        Some(description.to_owned())
    } else {
        Some(format!("{name} ({description})"))
    }
}

/// Returns a label for a virtual adapter owning a low-prefix split route.
///
/// Only Windows currently probes for split routes; other platforms report a
/// full-tunnel default route or nothing.
pub(crate) fn split_route() -> Option<String> {
    split_route_impl()
}

#[cfg(windows)]
fn split_route_impl() -> Option<String> {
    let script = "$vpnRx='Wintun|WireGuard|Amnezia|Happ|OpenVPN|TAP-Windows|Tailscale|ZeroTier|\
        Proton|NordLynx|Mullvad|Surfshark|ExpressVPN|Windscribe|WARP|tun2proxy|sing-box|sing-tun|\\bVPN\\b'; \
        $vpn=@(Get-NetAdapter -ErrorAction SilentlyContinue | Where-Object {$_.Status -eq 'Up' -and \
        ($_.InterfaceType -in 23,131 -or \"$($_.Name) $($_.InterfaceDescription)\" -match $vpnRx)}); \
        foreach($a in $vpn){ $r=Get-NetRoute -InterfaceIndex $a.ifIndex -AddressFamily IPv4 \
        -PolicyStore ActiveStore -ErrorAction SilentlyContinue | Where-Object \
        {$_.DestinationPrefix -ne '224.0.0.0/4' -and ([int]($_.DestinationPrefix -split '/')[1]) -ge 1 \
        -and ([int]($_.DestinationPrefix -split '/')[1]) -le 5} | Sort-Object RouteMetric,InterfaceMetric \
        | Select-Object -First 1; if($r){Write-Output ($a.Name + '|' + $a.InterfaceDescription + '|' \
        + $r.DestinationPrefix); break} }";
    crate::resolver::powershell(script)
        .ok()
        .and_then(|text| parse_windows_split(&text))
}

#[cfg(not(windows))]
fn split_route_impl() -> Option<String> {
    None
}

/// True for a low-prefix IPv4 route that can replace the default route in a
/// split tunnel: prefix lengths 1 to 5, excluding the multicast block.
#[cfg(any(windows, test))]
fn is_split_prefix(address: Ipv4Addr, bits: u8) -> bool {
    (1..=5).contains(&bits) && !(address == Ipv4Addr::new(224, 0, 0, 0) && bits == 4)
}

/// Reads `Name|Description|DestinationPrefix` from the split-route probe.
#[cfg(any(windows, test))]
fn parse_windows_split(text: &str) -> Option<String> {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && line.matches('|').count() >= 2)?;
    let mut parts = line.splitn(3, '|');
    let name = parts.next()?.trim();
    let description = parts.next()?.trim();
    let prefix = parts.next()?.trim();
    let (address, bits) = prefix.split_once('/')?;
    let address = address.trim().parse::<Ipv4Addr>().ok()?;
    let bits = bits.trim().parse::<u8>().ok()?;
    if !is_split_prefix(address, bits) {
        return None;
    }
    let adapter = match (name.is_empty(), description.is_empty()) {
        (true, _) => return None,
        (false, true) => name.to_owned(),
        (false, false) => format!("{name} ({description})"),
    };
    Some(format!("{adapter} via {prefix}"))
}

/// Formats the detected tunnel for user-facing diagnostics.
pub(crate) fn describe() -> Option<String> {
    detect().map(|label| label.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_macos_tunnel_interface() {
        let text = "   route to: default\ninterface: utun4\n    gateway: fe80::1\n";
        assert_eq!(parse_macos_interface(text).as_deref(), Some("utun4"));
        assert!(is_tunnel_label("utun4"));
        assert!(is_tunnel_label("wg0"));
        assert!(!is_tunnel_label("en0"));
    }

    #[test]
    fn reads_the_linux_default_route() {
        let text = "Iface\tDestination\tGateway\tFlags\n\
                    eth0\t00000000\t0100A8C0\t0003\n\
                    tun0\t0000FEA9\t00000000\t0001\n";
        assert_eq!(parse_linux_default_interface(text).as_deref(), Some("eth0"));
        assert!(is_tunnel_label("tun0"));
        assert!(is_tunnel_label("wg0"));
    }

    #[test]
    fn keeps_the_windows_adapter_name_and_description() {
        assert_eq!(
            parse_windows_adapter("Happ|Happ TUN Driver\r\n").as_deref(),
            Some("Happ (Happ TUN Driver)")
        );
        assert_eq!(parse_windows_adapter("").as_deref(), None);
    }

    #[test]
    fn a_low_prefix_route_through_a_virtual_adapter_is_a_split_tunnel() {
        assert!(is_split_prefix(Ipv4Addr::UNSPECIFIED, 1));
        assert!(is_split_prefix(Ipv4Addr::UNSPECIFIED, 5));
        assert!(is_split_prefix(Ipv4Addr::new(128, 0, 0, 0), 1));
        assert!(is_split_prefix(Ipv4Addr::new(128, 0, 0, 0), 3));
        assert!(!is_split_prefix(Ipv4Addr::UNSPECIFIED, 0));
        assert!(!is_split_prefix(Ipv4Addr::UNSPECIFIED, 6));
        assert!(!is_split_prefix(Ipv4Addr::new(224, 0, 0, 0), 4));
        assert_eq!(
            parse_windows_split("sing_tun|sing-tun|0.0.0.0/5\r\n").as_deref(),
            Some("sing_tun (sing-tun) via 0.0.0.0/5")
        );
        assert_eq!(parse_windows_split("sing_tun|sing-tun|0.0.0.0/0"), None);
    }
}
