//! One published catalog for relays and providers.
//!
//! Two files with two headers are hard to keep in step, so `catalog` points at
//! one versioned file:
//!
//! ```text
//! # chai catalog v1
//! relay = 45.91.138.24
//! provider = 153.80.200.170
//! ```
//!
//! A bare address counts as a relay, so an existing plain list keeps working.
//! The header protects against a future format; a broken catalog never removes
//! the cached lists the service already has.

use std::path::Path;

use crate::config::Config;
use crate::ui::Style;

/// Header every catalog must carry; the number is the format version.
pub(crate) const HEADER: &str = "# chai catalog v1";

/// Upper bound on a catalog; a larger file is not a catalog.
const MAX_BYTES: usize = 32_768;

/// Upper bound on relays taken from one catalog.
const MAX_RELAYS: usize = 8;

/// Upper bound on providers taken from one catalog.
const MAX_PROVIDERS: usize = 32;

/// Upper bound on addresses a catalog declares refused by region.
const MAX_DENIED: usize = 32;

/// What one catalog names.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Catalog {
    pub(crate) relays: Vec<String>,
    pub(crate) providers: Vec<String>,
    pub(crate) denied: Vec<String>,
}

/// Parses a catalog, rejecting a format this binary does not understand.
pub(crate) fn parse(text: &str) -> Result<Catalog, String> {
    if text.len() > MAX_BYTES {
        return Err(format!("the catalog is larger than {MAX_BYTES} bytes"));
    }
    let mut catalog = Catalog::default();
    let mut seen_header = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(version) = line.strip_prefix("# chai catalog v") {
            let number: u32 = version
                .trim()
                .parse()
                .map_err(|_| "the catalog header has no version number".to_owned())?;
            if number > 1 {
                return Err(format!(
                    "the catalog uses format v{number}; this chai reads v1 — update chai"
                ));
            }
            seen_header = true;
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let (kind, value) = match line.split_once('=') {
            Some((kind, value)) => (kind.trim().to_ascii_lowercase(), value.trim()),
            None => ("relay".to_owned(), line),
        };
        let Some(address) = crate::relaylist::parse_relay(value) else {
            return Err(format!("{value} is not a public IPv4 address"));
        };
        match kind.as_str() {
            "relay" => push(&mut catalog.relays, address, MAX_RELAYS),
            "provider" => push(&mut catalog.providers, address, MAX_PROVIDERS),
            // An address that answers `User location is not supported`, kept in
            // the published catalog so the list moves without a release.
            "deny" => push(&mut catalog.denied, address, MAX_DENIED),
            other => return Err(format!("unknown catalog entry `{other}`")),
        }
    }
    if !seen_header {
        return Err(format!("the catalog has no `{HEADER}` header"));
    }
    if catalog.relays.is_empty() && catalog.providers.is_empty() && catalog.denied.is_empty() {
        return Err("the catalog has no usable address".to_owned());
    }
    Ok(catalog)
}

/// Adds an address once, up to the limit for its kind.
fn push(list: &mut Vec<String>, address: String, limit: usize) {
    if list.len() < limit && !list.iter().any(|known| known == &address) {
        list.push(address);
    }
}

/// Refreshes the cached lists from the catalog; failures only warn.
pub(crate) fn sync_to(style: &Style, config: &Config, dir: &Path) -> Option<(char, String)> {
    let source = config.catalog.as_deref()?;
    let text = if let Some(name) = source.strip_prefix("dns:") {
        match crate::catalog_dns::resolve(name) {
            Ok(text) => text,
            Err(error) => return Some(('!', format!("keeping the cached lists: {error}"))),
        }
    } else {
        match crate::relaylist::read_text(style, source, "the catalog") {
            Ok(text) => text,
            Err(error) => return Some(('!', format!("keeping the cached lists: {error}"))),
        }
    };
    match parse(&text) {
        Ok(catalog) => match store(dir, &catalog) {
            Ok(()) => Some((
                'o',
                format!(
                    "{} relays, {} providers and {} refused addresses from {source}",
                    catalog.relays.len(),
                    catalog.providers.len(),
                    catalog.denied.len()
                ),
            )),
            Err(error) => Some(('!', format!("keeping the cached lists: {error}"))),
        },
        Err(error) => Some(('!', format!("keeping the cached lists: {error}"))),
    }
}

