//! Relay choice asked during `chai install` and `chai update`.
//!
//! Free public Smart DNS relays are opt-in: the default answer is "no", and an
//! explicit choice writes `smart_dns` and `smart_dns_fallback` to the active
//! config. A user with a relay of their own can enter its public IPv4
//! address(es) here. The choice is written to the user's config before
//! elevation and forwarded to the elevated copy, which applies it to the
//! system config the service reads.

use std::io::{IsTerminal, Write};
use std::path::Path;

use crate::cli::Args;
use crate::config;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RelaySetup {
    Keep,
    NoFree,
    Free,
    Own {
        addresses: Vec<String>,
        fallback: bool,
    },
}

impl RelaySetup {
    /// Hidden arguments that carry this choice to the elevated copy.
    pub(crate) fn forwarded_args(&self) -> Vec<String> {
        match self {
            RelaySetup::Keep => Vec::new(),
            RelaySetup::NoFree => vec!["--relay-choice=off".to_owned()],
            RelaySetup::Free => vec!["--relay-choice=free".to_owned()],
            RelaySetup::Own {
                addresses,
                fallback,
            } => vec![
                format!(
                    "--relay-choice={}",
                    if *fallback { "own-fallback" } else { "own" }
                ),
                format!("--relay={}", addresses.join(",")),
            ],
        }
    }

    /// Reads a choice forwarded through `--relay-choice`.
    fn from_args(args: &Args) -> Result<Option<Self>, String> {
        let Some(choice) = args.relay_choice.as_deref() else {
            return Ok(None);
        };
        let setup = match choice {
            "keep" => RelaySetup::Keep,
            "off" => RelaySetup::NoFree,
            "free" => RelaySetup::Free,
            "own" | "own-fallback" => {
                let addresses = args
                    .relay
                    .as_deref()
                    .and_then(parse_relay_list)
                    .ok_or_else(|| "the forwarded relay choice has no addresses".to_owned())?;
                RelaySetup::Own {
                    addresses,
                    fallback: choice == "own-fallback",
                }
            }
            other => return Err(format!("unknown relay choice: {other}")),
        };
        Ok(Some(setup))
    }
}

/// True when a relay question may be asked in this invocation.
fn prompt_allowed(args: &Args) -> bool {
    std::io::stdin().is_terminal() && (args.prompt_relay || !args.yes)
}

/// Asks how the service should reach the AI hosts.
pub(crate) fn choose(args: &Args) -> Result<RelaySetup, String> {
    if let Some(setup) = RelaySetup::from_args(args)? {
        return Ok(setup);
    }
    if crate::service::is_installed() && args.relay.is_some() {
        return Err(
            "the service is already installed; change relays with `chai relay add`".to_owned(),
        );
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
    if !prompt_allowed(args) {
        return Ok(RelaySetup::Keep);
    }
    loop {
        print!(
            "  How should chai reach the AI hosts?\n\
             \x20   1. Do not use free public relays (default)\n\
             \x20   2. Free public relays via Smart DNS\n\
             \x20   3. My own relay with free Smart DNS as fallback\n\
             \x20   4. My own relay only\n\
             \x20   5. Configure later\n\
             \x20 Choose [1]: "
        );
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        if std::io::stdin().read_line(&mut answer).is_err() {
            return Ok(RelaySetup::Keep);
        }
        match answer.trim() {
            "" | "1" => return Ok(RelaySetup::NoFree),
            "2" => return Ok(RelaySetup::Free),
            "5" => return Ok(RelaySetup::Keep),
            "3" | "4" => {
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
                    fallback: answer.trim() == "3",
                });
            }
            _ => println!("  enter 1, 2, 3, 4 or 5"),
        }
    }
}

/// Asks whether the service should use free public Smart DNS relays.
///
/// Returns `None` when the question is skipped (non-interactive, already
/// answered by an elevated copy, or no `--yes` override in a menu action).
pub(crate) fn ask_free(args: &Args) -> Result<Option<bool>, String> {
    if let Some(setup) = RelaySetup::from_args(args)? {
        return Ok(match setup {
            RelaySetup::Free => Some(true),
            RelaySetup::NoFree => Some(false),
            RelaySetup::Own { fallback, .. } => Some(fallback),
            RelaySetup::Keep => None,
        });
    }
    if !prompt_allowed(args) {
        return Ok(None);
    }
    print!("  Use free public relays via Smart DNS? [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).is_err() {
        return Ok(None);
    }
    Ok(Some(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    )))
}

