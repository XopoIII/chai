//! Linux split DNS through systemd-resolved.
//!
//! `systemd-resolved` has no per-domain setting for the host, but it does route
//! queries by routing domain per link. chipai creates one dummy link, points it at
//! the local relay and gives it the routed names as `~domain` entries. Queries
//! for everything else keep using the normal link.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use super::Report;

/// The dummy link that carries the chipai routing domains.
const LINK: &str = "chipai0";

/// The marker that keeps a domain out of the search list.
const ROUTE_ONLY: char = '~';

fn state_dir() -> PathBuf {
    PathBuf::from("/var/tmp/chipai-web")
}

fn state_path() -> PathBuf {
    state_dir().join("domains.txt")
}

/// Returns true when the routing domains were left behind by an earlier run.
pub(crate) fn has_state() -> bool {
    std::fs::read_to_string(state_path()).is_ok_and(|text| !parse_domains(&text).is_empty())
}

/// Number of domains currently routed through chipai.
pub(crate) fn applied_count() -> usize {
    read_domains().len()
}

/// True when the process can create a link and talk to resolved.
pub(crate) fn is_root() -> bool {
    #[expect(
        unsafe_code,
        reason = "geteuid is the only dependency-free way to check the effective user"
    )]
    fn euid() -> u32 {
        unsafe extern "C" {
            fn geteuid() -> u32;
        }
        unsafe { geteuid() }
    }
    euid() == 0
}

/// Applies the routing domains; `force` is accepted for a shared signature.
pub(crate) fn apply(domains: &BTreeSet<String>, _force: bool) -> Result<usize, String> {
    apply_lenient(domains).map(|report| report.written)
}

/// Creates the dummy link and points it at the local DNS relay.
pub(crate) fn apply_lenient(domains: &BTreeSet<String>) -> Result<Report, String> {
    if domains.is_empty() {
        return Ok(Report::default());
    }
    require_resolved()?;
    if has_state() {
        let _ = revert();
    }
    ensure_link()?;

    let mut command = vec!["domain".to_owned(), LINK.to_owned()];
    command.extend(domain_args(domains));
    run("resolvectl", &command)?;
    run(
        "resolvectl",
        &["dns".to_owned(), LINK.to_owned(), "127.0.0.1".to_owned()],
    )?;
    store(domains)?;
    flush();
    Ok(Report {
        written: domains.len(),
        skipped: Vec::new(),
    })
}

/// Removes the link and the journal; returns the domains that were routed.
pub(crate) fn revert() -> Result<Vec<String>, String> {
    let domains = read_domains();
    if link_exists() {
        let _ = Command::new("resolvectl").args(["revert", LINK]).status();
        let _ = Command::new("ip").args(["link", "del", LINK]).status();
    }
    let _ = std::fs::remove_file(state_path());
    flush();
    Ok(domains)
}

/// Removes the journal after a full uninstall.
pub(crate) fn clear_state() {
    let _ = std::fs::remove_file(state_path());
}

/// Returns true when resolved lists the domain on the chipai link.
pub(crate) fn registered(domain: &str) -> bool {
    for attempt in 0..10 {
        if registered_once(domain) {
            return true;
        }
        if attempt < 9 {
            sleep(Duration::from_millis(300));
        }
    }
    false
}

fn registered_once(domain: &str) -> bool {
    let Ok(output) = Command::new("resolvectl").args(["domain", LINK]).output() else {
        return false;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace()
        .any(|entry| entry.trim_start_matches(ROUTE_ONLY) == domain)
}

/// Refuses to continue when the distribution does not run systemd-resolved.
fn require_resolved() -> Result<(), String> {
    let active = Command::new("systemctl")
        .args(["is-active", "--quiet", "systemd-resolved"])
        .status();
    if matches!(active, Ok(status) if status.success()) {
        return Ok(());
    }
    Err(
        "browser rules need systemd-resolved; enable it, or use `chipai run` and a system proxy"
            .to_owned(),
    )
}

fn link_exists() -> bool {
    Command::new("ip")
        .args(["link", "show", LINK])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn ensure_link() -> Result<(), String> {
    if link_exists() {
        return Ok(());
    }
    run(
        "ip",
        &[
            "link".to_owned(),
            "add".to_owned(),
            LINK.to_owned(),
            "type".to_owned(),
            "dummy".to_owned(),
        ],
    )?;
    run(
        "ip",
        &[
            "link".to_owned(),
            "set".to_owned(),
            LINK.to_owned(),
            "up".to_owned(),
        ],
    )
}

/// Builds the routing-domain arguments, one `~domain` per name.
fn domain_args(domains: &BTreeSet<String>) -> Vec<String> {
    domains
        .iter()
        .map(|domain| format!("{ROUTE_ONLY}{domain}"))
        .collect()
}

fn store(domains: &BTreeSet<String>) -> Result<(), String> {
    std::fs::create_dir_all(state_dir())
        .map_err(|error| format!("cannot create {}: {error}", state_dir().display()))?;
    let mut text = String::new();
    for domain in domains {
        text.push_str(domain);
        text.push('\n');
    }
    let temporary = state_path().with_extension("txt.tmp");
    std::fs::write(&temporary, text)
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, state_path())
        .map_err(|error| format!("cannot replace {}: {error}", state_path().display()))
}

fn read_domains() -> Vec<String> {
    std::fs::read_to_string(state_path()).map_or_else(|_| Vec::new(), |text| parse_domains(&text))
}

fn parse_domains(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

fn run(program: &str, args: &[String]) -> Result<(), String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("cannot run {program}: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(if error.is_empty() {
        format!("{program} failed")
    } else {
        error
    })
}

fn flush() {
    let _ = Command::new("resolvectl").arg("flush-caches").status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_domains_are_marked_route_only() {
        let mut domains = BTreeSet::new();
        domains.insert("gemini.google.com".to_owned());
        domains.insert("chatgpt.com".to_owned());
        let args = domain_args(&domains);
        assert_eq!(args, vec!["~chatgpt.com", "~gemini.google.com"]);
    }

    #[test]
    fn the_journal_ignores_blanks_and_comments() {
        let domains = parse_domains("# chipai\n\ngemini.google.com\n chatgpt.com \n");
        assert_eq!(domains, vec!["gemini.google.com", "chatgpt.com"]);
    }
}
