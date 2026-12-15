//! Configuration left behind by another tool: hosts pins and DNS rules.
//!
//! Names pinned in the hosts file and DNS rules installed by another tool win
//! over the resolver chai configures, so a stale relay keeps answering for
//! them. Install detects both, asks once, and removes them only on a yes.
//! `chai doctor` reports the same findings without changing anything.

use std::collections::BTreeSet;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use crate::checks::Check;
use crate::cli::Args;
use crate::config::Config;
use crate::ui::Style;

/// Hosts lines that pin names chai routes.
pub(crate) struct Pins {
    pub(crate) names: Vec<String>,
    pub(crate) path: PathBuf,
}

/// The hosts file chai checks and edits.
pub(crate) fn hosts_path() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from)
            .join("System32")
            .join("drivers")
            .join("etc")
            .join("hosts")
    } else {
        PathBuf::from("/etc/hosts")
    }
}

/// Names chai routes through its proxy or resolver.
fn watched(config: &Config) -> BTreeSet<String> {
    crate::web::GROUPS
        .iter()
        .flat_map(|group| group.domains.iter().copied())
        .chain(config.hosts.iter().map(String::as_str))
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Collects watched names from active hosts lines and counts those lines.
fn pinned(text: &str, watched: &BTreeSet<String>) -> (Vec<String>, usize) {
    let mut names = Vec::new();
    let mut lines = 0;
    for line in text.lines() {
        let code = line.split('#').next().unwrap_or_default();
        let mut fields = code.split_whitespace();
        if fields.next().is_none() {
            continue;
        }
        let mut hit = false;
        for name in fields {
            let name = name.to_ascii_lowercase();
            if watched.contains(&name) {
                if !names.contains(&name) {
                    names.push(name);
                }
                hit = true;
            }
        }
        if hit {
            lines += 1;
        }
    }
    (names, lines)
}

/// Formats a count with a singular or plural noun.
fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        format!("{count} {word}")
    } else {
        format!("{count} {word}s")
    }
}

/// Returns the pins when at least one watched name is in the hosts file.
pub(crate) fn pins(config: &Config) -> Option<Pins> {
    let path = hosts_path();
    let text = std::fs::read_to_string(&path).ok()?;
    let (names, _) = pinned(&text, &watched(config));
    if names.is_empty() {
        return None;
    }
    Some(Pins { names, path })
}

/// Reports hosts pins without changing anything.
pub(crate) fn hosts_check(config: &Config) -> Option<Check> {
    let pins = pins(config)?;
    Some(Check {
        name: "hosts".to_owned(),
        ok: false,
        detail: format!(
            "{} pinned in {}; run `chai install` to comment those lines out",
            plural(pins.names.len(), "chai domain"),
            pins.path.display()
        ),
    })
}

/// Prefixes every line that pins a watched name with a comment.
fn comment(text: &str, watched: &BTreeSet<String>) -> (String, usize) {
    let mut out = String::with_capacity(text.len() + 32);
    let mut changed = 0;
    for line in text.split_inclusive('\n') {
        let code = line.split('#').next().unwrap_or_default();
        let mut fields = code.split_whitespace();
        let hit = fields.next().is_some()
            && fields.any(|name| watched.contains(&name.to_ascii_lowercase()));
        if hit {
            out.push_str("# chai: ");
            changed += 1;
        }
        out.push_str(line);
    }
    (out, changed)
}

/// Reports a hosts file chai cannot read as UTF-8.
///
/// A Russian Windows install often carries Windows-1251 comments in `hosts`.
/// Rewriting such a file from a lossy read empties everything chai did not
/// write, so the row asks for a conversion instead.
pub(crate) fn hosts_encoding_check() -> Option<Check> {
    let path = hosts_path();
    let bytes = std::fs::read(&path).ok()?;
    if std::str::from_utf8(&bytes).is_ok() {
        return None;
    }
    Some(Check {
        name: "hosts encoding".to_owned(),
        ok: false,
        detail: format!(
            "{} is not UTF-8 (Windows-1251 is common); convert it before chai \
             comments out a pin, or the file will be left alone",
            path.display()
        ),
    })
}

