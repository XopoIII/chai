//! Extra relay addresses from a shared list.
//!
//! `relay_list` may point at an HTTPS URL or a local file. Every entry is
//! validated as a public IPv4 address, cached in the state directory, and
//! merged with the relays named in the config. A broken or empty list never
//! removes the addresses the user already has.

use std::net::Ipv4Addr;
use std::path::Path;
use std::process::ExitCode;

use crate::cli::Args;
use crate::config::Config;
use crate::ui::Style;

mod probe;
use probe::{check, scan};

/// Upper bound on relays taken from any source.
const MAX_RELAYS: usize = 8;

/// Upper bound on a downloaded list.
const MAX_BYTES: usize = 65_536;

/// Returns the configured relays followed by the cached list entries.
///
/// The installed service keeps its catalog in the system data directory, so a
/// user-level command reads that cache too instead of looking empty.
pub(crate) fn merged(config: &Config) -> Vec<String> {
    let mut all: Vec<String> = config.relays.clone();
    for directory in [crate::config::data_dir(), crate::config::system_data_dir()] {
        for address in cached_in(&directory) {
            if !all.iter().any(|known| known == &address) {
                all.push(address);
            }
        }
    }
    all.truncate(MAX_RELAYS);
    all
}

/// The merged list without the addresses a region rejection set aside.
///
/// Every path that starts a new connection uses this one: a candidate that is
/// known to answer with a region refusal is dropped before the first attempt
/// (unless the user named it with `relay =`), a relay Google refused by region
/// is not tried again until its entry expires, and a relay that failed in
/// earlier runs goes after the ones that answered.
pub(crate) fn live(config: &Config) -> Vec<String> {
    let candidates = crate::deny::filter(config, merged(config));
    crate::relaystats::rank(&crate::quarantine::live(&candidates))
}

/// Refreshes the list into a specific state directory; failures only warn.
pub(crate) fn sync_to(style: &Style, config: &Config, dir: &Path) -> Option<(char, String)> {
    let source = config.relay_list.as_deref()?;
    match fetch(style, source) {
        Ok(addresses) if addresses.is_empty() => {
            Some(('!', "the list has no usable IPv4 address".to_owned()))
        }
        Ok(addresses) => match store_in(dir, &addresses) {
            Ok(()) => Some(('o', format!("{} addresses from {source}", addresses.len()))),
            Err(error) => Some(('!', error)),
        },
        Err(error) => Some(('!', format!("keeping the cached list: {error}"))),
    }
}

/// Handles `chai relay list|update|scan|check`.
pub(crate) fn run(style: &Style, action: Option<&str>, args: &Args) -> ExitCode {
    let config = Config::load();
    match action.unwrap_or("list") {
        "list" => list(style, &config),
        "update" => update(style, &config, args.verbose),
        "scan" => scan(style, &config, args),
        "check" => check(style, &config, args),
        "add" => edit(style, &config, args, true),
        "remove" => edit(style, &config, args, false),
        "clear" => clear(style, args),
        other => {
            style.err("relay", &format!("unknown action: {other}"));
            style.hint("use list, update, scan, check, add, remove or clear");
            ExitCode::from(2)
        }
    }
}

/// Adds or removes one address and says what has to be restarted.
fn edit(style: &Style, config: &Config, args: &Args, add: bool) -> ExitCode {
    let Some(value) = args.relay_value.as_deref() else {
        style.err("relay", "a public IPv4 address is required");
        style.hint("chai relay add 45.91.138.24");
        return ExitCode::from(2);
    };
    let Some(address) = parse_relay(value) else {
        style.err("relay", &format!("{value} is not a public IPv4 address"));
        return ExitCode::from(2);
    };
    let mut relays = merged(config);
    if add {
        if relays.iter().any(|known| known == &address) {
            style.info("relay", &format!("{address} is already configured"));
            return ExitCode::SUCCESS;
        }
        relays.push(address.clone());
    } else {
        let before = relays.len();
        relays.retain(|known| known != &address);
        if relays.len() == before {
            style.warn("relay", &format!("{address} is not configured"));
            return ExitCode::from(1);
        }
    }
    let target = if crate::service::is_installed() {
        crate::config::system_config_path()
    } else {
        crate::config::config_path()
    };
    match crate::config::set_relays(&target, &relays) {
        Ok(()) => style.ok("relay", &format!("{address} · {}", target.display())),
        Err(error) => {
            style.warn(
                "relay",
                &format!("cannot write {}: {error}", target.display()),
            );
            let user = crate::config::config_path();
            if target == user {
                return ExitCode::from(1);
            }
            match crate::config::set_relays(&user, &relays) {
                Ok(()) => {
                    style.ok("relay", &format!("{address} · {}", user.display()));
                    style.hint("run `chai install` to copy the config into the service");
                }
                Err(error) => {
                    style.err("relay", &error.to_string());
                    return ExitCode::from(1);
                }
            }
        }
    }
    if crate::service::is_installed() {
        style.hint("apply it now: `chai service restart`");
    }
    ExitCode::SUCCESS
}

