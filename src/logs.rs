//! Antigravity client logs: the newest line that explains a refusal.
//!
//! The app, the IDE and the CLI write their language-server and CLI logs in
//! different places on every platform. `chai doctor` scans all known roots,
//! keeps only fresh evidence (an old log is reported as stale instead of
//! blamed for the current failure) and maps the newest refusal to the layer
//! that owns it: location, plans/licence, verification or an unpatched build.

use std::collections::BTreeSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::checks::Check;

/// A log older than this is stale: it cannot describe the current session.
const STALE_SECS: u64 = 30 * 60;

/// How much of a log tail is read; logs can grow large.
const TAIL_BYTES: u64 = 256 * 1024;

/// What the newest refusal line means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    LocationBlock,
    PlansRefusal,
    Token402,
    AccountLicense,
    Verification,
    Unpatched,
}

impl Verdict {
    pub(crate) fn class(self) -> &'static str {
        match self {
            Self::LocationBlock => "location-block",
            Self::PlansRefusal => "plans-refusal",
            Self::Token402 => "token-402",
            Self::AccountLicense => "account-license",
            Self::Verification => "verification-required",
            Self::Unpatched => "eligibility-gate",
        }
    }

    fn explains(self) -> &'static str {
        match self {
            Self::LocationBlock => {
                "Google answered `location is not supported`; the exit address is refused"
            }
            Self::PlansRefusal => {
                "the unified sign-in plans gate refused the account \
                 (`license_required` / `not eligible`)"
            }
            Self::Token402 => {
                "the OAuth token endpoint answered 402 Payment Required; this is an account, \
                 not a DNS, failure"
            }
            Self::AccountLicense => {
                "the account or licence is refused (`#3501` / SUBSCRIPTION_REQUIRED); \
                 this is not a network or patch layer"
            }
            Self::Verification => {
                "Google asks for account verification; no local patch or relay changes that"
            }
            Self::Unpatched => {
                "the client eligibility gate refused; the local build may still carry the gate"
            }
        }
    }
}

/// One candidate log file.
#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    path: PathBuf,
    modified: u64,
    age_secs: u64,
}

/// Result of scanning all known log locations.
#[derive(Debug)]
pub(crate) struct Report {
    pub(crate) newest: Option<Candidate>,
    newest_verdict: Option<Verdict>,
    pub(crate) stale: bool,
    pub(crate) count: usize,
}

/// `chai doctor` row: the newest Antigravity log and its refusal.
pub(crate) fn doctor_check() -> Check {
    let paths = default_paths();
    let report = scan(&paths);
    let Some(newest) = &report.newest else {
        return Check {
            name: "antigravity logs".to_owned(),
            ok: true,
            detail: "no Antigravity client logs found yet".to_owned(),
        };
    };
    if report.stale {
        return Check {
            name: "antigravity logs".to_owned(),
            ok: true,
            detail: format!(
                "{} log file(s); newest is {} old (stale, not current evidence) - {}",
                report.count,
                crate::ui::age(newest.age_secs),
                newest.path.display()
            ),
        };
    }
    match report.newest_verdict {
        Some(verdict) => Check {
            name: "antigravity logs".to_owned(),
            ok: false,
            detail: format!(
                "newest log ({} old): {} - {}",
                crate::ui::age(newest.age_secs),
                verdict.class(),
                verdict.explains()
            ),
        },
        None => Check {
            name: "antigravity logs".to_owned(),
            ok: true,
            detail: format!(
                "newest log ({} old) has no refusal - {}",
                crate::ui::age(newest.age_secs),
                newest.path.display()
            ),
        },
    }
}

/// Known log roots for the current user.
fn default_paths() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(PathBuf::default, PathBuf::from);
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let platform = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    candidates_for(&home, appdata.as_deref(), platform)
}