/// Comments out the pinned lines, keeping a copy for `chai revert`.
pub(crate) fn clean_hosts(config: &Config) -> Result<usize, String> {
    let path = hosts_path();
    let text = std::fs::read_to_string(&path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::InvalidData {
            format!(
                "{} is not UTF-8; convert it first — chai never rewrites a file \
                 it cannot read back exactly",
                path.display()
            )
        } else {
            format!("cannot read {}: {error}", path.display())
        }
    })?;
    let (rewritten, changed) = comment(&text, &watched(config));
    if changed == 0 {
        return Ok(0);
    }
    backup(&path)?;
    std::fs::write(&path, rewritten)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    Ok(changed)
}

/// Copies the original next to the journal so `chai revert` can restore it.
fn backup(path: &Path) -> Result<(), String> {
    let directory = crate::config::data_dir().join("backups");
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("cannot create {}: {error}", directory.display()))?;
    let name = path
        .file_name()
        .map_or_else(|| "hosts".into(), std::ffi::OsStr::to_os_string);
    let copy = directory.join(name);
    std::fs::copy(path, &copy)
        .map_err(|error| format!("cannot back up {}: {error}", path.display()))?;
    let mut entries = crate::journal::load();
    if !entries.iter().any(|entry| entry.original == path) {
        entries.push(crate::journal::Entry {
            original: path.to_path_buf(),
            backup: copy,
        });
        crate::journal::save(&entries)
            .map_err(|error| format!("cannot write the journal: {error}"))?;
    }
    Ok(())
}

/// True when a DNS rule namespace covers a chai domain.
#[cfg(any(windows, test))]
fn overlaps(namespace: &str, domain: &str) -> bool {
    let namespace = namespace.trim_start_matches('.').to_ascii_lowercase();
    let domain = domain.to_ascii_lowercase();
    domain == namespace || domain.ends_with(&format!(".{namespace}"))
}

/// One DNS rule another tool installed.
#[cfg(windows)]
struct Rule {
    name: String,
    namespaces: Vec<String>,
    servers: Vec<String>,
}

/// True when a DNS rule belongs to chai.
///
/// Ownership is the comment, never the server address: another bypass tool can
/// point its own NRPT rule at `127.0.0.1` too, and such a rule would shadow
/// chai's resolver while looking like chai's own.
#[cfg(any(windows, test))]
fn is_ours(comment: &str) -> bool {
    comment.trim().eq_ignore_ascii_case("chai")
}

/// Prints one rule per line: name, namespaces, servers and comment.
#[cfg(windows)]
const RULES: &str = r#"Get-DnsClientNrptRule | ForEach-Object { "{0}`t{1}`t{2}`t{3}" -f $_.Name, ($_.Namespace -join ';'), ($_.NameServers -join ';'), $_.Comment }"#;

/// Rules that address something other than chai. Rules already pointing at
/// the chai resolver are not a conflict and stay.
#[cfg(windows)]
fn installed_rules() -> Result<Vec<Rule>, String> {
    let text = crate::resolver::powershell(RULES)?;
    let mut rules = Vec::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let (Some(name), Some(namespaces), Some(servers), Some(comment)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        // chai always writes `-Comment chai`; anything else belongs to another
        // tool, even when it points at the same loopback address.
        if is_ours(comment) {
            continue;
        }
        let servers: Vec<String> = servers
            .split(';')
            .filter(|server| !server.is_empty())
            .map(str::to_owned)
            .collect();
        let namespaces: Vec<String> = namespaces
            .split(';')
            .filter(|namespace| !namespace.is_empty())
            .map(str::to_owned)
            .collect();
        rules.push(Rule {
            name: name.to_owned(),
            namespaces,
            servers,
        });
    }
    Ok(rules)
}

