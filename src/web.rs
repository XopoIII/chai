//! Browser domains and journaled macOS resolver rules.
//!
//! Only macOS is implemented in this build: `/etc/resolver` is the mechanism
//! that lets a normal browser use the scoped DNS relay.

use std::collections::BTreeSet;
use std::path::PathBuf;

/// One browser surface and the host used to validate a relay for it.
#[derive(Debug)]
pub(crate) struct Group {
    pub(crate) name: &'static str,
    pub(crate) anchor: &'static str,
    pub(crate) domains: &'static [&'static str],
    /// A web page must load over the relay (status below 400) to be routed;
    /// API anchors answer 404 for `/` and still count as reachable.
    pub(crate) strict: bool,
}

/// Gemini, AI Studio and related Google surfaces.
const GEMINI: &[&str] = &[
    "gemini.google.com",
    "gemini.google",
    "gemini.gstatic.com",
    "bard.google.com",
    "generativeai.google",
    "aistudio.google.com",
    "ai.studio",
    "ai.google.dev",
    "makersuite.google.com",
    "generativelanguage.googleapis.com",
    "alkalicore-pa.clients6.google.com",
    "alkalimakersuite-pa.clients6.google.com",
    "webchannel-alkalimakersuite-pa.clients6.google.com",
    "alkalimakersuite-pa.googleapis.com",
    "alkalimakersuiteapplets.pa.googleapis.com",
    "notebooklm-pa.googleapis.com",
    "notebooklm.googleapis.com",
    "notebooklm.google",
    "notebooklm.google.com",
    "jules.google",
    "jules.google.com",
    "aisandbox-pa.googleapis.com",
    "deepmind.google",
    "aiplatform.googleapis.com",
    "s-aiplatform.googleapis.com",
];

/// Antigravity CLI endpoints. Routing them through DNS as well means `agy`
/// keeps working even in a shell that does not export the proxy variables.
const ANTIGRAVITY: &[&str] = &["daily-cloudcode-pa.googleapis.com", "aicode.googleapis.com"];

/// `ChatGPT` web surfaces.
const CHATGPT: &[&str] = &[
    "chatgpt.com",
    "chat.openai.com",
    "openai.com",
    "auth.openai.com",
    "auth0.openai.com",
    "api.openai.com",
    "cdn.oaistatic.com",
    "oaistatic.com",
    "files.oaiusercontent.com",
    "oaiusercontent.com",
];

/// Claude web surfaces.
const CLAUDE: &[&str] = &[
    "claude.ai",
    "claude.com",
    "anthropic.com",
    "api.anthropic.com",
    "console.anthropic.com",
];

/// Browser groups, in the order they are reported.
pub(crate) const GROUPS: &[Group] = &[
    Group {
        name: "Gemini",
        anchor: "gemini.google.com",
        domains: GEMINI,
        strict: true,
    },
    Group {
        name: "Antigravity",
        anchor: "daily-cloudcode-pa.googleapis.com",
        domains: ANTIGRAVITY,
        strict: false,
    },
    Group {
        name: "ChatGPT",
        anchor: "chatgpt.com",
        domains: CHATGPT,
        strict: true,
    },
    Group {
        name: "Claude",
        anchor: "claude.ai",
        domains: CLAUDE,
        strict: true,
    },
];

#[cfg(target_os = "macos")]
const MARKER: &str = "# chai";

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Created,
    Backup,
}

#[cfg(target_os = "macos")]
#[derive(Debug)]
struct Entry {
    path: PathBuf,
    kind: Kind,
    backup: Option<PathBuf>,
}

#[cfg(target_os = "macos")]
fn resolver_dir() -> PathBuf {
    PathBuf::from("/etc/resolver")
}

fn state_dir() -> PathBuf {
    PathBuf::from("/var/tmp/chai-web")
}

fn state_path() -> PathBuf {
    state_dir().join("state.tsv")
}

#[cfg(target_os = "macos")]
fn backup_dir() -> PathBuf {
    state_dir().join("backups")
}

#[cfg(target_os = "macos")]
fn read_state() -> Vec<Entry> {
    let Ok(text) = std::fs::read_to_string(state_path()) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let Some(kind) = parts.next() else {
            continue;
        };
        let Some(path) = parts.next() else {
            continue;
        };
        match kind {
            "created" => entries.push(Entry {
                path: PathBuf::from(path),
                kind: Kind::Created,
                backup: None,
            }),
            "backup" => {
                let Some(backup) = parts.next() else {
                    continue;
                };
                entries.push(Entry {
                    path: PathBuf::from(path),
                    kind: Kind::Backup,
                    backup: Some(PathBuf::from(backup)),
                });
            }
            _ => {}
        }
    }
    entries
}

