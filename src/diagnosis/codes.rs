//! The stable code, zone and advice for every doctor row.
//!
//! One table, so a new check cannot be added without saying what it means and
//! which layer owns it. Prefix arms cover the names that carry an address or a
//! count, such as `relay 45.91.138.24`.

use super::Zone;

/// The stable code, zone and advice for a row name.
pub(super) fn classify(name: &str) -> (&'static str, Zone, &'static str) {
    if let Some(found) = exact(name) {
        return found;
    }
    prefix(name)
}

/// Rows whose name is a fixed label.
#[expect(
    clippy::too_many_lines,
    reason = "one table keeps every code, zone and advice line visible at once"
)]
fn exact(name: &str) -> Option<(&'static str, Zone, &'static str)> {
    let found = match name {
        "relay region" => (
            "relay_region_refused",
            Zone::Network,
            "remove the address from `relay =`",
        ),
        "uplink" => (
            "uplink",
            Zone::Network,
            "no resolver answers; check the network first",
        ),
        "set aside" => (
            "relay_set_aside",
            Zone::Network,
            "`chai relay clear` tries the addresses again",
        ),
        "local dns" => (
            "dns_rules",
            Zone::Environment,
            "run `chai web` again; if a VPN/TUN is on, allow chai in its split-tunnel/per-app \
             list or free loopback UDP/53",
        ),
        "dns delivery" => (
            "dns_udp_delivery",
            Zone::Environment,
            "allow chai, agy and Antigravity in the VPN/WFP split-tunnel or per-app direct \
             list, or free loopback UDP/53",
        ),
        "dns path" => (
            "dns_path",
            Zone::Environment,
            "run `chai web --persist`, turn off browser secure DNS and check for IPv6 leaks",
        ),
        "oauth" => (
            "oauth_path",
            Zone::Network,
            "use another relay or check whether the network drops TLS to www.googleapis.com",
        ),
        "aicode" => (
            "aicode_path",
            Zone::Network,
            "use another relay for AICode/Mendel or test a Gemini 4 Neon/Carbon model; \
             daily and Claude models can still work on the same relay",
        ),
        "warp proxy" => (
            "warp_proxy",
            Zone::Network,
            "start the local WARP MASQUE SOCKS5 client or remove `warp_proxy =`",
        ),
        "tun" => (
            "tun_route",
            Zone::Environment,
            "if the VPN exit is refused, exclude chai's relay from the tunnel or use split-tunnel",
        ),
        "fake-ip tun" => (
            "fake_ip_tun",
            Zone::Environment,
            "exclude 198.18.0.0/15 from the tunnel's fake-ip pool, or pause the tunnel",
        ),
        "dns substituted" => (
            "dns_substituted",
            Zone::Environment,
            "another resolver or a DNS filter is substituting answers; turn it off or point \
             chai at a resolver that does not",
        ),
        "proxy env" => (
            "proxy_env",
            Zone::Environment,
            "the shell exports a proxy that is not running; start it or remove the variable",
        ),
        "registry proxy" => (
            "registry_proxy",
            Zone::Environment,
            "`chai doctor --fix` removes stale persistent proxy variables on Windows",
        ),
        "system proxy" => (
            "system_proxy",
            Zone::Environment,
            "a system PAC or proxy takes browsers off chai's DNS path; clear it if you did not \
             choose that path, or keep it deliberately - chai never edits WinINET",
        ),
        "dns policy" => (
            "gpo_dns",
            Zone::Environment,
            "Group Policy NRPT rules shadow chai's local rules; remove or exclude chai domains",
        ),
        "config perms" => (
            "config_perms",
            Zone::Environment,
            "`chai doctor --fix` tightens the config file to 0600",
        ),
        "other proxy" => (
            "foreign_proxy",
            Zone::Environment,
            "another tool owns AG_LS_PROXY; remove its block or chai's, not both",
        ),
        "hosts encoding" => (
            "hosts_encoding",
            Zone::Environment,
            "convert the hosts file to UTF-8; chai never rewrites a file it cannot read back",
        ),
        "smart dns" => (
            "smart_dns",
            Zone::Network,
            "the relay path keeps working; browser pages need a provider that answers from this network",
        ),
        "signature" => (
            "bundle_signature",
            Zone::Setup,
            "`chai patch restore` puts the original language server back",
        ),
        "resolver rules" => (
            "resolver_rules",
            Zone::Environment,
            "another tool owns these rules; `chai install` offers to clean them",
        ),
        "hosts" => (
            "hosts_pins",
            Zone::Environment,
            "`chai doctor --fix` comments the pins out after a yes",
        ),
        "other tools" => (
            "foreign_tools",
            Zone::Environment,
            "check what the other tool left behind; `chai doctor --fix` cleans chai's part",
        ),
        "journal" => (
            "unfinished_change",
            Zone::Setup,
            "`chai revert` restores the files the unfinished change touched",
        ),
        "service" => (
            "service",
            Zone::Service,
            "`chai service restart`, or `chai install` when the unit is missing",
        ),
        "proxy" => (
            "proxy",
            Zone::Service,
            "the loopback port is taken; change `proxy_port` and run `chai install`",
        ),
        "curl" => (
            "setup",
            Zone::Setup,
            "install curl: relay and model checks need it",
        ),
        "config" => ("setup", Zone::Setup, "`chai install` writes it"),
        "CLOUD_CODE_URL" => (
            "setup",
            Zone::Setup,
            "an endpoint named here overrides the config; unset it to use the file",
        ),
        "agy" => (
            "client_build",
            Zone::Client,
            "install the CLI, or fix `PATH` so chai finds the build you run",
        ),
        "agy installs" => (
            "client_duplicates",
            Zone::Client,
            "remove the stale copy or put the build you run first in `PATH`; \
             `chai patch apply` patches every copy",
        ),
        "patch" | "ide patch" => (
            "client_patch",
            Zone::Client,
            "`chai patch apply` patches every copy it finds; `chai update` when a build has no signature",
        ),
        "model" => (
            "model_access",
            Zone::Account,
            "`chai check` makes one real request and names the class",
        ),
        "antigravity logs" => (
            "client_logs",
            Zone::Client,
            "read the newest log verdict: fix the client gate, network or account layer it names",
        ),
        "updates" => (
            "auto_update",
            Zone::Setup,
            "run `chai update`; set `auto_update = yes` in the system config or run `chai install`",
        ),
        _ => return None,
    };
    Some(found)
}

/// Rows whose name carries an address or a count.
///
/// Prefix matching keeps the code independent of the value inside the name.
fn prefix(name: &str) -> (&'static str, Zone, &'static str) {
    match name {
        _ if name.starts_with("relay ") => (
            "relay_probe",
            Zone::Network,
            "`chai relay update` refreshes the list; `chai relay add` pins an address",
        ),
        _ if name.starts_with("browser") => (
            "browser",
            Zone::Environment,
            "`chai web` writes the rules the browser needs",
        ),
        _ => ("other", Zone::Unknown, ""),
    }
}