/// Foreign rules that take chai domains away from the resolver.
#[cfg(windows)]
struct Conflict {
    rules: Vec<Rule>,
    domains: Vec<String>,
}

#[cfg(windows)]
fn conflicts(config: &Config) -> Option<Conflict> {
    let watched = watched(config);
    let mut rules = Vec::new();
    let mut domains = BTreeSet::new();
    for rule in installed_rules().ok()? {
        let mut hit = false;
        for namespace in &rule.namespaces {
            for domain in &watched {
                if overlaps(namespace, domain) {
                    domains.insert(domain.clone());
                    hit = true;
                }
            }
        }
        if hit {
            rules.push(rule);
        }
    }
    if domains.is_empty() {
        return None;
    }
    Some(Conflict {
        rules,
        domains: domains.into_iter().collect(),
    })
}

/// Reports foreign DNS rules without changing anything.
#[cfg(windows)]
pub(crate) fn dns_check(config: &Config) -> Option<Check> {
    let conflict = conflicts(config)?;
    let servers: BTreeSet<&str> = conflict
        .rules
        .iter()
        .flat_map(|rule| rule.servers.iter().map(String::as_str))
        .collect();
    Some(Check {
        name: "dns rules".to_owned(),
        ok: false,
        detail: format!(
            "{}, {} sent to {}; run `chai install` to remove them",
            plural(conflict.rules.len(), "rule from another tool"),
            plural(conflict.domains.len(), "chai domain"),
            servers.into_iter().collect::<Vec<_>>().join(", ")
        ),
    })
}

#[cfg(not(windows))]
pub(crate) fn dns_check(_config: &Config) -> Option<Check> {
    None
}

/// Group Policy NRPT rules live in a separate registry key and shadow local
/// rules written by `Add-DnsClientNrptRule`.
#[cfg(windows)]
pub(crate) fn gpo_nrpt_check() -> Option<Check> {
    let script = "$p='HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows NT\\DNSClient\\DnsPolicyConfig'; \
if (Test-Path $p) { @(Get-ChildItem $p -ErrorAction SilentlyContinue).Count } else { 0 }";
    let count = crate::resolver::powershell(script)
        .ok()
        .and_then(|text| text.trim().parse::<usize>().ok())
        .unwrap_or(0);
    (count > 0).then(|| Check {
        name: "dns policy".to_owned(),
        ok: false,
        detail: format!(
            "{count} Group Policy NRPT rule(s) override chai's local rules; \
             remove the policy or exclude chai domains from it"
        ),
    })
}

#[cfg(not(windows))]
pub(crate) fn gpo_nrpt_check() -> Option<Check> {
    None
}

/// Removes the foreign rules; chai's own rules stay.
#[cfg(windows)]
fn clean_dns(config: &Config) -> Result<usize, String> {
    let Some(conflict) = conflicts(config) else {
        return Ok(0);
    };
    let names = conflict
        .rules
        .iter()
        .map(|rule| format!("'{}'", rule.name))
        .collect::<Vec<_>>()
        .join(",");
    let script = format!(
        "$ErrorActionPreference='Stop'; foreach ($name in @({names})) {{ Remove-DnsClientNrptRule -Name $name -Force }}"
    );
    crate::resolver::powershell(&script)?;
    crate::resolver::flush_cache();
    Ok(conflict.rules.len())
}

#[cfg(not(windows))]
fn clean_dns(_config: &Config) -> Result<usize, String> {
    Ok(0)
}

#[cfg(windows)]
fn dns_domains(config: &Config) -> Vec<String> {
    conflicts(config).map_or_else(Vec::new, |conflict| conflict.domains)
}

#[cfg(not(windows))]
fn dns_domains(_config: &Config) -> Vec<String> {
    Vec::new()
}