/// Candidate paths for one home directory, separated for tests.
fn candidates_for(home: &Path, appdata: Option<&Path>, platform: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if platform == "macos" {
        push_glob(&mut paths, &home.join("Library/Logs/Antigravity"), "*.log");
        for base in [
            home.join("Library/Application Support/Antigravity/logs"),
            home.join("Library/Application Support/antigravity/logs"),
        ] {
            push_logs_tree(&mut paths, &base);
        }
    } else if platform == "windows" {
        if let Some(appdata) = appdata {
            for base in [
                appdata.join("Antigravity/logs"),
                appdata.join("antigravity/logs"),
                appdata.join("Antigravity/User/logs"),
            ] {
                push_logs_tree(&mut paths, &base);
            }
        }
    } else {
        for base in [
            home.join(".config/Antigravity/logs"),
            home.join(".config/antigravity/logs"),
        ] {
            push_logs_tree(&mut paths, &base);
        }
    }
    let gemini = home.join(".gemini");
    for sub in ["antigravity", "antigravity-cli"] {
        let log_dir = gemini.join(sub).join("log");
        push_glob(&mut paths, &log_dir, "cli-*.log");
        push_glob(&mut paths, &log_dir, "language_server*.log");
    }
    // The xdg-style data tree also appears in newer builds.
    for base in [
        home.join(".local/share/Antigravity/logs"),
        home.join(".local/share/antigravity/logs"),
    ] {
        push_logs_tree(&mut paths, &base);
    }
    paths
}

fn push_logs_tree(paths: &mut Vec<PathBuf>, base: &Path) {
    push_glob(paths, base, "*.log");
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            push_glob(paths, &entry.path(), "*.log");
        }
    }
}

fn push_glob(paths: &mut Vec<PathBuf>, dir: &Path, pattern: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .map_or_default(|name| name.to_string_lossy().to_ascii_lowercase());
        if matches_pattern(&name, &pattern.to_ascii_lowercase()) {
            paths.push(path);
        }
    }
}

fn matches_pattern(name: &str, pattern: &str) -> bool {
    match pattern.split_once('*') {
        Some((prefix, suffix)) => {
            name.len() >= prefix.len() + suffix.len()
                && name.starts_with(prefix)
                && name.ends_with(suffix)
        }
        None => name == pattern,
    }
}

/// Scans candidate paths, newest first, deduplicated by file identity.
fn scan(paths: &[PathBuf]) -> Report {
    scan_at(paths, now_secs())
}

fn scan_at(paths: &[PathBuf], now: u64) -> Report {
    let mut seen = BTreeSet::new();
    let mut candidates = Vec::new();
    for path in paths {
        let Ok(metadata) = std::fs::metadata(path) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let key = identity_key(path, &metadata);
        if !seen.insert(key) {
            continue;
        }
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |duration| duration.as_secs());
        candidates.push(Candidate {
            path: path.clone(),
            modified,
            age_secs: now.saturating_sub(modified),
        });
    }
    candidates.sort_by_key(|left| std::cmp::Reverse(left.modified));
    let count = candidates.len();
    let newest = candidates.first().cloned();
    let stale = newest
        .as_ref()
        .is_some_and(|file| file.age_secs > STALE_SECS);
    let newest_verdict = newest
        .as_ref()
        .filter(|_| !stale)
        .and_then(|file| verdict_in_file(&file.path));
    Report {
        newest,
        newest_verdict,
        stale,
        count,
    }
}

#[cfg(unix)]
fn identity_key(_path: &Path, metadata: &std::fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    format!("{}:{}", metadata.dev(), metadata.ino())
}

#[cfg(not(unix))]
fn identity_key(path: &Path, _metadata: &std::fs::Metadata) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_ascii_lowercase()
}

/// Reads the tail of a log and returns the newest refusal verdict.
fn verdict_in_file(path: &Path) -> Option<Verdict> {
    let text = read_tail(path)?;
    verdict_in(&text)
}

