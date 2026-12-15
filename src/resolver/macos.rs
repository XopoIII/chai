//! macOS resolver files under `/etc/resolver` and their journal.
//!
//! Every file carries the `# chai` marker so a stale rule can still be found
//! and removed after the journal in `/var/tmp/chai-web` is gone.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::{Report, flush_cache};

const MARKER: &str = "# chai";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Created,
    Backup,
}

#[derive(Debug)]
struct Entry {
    path: PathBuf,
    kind: Kind,
    backup: Option<PathBuf>,
}

/// How to react when a resolver file belongs to another tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Conflict {
    /// Stop and report the file.
    Fail,
    /// Leave the file alone and continue with the remaining domains.
    Skip,
}

fn resolver_dir() -> PathBuf {
    PathBuf::from("/etc/resolver")
}

fn state_dir() -> PathBuf {
    PathBuf::from("/var/tmp/chai-web")
}

fn state_path() -> PathBuf {
    state_dir().join("state.tsv")
}

fn backup_dir() -> PathBuf {
    state_dir().join("backups")
}

fn marked(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| text.contains(MARKER))
}

/// Resolver files carrying chai's marker, including orphans left without a
/// journal after an interrupted run or a manual binary removal.
fn marked_files() -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(resolver_dir()) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && marked(path))
        .collect();
    found.sort();
    found
}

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

/// Returns true when chai resolver rules are left behind by an earlier run.
fn has_state() -> bool {
    state_path().exists() || !marked_files().is_empty()
}

/// Number of resolver files currently managed by chai.
///
/// `/etc/resolver` is root-only on macOS, so an unprivileged `chai status`
/// cannot list the files; the journal records every file chai wrote.
pub(crate) fn applied_count() -> usize {
    if std::fs::read_dir(resolver_dir()).is_err() {
        return read_state().len();
    }
    marked_files().len()
}

/// Returns true when the current process can write `/etc/resolver`.
pub(crate) fn is_root() -> bool {
    ensure_privileges().is_ok()
}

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

fn content(domain: &str) -> String {
    format!(
        "{MARKER}\n# generated by chai web\ndomain {domain}\nnameserver 127.0.0.1\nport 53\nsearch_order 1\ntimeout 5\n"
    )
}

/// Writes resolver files for the supported domains, journaling every step.
pub(crate) fn apply(domains: &BTreeSet<String>, force: bool) -> Result<usize, String> {
    apply_with(domains, force, Conflict::Fail).map(|report| report.written)
}

/// Writes what it can and leaves foreign resolver files untouched.
pub(crate) fn apply_lenient(domains: &BTreeSet<String>) -> Result<Report, String> {
    apply_with(domains, false, Conflict::Skip)
}

/// Shared implementation that journals every resolver change.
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

/// Restores every resolver file recorded in the state and removes any marked
/// file left behind without a journal entry.
pub(crate) fn revert() -> Result<Vec<String>, String> {
    let entries = read_state();
    let known: BTreeSet<PathBuf> = entries.iter().map(|entry| entry.path.clone()).collect();
    let orphans: Vec<PathBuf> = marked_files()
        .into_iter()
        .filter(|path| !known.contains(path))
        .collect();
    if entries.is_empty() && orphans.is_empty() {
        if state_path().exists() {
            let _ = std::fs::remove_file(state_path());
        }
        return Ok(Vec::new());
    }
    ensure_privileges()?;
    let mut restored = Vec::new();
    let mut failures = Vec::new();
    for entry in entries.into_iter().rev() {
        let result = match entry.kind {
            Kind::Created => match std::fs::remove_file(&entry.path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(format!("cannot remove {}: {error}", entry.path.display())),
            },
            Kind::Backup => match &entry.backup {
                Some(backup) if backup.exists() => std::fs::copy(backup, &entry.path)
                    .map(|_| {
                        let _ = std::fs::remove_file(backup);
                    })
                    .map_err(|error| {
                        format!(
                            "cannot restore {} from {}: {error}",
                            entry.path.display(),
                            backup.display()
                        )
                    }),
                _ => Err(format!(
                    "cannot restore {}: the backup is missing",
                    entry.path.display()
                )),
            },
        };
        match result {
            Ok(()) => restored.push(entry.path.display().to_string()),
            Err(error) => failures.push(error),
        }
    }
    for path in orphans {
        match std::fs::remove_file(&path) {
            Ok(()) => restored.push(path.display().to_string()),
            Err(error) => failures.push(format!("cannot remove {}: {error}", path.display())),
        }
    }
    if failures.is_empty() {
        let _ = std::fs::remove_file(state_path());
        flush_cache();
        Ok(restored)
    } else {
        Err(failures.join("; "))
    }
}

/// Removes the resolver journal directory after a full uninstall.
pub(crate) fn clear_state() {
    let _ = std::fs::remove_dir_all(state_dir());
}

/// Returns true when the system resolver lists chai for a domain.
///
/// mDNSResponder reloads resolver files asynchronously, so the check retries
/// for a few seconds before reporting a failure.
pub(crate) fn registered(domain: &str) -> bool {
    for attempt in 0..10 {
        if registered_once(domain) {
            return true;
        }
        if attempt < 9 {
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
    false
}

/// One `scutil --dns` lookup.
fn registered_once(domain: &str) -> bool {
    let Ok(output) = std::process::Command::new("scutil").arg("--dns").output() else {
        return false;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let needle = format!("domain   : {domain}");
    text.split("resolver #")
        .any(|block| block.contains(&needle) && block.contains("nameserver[0] : 127.0.0.1"))
}