/// Asks about foreign configuration before elevation and returns what to clean.
pub(crate) fn preflight(style: &Style, args: &Args) -> (bool, bool) {
    let config = Config::load();
    let hosts = pins(&config).map(|pins| pins.names.len());
    let dns = dns_domains(&config).len();
    if hosts.is_none() && dns == 0 {
        return (false, false);
    }
    if args.force {
        return (hosts.is_some(), dns > 0);
    }
    if args.yes || !std::io::stdin().is_terminal() {
        return (args.hosts_clean, args.dns_clean);
    }
    let mut clean_hosts = false;
    let mut clean_dns = false;
    if let Some(count) = hosts {
        clean_hosts = crate::prompt::confirm(
            style,
            &format!(
                "{} pinned by another tool in {}. Comment those lines out?",
                plural(count, "chai domain"),
                hosts_path().display()
            ),
            false,
        );
    }
    if dns > 0 {
        clean_dns = crate::prompt::confirm(
            style,
            &format!(
                "Another tool overrides DNS for {}. Remove its rules?",
                plural(dns, "chai domain")
            ),
            false,
        );
    }
    (clean_hosts, clean_dns)
}

/// Applies the choices `preflight` collected, now that chai is elevated.
pub(crate) fn cleanup(style: &Style, hosts: bool, dns: bool) {
    let config = Config::load();
    if hosts {
        match clean_hosts(&config) {
            Ok(0) => {}
            Ok(count) => style.ok(
                "hosts",
                &format!(
                    "{} commented out; `chai revert` restores the file",
                    plural(count, "line")
                ),
            ),
            Err(error) => style.warn("hosts", &error),
        }
    }
    if dns {
        match clean_dns(&config) {
            Ok(0) => {}
            Ok(count) => style.ok(
                "dns rules",
                &format!("{} removed", plural(count, "foreign rule")),
            ),
            Err(error) => style.warn("dns rules", &error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn overlap_matches_exact_suffix_and_rejects_other_zones() {
        assert!(overlaps("gemini.google.com", "gemini.google.com"));
        assert!(overlaps(".gemini.google.com", "gemini.google.com"));
        assert!(overlaps(".google.com", "gemini.google.com"));
        assert!(!overlaps(".im.loc", "gemini.google.com"));
        assert!(!overlaps(".google.com", "notgoogle.com"));
    }

    #[test]
    fn comments_only_lines_that_pin_watched_names() {
        let text = "# BEGIN OLD\n45.1.1.1 daily-cloudcode-pa.googleapis.com\n91.1.1.1 example.com\n# 45.1.1.1 gemini.google.com\n45.1.1.1 gemini.google.com # pinned\n";
        let watched = set(&["daily-cloudcode-pa.googleapis.com", "gemini.google.com"]);
        let (out, changed) = comment(text, &watched);
        assert_eq!(changed, 2);
        assert!(out.contains("# chai: 45.1.1.1 daily-cloudcode-pa.googleapis.com"));
        assert!(out.contains("# chai: 45.1.1.1 gemini.google.com # pinned"));
        assert!(out.contains("\n91.1.1.1 example.com\n"));
        assert!(out.contains("# 45.1.1.1 gemini.google.com"));
    }

    #[test]
    fn chai_rules_are_recognised_by_their_comment() {
        assert!(is_ours("chai"));
        assert!(is_ours("  CHAI  "));
        assert!(!is_ours("Antigravity bypass"));
        assert!(!is_ours(""));
    }

    #[test]
    fn counts_pinned_names_and_lines() {
        let text = "45.1.1.1 a.example gemini.google.com\n45.1.1.1 A.EXAMPLE\n";
        let (names, lines) = pinned(text, &set(&["a.example", "gemini.google.com"]));
        assert_eq!(names.len(), 2);
        assert_eq!(lines, 2);
    }
}