/// Hidden argument that carries a free-relay answer to the elevated copy.
pub(crate) fn free_arg(free: bool) -> String {
    format!("--relay-choice={}", if free { "free" } else { "off" })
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
pub(crate) fn apply(home: &Path, setup: &RelaySetup) -> Result<Option<String>, String> {
    apply_to(&super::user_config_path(home), setup)
}

/// Writes the choice into one config file; `None` when untouched.
pub(crate) fn apply_to(path: &Path, setup: &RelaySetup) -> Result<Option<String>, String> {
    match setup {
        RelaySetup::Keep => Ok(None),
        RelaySetup::NoFree => {
            config::set_smart_dns(path, false, false)
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            Ok(Some("free public relays off".to_owned()))
        }
        RelaySetup::Free => {
            config::set_relays(path, &[])
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            config::set_smart_dns(path, true, true)
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            Ok(Some("free public relays via Smart DNS".to_owned()))
        }
        RelaySetup::Own {
            addresses,
            fallback,
        } => {
            config::set_relays(path, addresses)
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            config::set_smart_dns(path, *fallback, *fallback)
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

/// Enables or disables free public relays without touching configured relays.
pub(crate) fn apply_free(path: &Path, free: bool) -> Result<String, String> {
    config::set_smart_dns(path, free, free)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    Ok(if free {
        "free public relays via Smart DNS".to_owned()
    } else {
        "free public relays off".to_owned()
    })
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

    fn write_config(home: &Path, text: &str) {
        let path = home.join(".config/chai/config.conf");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("config dir");
        std::fs::write(&path, text).expect("config");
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
    fn the_default_choice_turns_free_relays_off_and_keeps_own_relays() {
        let home = temp_home("off");
        write_config(
            &home,
            "relay = 45.91.138.24\nsmart_dns = yes\nsmart_dns_fallback = yes\n",
        );
        let detail = apply(&home, &RelaySetup::NoFree)
            .expect("apply")
            .expect("detail");
        assert!(detail.contains("off"), "{detail}");
        let path = home.join(".config/chai/config.conf");
        let config = config::Config::parse(&std::fs::read_to_string(&path).expect("read"));
        assert_eq!(config.relays, vec!["45.91.138.24"]);
        assert!(!config.smart_dns);
        assert!(!config.smart_dns_fallback);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_free_choice_clears_own_relays_and_enables_smart_dns() {
        let home = temp_home("free");
        write_config(&home, "relay = 45.91.138.24\nsmart_dns = no\n");
        let detail = apply(&home, &RelaySetup::Free)
            .expect("apply")
            .expect("detail");
        assert!(detail.contains("free public relays"), "{detail}");
        let path = home.join(".config/chai/config.conf");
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

    #[test]
    fn apply_free_keeps_the_relay_line() {
        let home = temp_home("free-only");
        write_config(&home, "relay = 45.91.138.24\nsmart_dns = yes\n");
        let path = home.join(".config/chai/config.conf");
        apply_free(&path, false).expect("off");
        let config = config::Config::parse(&std::fs::read_to_string(&path).expect("read"));
        assert_eq!(config.relays, vec!["45.91.138.24"]);
        assert!(!config.smart_dns);
        assert!(!config.smart_dns_fallback);
        apply_free(&path, true).expect("on");
        let config = config::Config::parse(&std::fs::read_to_string(&path).expect("read"));
        assert_eq!(config.relays, vec!["45.91.138.24"]);
        assert!(config.smart_dns);
        assert!(config.smart_dns_fallback);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn forwarded_free_answers_skip_the_question() {
        let on = Args {
            relay_choice: Some("free".to_owned()),
            ..Args::default()
        };
        assert_eq!(ask_free(&on).expect("on"), Some(true));
        let off = Args {
            relay_choice: Some("off".to_owned()),
            ..Args::default()
        };
        assert_eq!(ask_free(&off).expect("off"), Some(false));
        let silent = Args {
            yes: true,
            ..Args::default()
        };
        assert_eq!(ask_free(&silent).expect("silent"), None);
    }

    #[test]
    fn a_forwarded_choice_is_read_without_prompting() {
        let args = Args {
            relay_choice: Some("own".to_owned()),
            relay: Some("45.91.138.24, 91.218.247.249".to_owned()),
            ..Args::default()
        };
        let setup = RelaySetup::from_args(&args)
            .expect("parse")
            .expect("choice");
        assert_eq!(
            setup,
            RelaySetup::Own {
                addresses: vec!["45.91.138.24".to_owned(), "91.218.247.249".to_owned()],
                fallback: false,
            }
        );
        assert_eq!(
            setup.forwarded_args(),
            vec![
                "--relay-choice=own".to_owned(),
                "--relay=45.91.138.24,91.218.247.249".to_owned(),
            ]
        );
    }
}