#[cfg(target_os = "macos")]
fn write_state(entries: &[Entry]) -> std::io::Result<()> {
    use std::fmt::Write as _;
    std::fs::create_dir_all(state_dir())?;
    let mut text = String::new();
    for entry in entries {
        match entry.kind {
            Kind::Created => {
                let _ = writeln!(text, "created\t{}", entry.path.display());
            }
            Kind::Backup => {
                if let Some(backup) = &entry.backup {
                    let _ = writeln!(
                        text,
                        "backup\t{}\t{}",
                        entry.path.display(),
                        backup.display()
                    );
                }
            }
        }
    }
    let temporary = state_path().with_extension("tsv.tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, state_path())?;
    Ok(())
}

/// Returns true when browser rules were left behind by an earlier run.
pub(crate) fn has_state() -> bool {
    state_path().exists()
}

/// Number of resolver files currently managed by chai.
#[cfg(target_os = "macos")]
pub(crate) fn applied_count() -> usize {
    read_state().len()
}

/// Number of resolver files currently managed by chai.
#[cfg(not(target_os = "macos"))]
pub(crate) fn applied_count() -> usize {
    0
}

/// Browser rules are only implemented for macOS in this build.
pub(crate) fn supported() -> bool {
    cfg!(target_os = "macos")
}

/// Returns true when the current process can write `/etc/resolver`.
#[cfg(target_os = "macos")]
pub(crate) fn is_root() -> bool {
    ensure_privileges().is_ok()
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn is_root() -> bool {
    false
}

#[cfg(target_os = "macos")]
fn ensure_privileges() -> Result<(), String> {
    if let Err(error) = std::fs::create_dir_all(resolver_dir()) {
        return Err(format!(
            "cannot create {}: {error}",
            resolver_dir().display()
        ));
    }
    let probe = resolver_dir().join(".chai-probe");
    match std::fs::write(&probe, b"probe") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => Err(
            "writing /etc/resolver needs root: run `sudo chai web --yes` or `sudo chai install`"
                .to_owned(),
        ),
        Err(error) => Err(format!(
            "cannot write {}: {error}",
            resolver_dir().display()
        )),
    }
}

#[cfg(target_os = "macos")]
fn content(domain: &str) -> String {
    format!(
        "{MARKER}\n# generated by chai web\ndomain {domain}\nnameserver 127.0.0.1\nport 53\nsearch_order 1\ntimeout 5\n"
    )
}

/// How to react when a resolver file belongs to another tool.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Conflict {
    /// Stop and report the file.
    Fail,
    /// Leave the file alone and continue with the remaining domains.
    Skip,
}

/// Outcome of writing resolver rules.
#[derive(Debug, Default)]
pub(crate) struct Report {
    pub(crate) written: usize,
    pub(crate) skipped: Vec<String>,
}

/// Writes resolver files for the supported domains, journaling every step.
#[cfg(target_os = "macos")]
pub(crate) fn apply(domains: &BTreeSet<String>, force: bool) -> Result<usize, String> {
    apply_with(domains, force, Conflict::Fail).map(|report| report.written)
}

/// Writes what it can and leaves foreign resolver files untouched.
#[cfg(target_os = "macos")]
pub(crate) fn apply_lenient(domains: &BTreeSet<String>) -> Result<Report, String> {
    apply_with(domains, false, Conflict::Skip)
}

/// Shared implementation that journals every resolver change.
#[cfg(target_os = "macos")]
fn apply_with(
    domains: &BTreeSet<String>,
    force: bool,
    conflict: Conflict,
) -> Result<Report, String> {
    ensure_privileges()?;
    if has_state() {
        let _ = revert();
    }
    std::fs::create_dir_all(backup_dir())
        .map_err(|error| format!("cannot create {}: {error}", backup_dir().display()))?;
    let mut entries: Vec<Entry> = Vec::new();
    let mut report = Report::default();
    for domain in domains {
        let path = resolver_dir().join(domain);
        let existing = std::fs::read(&path).ok();
        if let Some(bytes) = &existing {
            let text = String::from_utf8_lossy(bytes);
            if !text.contains(MARKER) && !force {
                if conflict == Conflict::Skip {
                    report.skipped.push(domain.clone());
                    continue;
                }
                return Err(format!(
                    "{} exists and belongs to another tool; remove it or re-run with --force",
                    path.display()
                ));
            }
            let backup = backup_dir().join(domain);
            std::fs::copy(&path, &backup)
                .map_err(|error| format!("cannot back up {}: {error}", path.display()))?;
            entries.push(Entry {
                path: path.clone(),
                kind: Kind::Backup,
                backup: Some(backup),
            });
        } else {
            entries.push(Entry {
                path: path.clone(),
                kind: Kind::Created,
                backup: None,
            });
        }
        write_state(&entries).map_err(|error| format!("cannot write state: {error}"))?;
        std::fs::write(&path, content(domain))
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644));
        }
        report.written += 1;
    }
    flush_cache();
    Ok(report)
}

/// Restores every resolver file recorded in the state.
#[cfg(target_os = "macos")]
pub(crate) fn revert() -> Result<Vec<String>, String> {
    let entries = read_state();
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    ensure_privileges()?;
    let mut restored = Vec::new();
    for entry in entries.into_iter().rev() {
        match entry.kind {
            Kind::Created => {
                let _ = std::fs::remove_file(&entry.path);
            }
            Kind::Backup => {
                if let Some(backup) = &entry.backup
                    && backup.exists()
                {
                    let _ = std::fs::copy(backup, &entry.path);
                    let _ = std::fs::remove_file(backup);
                }
            }
        }
        restored.push(entry.path.display().to_string());
    }
    let _ = std::fs::remove_file(state_path());
    flush_cache();
    Ok(restored)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn apply(_domains: &BTreeSet<String>, _force: bool) -> Result<usize, String> {
    Err("browser rules are only implemented for macOS in this build".to_owned())
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn apply_lenient(_domains: &BTreeSet<String>) -> Result<Report, String> {
    Err("browser rules are only implemented for macOS in this build".to_owned())
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn revert() -> Result<Vec<String>, String> {
    Err("browser rules are only implemented for macOS in this build".to_owned())
}

/// Removes the resolver journal directory after a full uninstall.
pub(crate) fn clear_state() {
    let _ = std::fs::remove_dir_all(state_dir());
}

/// Flushes the system DNS cache where a command exists for it.
pub(crate) fn flush_cache() {
    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        let _ = Command::new("dscacheutil").arg("-flushcache").status();
        let _ = Command::new("killall")
            .args(["-HUP", "mDNSResponder"])
            .status();
    }
    #[cfg(target_os = "linux")]
    {
        use std::process::Command;
        let _ = Command::new("resolvectl").arg("flush-caches").status();
    }
}