/// Writes both cached lists in the formats their readers already expect.
fn store(dir: &Path, catalog: &Catalog) -> Result<(), String> {
    crate::config::private_dir(dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    write_atomic(
        &dir.join("relays.list"),
        "# chai relay list",
        &catalog.relays,
    )?;
    write_atomic(
        &dir.join("providers.txt"),
        crate::providerlist::HEADER,
        &catalog.providers,
    )?;
    crate::deny::store_in(dir, &catalog.denied)
}

/// Writes a header and one address per line, atomically.
fn write_atomic(path: &Path, header: &str, addresses: &[String]) -> Result<(), String> {
    let mut text = String::from(header);
    text.push('\n');
    for address in addresses {
        text.push_str(address);
        text.push('\n');
    }
    let temporary = path.with_extension("catalog.tmp");
    std::fs::write(&temporary, text)
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, path)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_catalog_reads_typed_and_bare_entries() {
        let text = "# chai catalog v1\nrelay = 1.2.3.4\n5.6.7.8\nprovider = 9.9.9.9\n";
        let catalog = parse(text).expect("the catalog is valid");
        assert_eq!(
            catalog.relays,
            vec!["1.2.3.4".to_owned(), "5.6.7.8".to_owned()]
        );
        assert_eq!(catalog.providers, vec!["9.9.9.9".to_owned()]);
    }

    #[test]
    fn a_future_format_is_rejected_instead_of_misread() {
        assert!(parse("# chai catalog v2\nrelay = 1.2.3.4\n").is_err());
    }

    #[test]
    fn a_catalog_without_a_header_or_addresses_is_rejected() {
        assert!(parse("relay = 1.2.3.4\n").is_err());
        assert!(parse("# chai catalog v1\n# empty\n").is_err());
    }

    #[test]
    fn duplicates_and_private_addresses_are_handled() {
        let text = "# chai catalog v1\nrelay = 1.2.3.4\nrelay = 1.2.3.4\n";
        let catalog = parse(text).expect("the catalog is valid");
        assert_eq!(catalog.relays.len(), 1);
        assert!(parse("# chai catalog v1\nrelay = 127.0.0.1\n").is_err());
    }

    #[test]
    fn an_unknown_entry_kind_is_rejected() {
        assert!(parse("# chai catalog v1\nproxy = 1.2.3.4\n").is_err());
    }

    #[test]
    fn a_stored_catalog_is_read_by_both_list_readers() {
        let dir = std::env::temp_dir().join(format!("chai-catalog-{}", std::process::id()));
        let catalog = Catalog {
            relays: vec!["1.2.3.4".to_owned()],
            providers: vec!["9.9.9.9".to_owned()],
            denied: vec!["5.6.7.8".to_owned()],
        };
        assert!(store(&dir, &catalog).is_ok());
        let relays = std::fs::read_to_string(dir.join("relays.list")).unwrap_or_default();
        assert!(relays.lines().any(|line| line.trim() == "1.2.3.4"));
        let providers = std::fs::read_to_string(dir.join("providers.txt")).unwrap_or_default();
        assert_eq!(
            crate::providerlist::parse(&providers).ok(),
            Some(vec!["9.9.9.9".to_owned()])
        );
        let denied = std::fs::read_to_string(dir.join("denied.list")).unwrap_or_default();
        assert!(denied.lines().any(|line| line.trim() == "5.6.7.8"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_catalog_can_declare_an_address_as_refused_by_region() {
        let catalog = parse("# chai catalog v1\ndeny = 31.31.207.68\nrelay = 1.2.3.4\n");
        let catalog = catalog.expect("the catalog is valid");
        assert_eq!(catalog.denied, vec!["31.31.207.68".to_owned()]);
    }
}