fn clear(style: &Style, args: &Args) -> ExitCode {
    if let Some(value) = args.relay_value.as_deref() {
        let Some(address) = parse_relay(value) else {
            style.err("relay", &format!("{value} is not a public IPv4 address"));
            return ExitCode::from(2);
        };
        crate::quarantine::clear_relay(&address);
        style.ok("relay", &format!("{address} will be tried again"));
        return ExitCode::SUCCESS;
    }
    let aside = crate::quarantine::aside();
    crate::quarantine::clear();
    if aside.is_empty() {
        style.info("relay", "nothing was set aside");
    } else {
        style.ok(
            "relay",
            &format!("{} address(es) will be tried again", aside.len()),
        );
    }
    ExitCode::SUCCESS
}

fn list(style: &Style, config: &Config) -> ExitCode {
    let relays = merged(config);
    let aside = crate::quarantine::aside();
    for relay in &relays {
        let stats = crate::relaystats::describe(relay);
        if let Some((_, seconds, reason)) = aside.iter().find(|(address, _, _)| address == relay) {
            style.warn(
                "relay",
                &format!(
                    "{relay} · set aside for {} min · {reason}",
                    seconds.div_ceil(60).max(1)
                ),
            );
            continue;
        }
        let text = stats.map_or_else(|| relay.clone(), |stats| format!("{relay} · {stats}"));
        style.info("relay", &text);
    }
    if relays.len() < 2 {
        style.hint("add a second address with `relay =` or `relay_list =`");
    }
    ExitCode::SUCCESS
}

fn update(style: &Style, config: &Config, verbose: bool) -> ExitCode {
    let Some(source) = config.relay_list.as_deref() else {
        style.warn("relay list", "relay_list is not set in the config");
        style.hint("add `relay_list = https://...` and run this again");
        return ExitCode::from(1);
    };
    match fetch(style, source) {
        Ok(addresses) if addresses.is_empty() => {
            style.err("relay list", "the list has no usable public IPv4 address");
            ExitCode::from(1)
        }
        Ok(addresses) => {
            if let Err(error) = store(&addresses) {
                style.err("relay list", &error);
                return ExitCode::from(1);
            }
            style.ok(
                "relay list",
                &format!("{} addresses saved", addresses.len()),
            );
            if verbose {
                style.info("list", &addresses.join(", "));
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            style.err("relay list", &error);
            ExitCode::from(1)
        }
    }
}

fn fetch(style: &Style, source: &str) -> Result<Vec<String>, String> {
    let text = read_text(style, source, "the relay list")?;
    Ok(text.lines().filter_map(parse_relay).collect())
}

/// Reads a list source: an HTTPS URL or a local path, with a size cap.
///
/// Shared with the provider list, which has the same shape and the same trust
/// rules: HTTPS or a local file, never plain HTTP.
pub(crate) fn read_text(style: &Style, source: &str, what: &str) -> Result<String, String> {
    let text = if source.starts_with("https://") {
        crate::ui::spin(style, &format!("downloading {what}"), || download(source))?
    } else if source.starts_with("http://") {
        return Err("only https URLs or local paths are accepted".to_owned());
    } else {
        std::fs::read_to_string(source).map_err(|error| format!("cannot read {source}: {error}"))?
    };
    if text.len() > MAX_BYTES {
        return Err(format!("{source} is larger than {MAX_BYTES} bytes"));
    }
    Ok(text)
}

fn download(url: &str) -> Result<String, String> {
    let output = std::process::Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--max-time",
            "15",
            "--noproxy",
            "*",
            url,
        ])
        .output()
        .map_err(|error| format!("cannot run curl: {error}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if error.is_empty() {
            "download failed".to_owned()
        } else {
            error
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Accepts one public IPv4 address per line; comments start with `#`.
pub(crate) fn parse_relay(line: &str) -> Option<String> {
    let value = line.split('#').next()?.trim();
    if value.is_empty() {
        return None;
    }
    let address: Ipv4Addr = value.parse().ok()?;
    if address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_multicast()
        || address.is_unspecified()
        || address.is_broadcast()
    {
        return None;
    }
    Some(address.to_string())
}

fn cached_in(directory: &Path) -> Vec<String> {
    std::fs::read_to_string(directory.join("relays.list")).map_or_else(
        |_| Vec::new(),
        |text| text.lines().filter_map(parse_relay).collect(),
    )
}

fn store(addresses: &[String]) -> Result<(), String> {
    store_in(&crate::config::data_dir(), addresses)
}

fn store_in(dir: &Path, addresses: &[String]) -> Result<(), String> {
    let path = dir.join("relays.list");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    let mut text = String::from("# chai relay list\n");
    for address in addresses.iter().take(MAX_RELAYS) {
        text.push_str(address);
        text.push('\n');
    }
    let temporary = path.with_extension("list.tmp");
    std::fs::write(&temporary, text)
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, &path)
        .map_err(|error| format!("cannot replace {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_are_accepted() {
        assert_eq!(
            parse_relay(" 45.131.64.204 # frankfurt"),
            Some("45.131.64.204".to_owned())
        );
        assert_eq!(parse_relay("127.0.0.1"), None);
        assert_eq!(parse_relay("10.0.0.1"), None);
        assert_eq!(parse_relay("192.168.1.1"), None);
        assert_eq!(parse_relay("169.254.1.1"), None);
        assert_eq!(parse_relay("0.0.0.0"), None);
        assert_eq!(parse_relay("example.com"), None);
        assert_eq!(parse_relay(""), None);
        assert_eq!(parse_relay("# only a comment"), None);
    }
}