fn read_tail(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let start = length.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Classifies the last matching refusal line in `text`.
fn verdict_in(text: &str) -> Option<Verdict> {
    for line in text.lines().rev() {
        let low = line.to_ascii_lowercase();
        if let Some(verdict) = classify_line(&low) {
            return Some(verdict);
        }
    }
    None
}

fn classify_line(low: &str) -> Option<Verdict> {
    if low.contains("failure_kind=license_required")
        || low.contains("failure_kind=licenxe_required")
        || (low.contains("plans.go") && low.contains("not eligible"))
        || low.contains("plans.go") && low.contains("refusal=")
        || low.contains("license_required")
        || low.contains("licenxe_required")
    {
        return Some(Verdict::PlansRefusal);
    }
    if low.contains("402 payment required")
        || (low.contains("status=402") && low.contains("oauth2.googleapis.com"))
    {
        return Some(Verdict::Token402);
    }
    if low.contains("#3501")
        || low.contains("valid license of this product")
        || low.contains("subscription_required")
    {
        return Some(Verdict::AccountLicense);
    }
    if low.contains("verification_required") || low.contains("verification required") {
        return Some(Verdict::Verification);
    }
    if low.contains("location is not supported")
        || low.contains("unsupported_location")
        || low.contains("unsupported-country")
        || low.contains("unsupported_country")
        || low.contains("not available in your location")
        || low.contains("user location")
    {
        return Some(Verdict::LocationBlock);
    }
    if low.contains("not eligible") || low.contains("eligibility check failed") {
        return Some(Verdict::Unpatched);
    }
    None
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "chai-logs-{name}-{}-{}",
            std::process::id(),
            now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("parent");
        }
        std::fs::write(path, text).expect("fixture");
    }

    #[test]
    fn macos_library_logs_and_gemini_language_server_logs_are_found() {
        let home = temp_home("mac");
        let library = home.join("Library/Logs/Antigravity/language_server.log");
        let gemini = home.join(".gemini/antigravity/log/language_server_2026.log");
        write(&library, "ok\n");
        write(&gemini, "ok\n");
        let paths = candidates_for(&home, None, "macos");
        assert!(paths.contains(&library));
        assert!(paths.contains(&gemini));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_newest_file_wins_and_old_evidence_is_ignored() {
        let home = temp_home("newest");
        let old = home.join(".gemini/antigravity/log/cli-old.log");
        let new = home.join("Library/Logs/Antigravity/language_server.log");
        write(&old, "API Error: Reason:UNSUPPORTED_LOCATION\n");
        write(&new, "healthy session\n");
        let old_time = SystemTime::now() - std::time::Duration::from_secs(3600);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&old)
            .expect("old log");
        let _ = file.set_times(std::fs::FileTimes::new().set_modified(old_time));
        drop(file);
        let report = scan(&[old.clone(), new.clone()]);
        assert_eq!(report.newest.as_ref().map(|file| &file.path), Some(&new));
        assert_eq!(report.newest_verdict, None);
        assert!(!report.stale);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_stale_log_is_flagged_not_blamed() {
        let home = temp_home("stale");
        let path = home.join(".gemini/antigravity/log/cli.log");
        write(&path, "failure_kind=license_required\n");
        let report = scan_at(std::slice::from_ref(&path), now_secs() + STALE_SECS + 60);
        assert!(report.newest.is_some());
        assert!(report.stale);
        assert_eq!(report.newest_verdict, None);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn refusal_lines_keep_their_layer() {
        assert_eq!(
            verdict_in("I1212 plans.go:332] refusal=\"not eligible\"\n"),
            Some(Verdict::PlansRefusal)
        );
        assert_eq!(
            verdict_in("failure_kind=licenxe_required\n"),
            Some(Verdict::PlansRefusal)
        );
        assert_eq!(
            verdict_in("Eligibility check failed: not eligible for this feature\n"),
            Some(Verdict::Unpatched)
        );
        assert_eq!(
            verdict_in("[auth-login] status=402 Payment Required (oauth2.googleapis.com)\n"),
            Some(Verdict::Token402)
        );
        // A source line number in a network timeout line is not an HTTP 402.
        assert_eq!(
            verdict_in(
                "W1215 browser.go:402] token refresh failed: Post \
                 \"https://oauth2.googleapis.com/token\": net/http: TLS handshake timeout\n"
            ),
            None
        );
        assert_eq!(
            verdict_in("You do not have a valid license of this product (#3501)\n"),
            Some(Verdict::AccountLicense)
        );
        assert_eq!(
            verdict_in("API Error: {Reason:UNSUPPORTED_LOCATION}\n"),
            Some(Verdict::LocationBlock)
        );
        assert_eq!(
            verdict_in("redirected to https://flow.google.com/unsupported-country\n"),
            Some(Verdict::LocationBlock)
        );
        assert_eq!(
            verdict_in("Eligibility check failed: verification_required\n"),
            Some(Verdict::Verification)
        );
        assert_eq!(
            verdict_in("Eligibility check failed: your current account is not eligible\n"),
            Some(Verdict::Unpatched)
        );
    }

    #[test]
    fn same_file_spelled_twice_is_listed_once() {
        let home = temp_home("dedupe");
        let path = home.join("Library/Logs/Antigravity/language_server.log");
        write(&path, "ok\n");
        let report = scan(&[path.clone(), path.clone()]);
        assert_eq!(report.count, 1);
        let _ = std::fs::remove_dir_all(&home);
    }
}
