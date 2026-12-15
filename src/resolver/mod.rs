//! System DNS rules for routed domains: macOS resolver files, Windows NRPT,
//! and Linux split DNS through systemd-resolved.
//!
//! Everything written here is either journaled (macOS, Linux) or tagged with a
//! fixed comment (Windows), so `chai revert` and `chai uninstall` remove it.

#[cfg(not(target_os = "linux"))]
use std::collections::BTreeSet;
#[cfg(target_os = "macos")]
use std::path::PathBuf;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod notify;
#[cfg(target_os = "linux")]
pub(crate) use linux::{
    applied_count, apply, apply_lenient, clear_state, has_state, is_root, registered, revert,
};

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

#[cfg(target_os = "macos")]
fn state_dir() -> PathBuf {
    PathBuf::from("/var/tmp/chai-web")
}

#[cfg(target_os = "macos")]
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
#[cfg(target_os = "macos")]
pub(crate) fn has_state() -> bool {
    state_path().exists()
}

/// Returns true when browser rules were left behind by an earlier run.
#[cfg(windows)]
pub(crate) fn has_state() -> bool {
    applied_count() > 0
}

/// Returns true when browser rules were left behind by an earlier run.
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub(crate) fn has_state() -> bool {
    false
}

/// Number of resolver files currently managed by chai.
#[cfg(target_os = "macos")]
pub(crate) fn applied_count() -> usize {
    read_state().len()
}

/// Number of NRPT rules currently managed by chai.
#[cfg(windows)]
pub(crate) fn applied_count() -> usize {
    let script = "@(Get-DnsClientNrptRule | Where-Object { $_.Comment -eq 'chai' }).Count";
    powershell(script)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

/// Number of resolver files currently managed by chai.
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub(crate) fn applied_count() -> usize {
    0
}

/// Returns true when the current process can write `/etc/resolver`.
#[cfg(target_os = "macos")]
pub(crate) fn is_root() -> bool {
    ensure_privileges().is_ok()
}

#[cfg(windows)]
pub(crate) fn is_root() -> bool {
    crate::service::is_root()
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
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

#[cfg(windows)]
pub(crate) fn apply(domains: &BTreeSet<String>, _force: bool) -> Result<usize, String> {
    apply_lenient(domains).map(|report| report.written)
}

/// Adds one NRPT rule per domain, replacing any rule chai added before.
#[cfg(windows)]
pub(crate) fn apply_lenient(domains: &BTreeSet<String>) -> Result<Report, String> {
    if domains.is_empty() {
        return Ok(Report::default());
    }
    let list = domains
        .iter()
        .map(|domain| format!("'{domain}'"))
        .collect::<Vec<_>>()
        .join(",");
    let script = format!(
        "$ErrorActionPreference='Stop'; \
Get-DnsClientNrptRule | Where-Object {{ $_.Comment -eq 'chai' }} | Remove-DnsClientNrptRule -Force; \
foreach ($n in @({list})) {{ Add-DnsClientNrptRule -Namespace \".$n\" -NameServers '127.0.0.1' -Comment 'chai' }}"
    );
    powershell(&script)?;
    flush_cache();
    Ok(Report {
        written: domains.len(),
        skipped: Vec::new(),
    })
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub(crate) fn apply(_domains: &BTreeSet<String>, _force: bool) -> Result<usize, String> {
    Err("browser rules need macOS, Windows or systemd-resolved on Linux".to_owned())
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub(crate) fn apply_lenient(_domains: &BTreeSet<String>) -> Result<Report, String> {
    Err("browser rules need macOS, Windows or systemd-resolved on Linux".to_owned())
}

#[cfg(windows)]
pub(crate) fn revert() -> Result<Vec<String>, String> {
    let script = "$r = @(Get-DnsClientNrptRule | Where-Object { $_.Comment -eq 'chai' }); \
$r | Remove-DnsClientNrptRule -Force; \
$r | ForEach-Object { $_.Namespace }";
    let names = powershell(script)?;
    flush_cache();
    Ok(names
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub(crate) fn revert() -> Result<Vec<String>, String> {
    Err("browser rules need macOS, Windows or systemd-resolved on Linux".to_owned())
}

/// Removes the resolver journal directory after a full uninstall.
#[cfg(windows)]
pub(crate) fn clear_state() {}

/// Runs a PowerShell command and returns its trimmed stdout.
#[cfg(windows)]
pub(crate) fn powershell(script: &str) -> Result<String, String> {
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .map_err(|error| format!("cannot run powershell: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(if error.is_empty() {
            "powershell returned an error".to_owned()
        } else {
            error
        })
    }
}

/// Removes the resolver journal directory after a full uninstall.
#[cfg(target_os = "macos")]
pub(crate) fn clear_state() {
    let _ = std::fs::remove_dir_all(state_dir());
}

/// Removes the resolver journal directory after a full uninstall.
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub(crate) fn clear_state() {}

/// Returns true when the system resolver lists chai for a domain.
///
/// mDNSResponder reloads resolver files asynchronously, so the check retries
/// for a few seconds before reporting a failure.
#[cfg(target_os = "macos")]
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
#[cfg(target_os = "macos")]
fn registered_once(domain: &str) -> bool {
    let Ok(output) = std::process::Command::new("scutil").arg("--dns").output() else {
        return false;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let needle = format!("domain   : {domain}");
    text.split("resolver #")
        .any(|block| block.contains(&needle) && block.contains("nameserver[0] : 127.0.0.1"))
}

/// Returns true when an NRPT rule tagged `chai` covers the domain.
#[cfg(windows)]
pub(crate) fn registered(domain: &str) -> bool {
    let script = format!(
        "$r = @(Get-DnsClientNrptRule | Where-Object {{ $_.Comment -eq 'chai' -and $_.Namespace -eq '.{domain}' }}); \
         if ($r.Count -gt 0) {{ 'yes' }}"
    );
    powershell(&script).is_ok_and(|text| text.trim() == "yes")
}

/// Resolver registration is macOS, Linux or Windows.
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub(crate) fn registered(_domain: &str) -> bool {
    false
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
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("ipconfig")
            .arg("/flushdns")
            .status();
        notify::dnscache();
    }
}
