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
            "run `chai web` again and free port 53 if another process owns it",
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
        "agy" | "agy installs" => (
            "client_build",
            Zone::Client,
            "install the CLI, or fix `PATH` so chai finds the build you run",
        ),
        "patch" | "ide patch" => (
            "client_patch",
            Zone::Client,
            "`chai patch apply` patches every copy it finds",
        ),
        "model" => (
            "model_access",
            Zone::Account,
            "`chai check` makes one real request and names the class",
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
