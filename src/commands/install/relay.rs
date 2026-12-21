//! Relay choice asked during `chai install`.
//!
//! The default path uses the public Smart DNS providers. A user with a relay
//! of their own can enter its public IPv4 address(es) here; the choice is
//! written to the user's config before elevation so the system copy inherits
//! it. An installed service keeps its config; relay changes then go through
//! `chai relay`.

use std::io::{IsTerminal, Write};
use std::path::Path;

use crate::cli::Args;
use crate::config;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RelaySetup {
    Keep,
    Free,
    Own {
        addresses: Vec<String>,
        fallback: bool,
    },
}

/// Asks how the service should reach the AI hosts.
pub(super) fn choose(args: &Args) -> Result<RelaySetup, String> {
    if crate::service::is_installed() {
        if args.relay.is_some() {
            return Err(
                "the service is already installed; change relays with `chai relay add`".to_owned(),
            );
        }
        return Ok(RelaySetup::Keep);
    }
    if let Some(value) = args.relay.as_deref() {
        let addresses = parse_relay_list(value).ok_or_else(|| {
            format!("--relay expects comma-separated public IPv4 addresses: {value}")
        })?;
        return Ok(RelaySetup::Own {
            addresses,
            fallback: true,
        });
    }
    if args.yes || !std::io::stdin().is_terminal() {
        return Ok(RelaySetup::Keep);
    }
    loop {
        print!(
            "  How should chai reach the AI hosts?\n\
             \x20   1. Free public relays via Smart DNS (default)\n\
             \x20   2. My own relay with free Smart DNS as fallback\n\
             \x20   3. My own relay only\n\
             \x20   4. Configure later\n\
             \x20 Choose [1]: "
        );
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        if std::io::stdin().read_line(&mut answer).is_err() {
            return Ok(RelaySetup::Keep);
        }
        match answer.trim() {
            "" | "1" => return Ok(RelaySetup::Free),
            "4" => return Ok(RelaySetup::Keep),
            "2" | "3" => {
                print!("  Relay IPv4 address(es), comma-separated: ");
                let _ = std::io::stdout().flush();
                let mut value = String::new();
                if std::io::stdin().read_line(&mut value).is_err() {
                    return Ok(RelaySetup::Keep);
                }
                let Some(addresses) = parse_relay_list(&value) else {
                    println!("  enter public IPv4 addresses, for example 45.91.138.24");
                    continue;
                };
                return Ok(RelaySetup::Own {
                    addresses,
                    fallback: answer.trim() == "2",
                });
            }
            _ => println!("  enter 1, 2, 3 or 4"),
        }
    }
}

/// Comma-separated public IPv4 addresses, without duplicates.
fn parse_relay_list(value: &str) -> Option<Vec<String>> {
    let mut addresses: Vec<String> = Vec::new();
    for part in value.split(',') {
        let address = crate::relaylist::parse_relay(part.trim())?;
        if !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    (!addresses.is_empty()).then_some(addresses)
}

/// Writes the choice into the invoking user's config; `None` when untouched.
pub(super) fn apply(home: &Path, setup: &RelaySetup) -> Result<Option<String>, String> {
    let path = super::user_config_path(home);
    match setup {
        RelaySetup::Keep => Ok(None),
        RelaySetup::Free => {
            config::set_relays(&path, &[])
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            config::set_smart_dns(&path, true, true)
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            Ok(Some("free public relays via Smart DNS".to_owned()))
        }
        RelaySetup::Own {
            addresses,
            fallback,
        } => {
            config::set_relays(&path, addresses)
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            config::set_smart_dns(&path, *fallback, *fallback)
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            let suffix = if *fallback {
                "with Smart DNS fallback"
            } else {
                "only"
            };
            Ok(Some(format!("own relay {} {suffix}", addresses.join(", "))))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(name: &str) -> std::path::PathBuf {
        let home = std::env::temp_dir().join(format!(
            "chai-install-relay-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos())
        ));
        std::fs::create_dir_all(&home).expect("temp home");
        home
    }

    #[test]
    fn a_relay_list_accepts_public_ipv4_and_rejects_the_rest() {
        let parsed = parse_relay_list("45.91.138.24, 91.218.247.249,45.91.138.24").expect("list");
        assert_eq!(parsed, vec!["45.91.138.24", "91.218.247.249"]);
        assert_eq!(parse_relay_list("127.0.0.1"), None);
        assert_eq!(parse_relay_list("not-an-ip"), None);
        assert_eq!(parse_relay_list(""), None);
    }

    #[test]
    fn the_free_choice_clears_own_relays_and_enables_smart_dns() {
        let home = temp_home("free");
        let path = home.join(".config/chai/config.conf");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("config dir");
        std::fs::write(&path, "relay = 45.91.138.24\nsmart_dns = no\n").expect("config");
        let detail = apply(&home, &RelaySetup::Free)
            .expect("apply")
            .expect("detail");
        assert!(detail.contains("free public relays"), "{detail}");
        let config = config::Config::parse(&std::fs::read_to_string(&path).expect("read"));
        assert_eq!(config.relays, Vec::<String>::new());
        assert!(config.smart_dns);
        assert!(config.smart_dns_fallback);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn an_own_relay_is_written_with_or_without_smart_dns_fallback() {
        let home = temp_home("own");
        let setup = RelaySetup::Own {
            addresses: vec!["45.91.138.24".to_owned()],
            fallback: false,
        };
        apply(&home, &setup).expect("apply");
        let path = home.join(".config/chai/config.conf");
        let config = config::Config::parse(&std::fs::read_to_string(&path).expect("read"));
        assert_eq!(config.relays, vec!["45.91.138.24"]);
        assert!(!config.smart_dns);
        assert!(!config.smart_dns_fallback);
        let with_fallback = RelaySetup::Own {
            addresses: vec!["45.91.138.24".to_owned()],
            fallback: true,
        };
        apply(&home, &with_fallback).expect("apply");
        let config = config::Config::parse(&std::fs::read_to_string(&path).expect("read"));
        assert_eq!(config.relays, vec!["45.91.138.24"]);
        assert!(config.smart_dns);
        assert!(config.smart_dns_fallback);
        let _ = std::fs::remove_dir_all(&home);
    }
}
