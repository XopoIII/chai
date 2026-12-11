//! Smart DNS providers: the built-in set and a versioned list that can move.
//!
//! Providers rotate their addresses, and a binary release is a bad way to
//! follow that. `providers_list` points at a file or an HTTPS URL with the same
//! one-address-per-line format, and the header names the format version so a
//! future file is rejected instead of misread. The built-in list stays as the
//! fallback: a broken or empty list never removes the providers a user already
//! has.

use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::ui::Style;

/// Header every list must carry; the number is the format version.
pub(crate) const HEADER: &str = "# chipai providers v1";

/// Providers that ship with the binary, in preference order.
pub(crate) const BUILTIN: &[(&str, &str)] = &[
    ("Pereval (US)", "153.80.200.170"),
    ("GeoHide EU", "143.20.64.192"),
    ("GeoHide EU", "5.175.161.40"),
    ("GeoHide US", "192.255.159.240"),
    ("GeoHide US", "107.175.76.134"),
    ("Malw.link", "179.254.166.171"),
    ("Malw.link", "95.216.204.218"),
    ("GeoHide", "193.233.112.88"),
    ("Comss.one", "212.109.195.93"),
    ("Dagami", "48.102.213.179"),
    ("DNS-AI", "45.151.102.219"),
    ("MagicDNS", "217.144.190.216"),
];

/// Upper bound on a list; a larger file is not a provider list.
const MAX_BYTES: usize = 16_384;

/// Upper bound on merged providers.
const MAX_PROVIDERS: usize = 32;

/// Where a downloaded list is cached.
fn cache_path() -> PathBuf {
    crate::config::data_dir().join("providers.txt")
}

/// Built-in providers followed by the cached list, addresses only.
pub(crate) fn addresses() -> Vec<String> {
    let mut all: Vec<String> = BUILTIN
        .iter()
        .map(|(_, address)| (*address).to_owned())
        .collect();
    for address in cached() {
        if !all.iter().any(|known| known == &address) {
            all.push(address);
        }
    }
    all.truncate(MAX_PROVIDERS);
    all
}

/// The provider name for an address, or `custom` when the list supplied it.
pub(crate) fn builtin_name(address: &str) -> &'static str {
    BUILTIN
        .iter()
        .find(|(_, known)| *known == address)
        .map_or("custom", |(name, _)| *name)
}

/// Parses a list, rejecting a format this binary does not understand.
pub(crate) fn parse(text: &str) -> Result<Vec<String>, String> {
    if text.len() > MAX_BYTES {
        return Err(format!("the list is larger than {MAX_BYTES} bytes"));
    }
    let mut seen_header = false;
    let mut addresses = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(version) = line.strip_prefix("# chipai providers v") {
            let number: u32 = version
                .trim()
                .parse()
                .map_err(|_| "the list header has no version number".to_owned())?;
            if number > 1 {
                return Err(format!(
                    "the list uses format v{number}; this chipai reads v1 — update chipai"
                ));
            }
            seen_header = true;
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let Some(address) = crate::relaylist::parse_relay(line) else {
            return Err(format!("{line} is not a public IPv4 address"));
        };
        if !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    if !seen_header {
        return Err(format!("the list has no `{HEADER}` header"));
    }
    Ok(addresses)
}

/// Refreshes the cached list into a state directory; failures only warn.
pub(crate) fn sync_to(style: &Style, config: &Config, dir: &Path) -> Option<(char, String)> {
    let source = config.providers_list.as_deref()?;
    match fetch(style, source) {
        Ok(addresses) if addresses.is_empty() => {
            Some(('!', "the provider list has no usable address".to_owned()))
        }
        Ok(addresses) => match store_in(dir, &addresses) {
            Ok(()) => Some(('o', format!("{} providers from {source}", addresses.len()))),
            Err(error) => Some(('!', error)),
        },
        Err(error) => Some(('!', format!("keeping the cached providers: {error}"))),
    }
}

/// Reads the source and parses it.
fn fetch(style: &Style, source: &str) -> Result<Vec<String>, String> {
    let text = crate::relaylist::read_text(style, source, "the provider list")?;
    parse(&text)
}

/// Loads the cached addresses; a missing or broken file is empty state.
fn cached() -> Vec<String> {
    std::fs::read_to_string(cache_path())
        .ok()
        .and_then(|text| parse(&text).ok())
        .unwrap_or_default()
}

/// Stores a list in a state directory, atomically.
fn store_in(dir: &Path, addresses: &[String]) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let mut text = String::from(HEADER);
    text.push('\n');
    for address in addresses {
        text.push_str(address);
        text.push('\n');
    }
    let path = dir.join("providers.txt");
    let temporary = path.with_extension("providers.tmp");
    std::fs::write(&temporary, text)
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, &path)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_versioned_list_is_read_in_order() {
        let text = "# chipai providers v1\n# a note\n1.2.3.4\n5.6.7.8\n1.2.3.4\n";
        assert_eq!(
            parse(text).ok(),
            Some(vec!["1.2.3.4".to_owned(), "5.6.7.8".to_owned()])
        );
    }

    #[test]
    fn a_future_format_is_rejected_instead_of_misread() {
        let text = "# chipai providers v2\n1.2.3.4\n";
        assert!(parse(text).is_err());
    }

    #[test]
    fn a_list_without_a_header_is_rejected() {
        assert!(parse("1.2.3.4\n").is_err());
    }

    #[test]
    fn a_private_address_is_rejected() {
        let text = "# chipai providers v1\n127.0.0.1\n";
        assert!(parse(text).is_err());
    }

    #[test]
    fn a_stored_list_round_trips() {
        let dir = std::env::temp_dir().join(format!("chipai-providers-{}", std::process::id()));
        let addresses = vec!["1.2.3.4".to_owned(), "5.6.7.8".to_owned()];
        assert!(store_in(&dir, &addresses).is_ok());
        let text = std::fs::read_to_string(dir.join("providers.txt")).unwrap_or_default();
        assert_eq!(parse(&text).ok(), Some(addresses));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builtin_names_are_known_and_unknown_ones_are_custom() {
        assert_eq!(builtin_name("153.80.200.170"), "Pereval (US)");
        assert_eq!(builtin_name("203.0.113.9"), "custom");
    }
}
