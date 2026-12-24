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

mod monitor;
pub(crate) use monitor::Monitor;

/// A log older than this is stale: it cannot describe the current session.
const STALE_SECS: u64 = 30 * 60;

/// How much of a log tail is read; logs can grow large.
const TAIL_BYTES: u64 = 256 * 1024;

/// What the newest refusal line means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    LocationBlock,
    TlsError,
    PlansRefusal,
    NoSubscription,
    Token402,
    AccountLicense,
    Verification,
    Unpatched,
}

impl Verdict {
    pub(crate) fn class(self) -> &'static str {
        match self {
            Self::LocationBlock => "location-block",
            Self::TlsError => "tls-error",
            Self::PlansRefusal => "plans-refusal",
            Self::NoSubscription => "no-subscription",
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
            Self::TlsError => "TLS certificate rejected; check clock, proxy or trust store",
            Self::PlansRefusal => {
                "the unified sign-in plans gate refused the account \
                 (`license_required` / `not eligible`)"
            }
            Self::NoSubscription => {
                "the account has no plan or paid tier for this surface \
                 (`no paid tier` / `0 listed`); this is an account layer"
            }
            Self::Token402 => {
                "the OAuth token endpoint answered 402 Payment Required; this is an account, \
                 not a DNS, failure"
            }
            Self::AccountLicense => {
                "account, billing, prepaid, org policy or model availability refused \
                 (`#3501` / SUBSCRIPTION_REQUIRED / paid billing / org policy)"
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

/// Known log roots for the current user and the local accounts a service may run for.
fn default_paths() -> Vec<PathBuf> {
    let current_home = crate::users::current_home();
    let mut homes: Vec<PathBuf> = current_home.iter().cloned().collect();
    add_local_homes(&mut homes);
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let platform = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    let mut paths = Vec::new();
    for home in &homes {
        // A profile discovered under another account carries its own Roaming
        // directory; only the current profile may use a redirected `%APPDATA%`.
        let own_appdata;
        let appdata = if current_home.as_deref() == Some(home.as_path()) {
            appdata.as_deref()
        } else {
            own_appdata = home.join("AppData").join("Roaming");
            Some(own_appdata.as_path())
        };
        paths.extend(candidates_for(home, appdata, platform));
    }
    paths.sort();
    paths.dedup();
    paths
}

/// Candidate paths for one home directory, separated for tests.
fn candidates_for(home: &Path, appdata: Option<&Path>, platform: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if platform == "macos" {
        push_glob(&mut paths, &home.join("Library/Logs/Antigravity"), "*.log");
        push_glob(
            &mut paths,
            &home.join("Library/Logs/Antigravity IDE"),
            "*.log",
        );
        for base in [
            home.join("Library/Application Support/Antigravity/logs"),
            home.join("Library/Application Support/antigravity/logs"),
        ] {
            push_logs_tree(&mut paths, &base);
        }
        push_logs_deep(
            &mut paths,
            &home.join("Library/Application Support/Antigravity IDE/logs"),
            5,
        );
    } else if platform == "windows" {
        if let Some(appdata) = appdata {
            for base in [
                appdata.join("Antigravity/logs"),
                appdata.join("antigravity/logs"),
                appdata.join("Antigravity/User/logs"),
            ] {
                push_logs_tree(&mut paths, &base);
            }
            // The IDE writes one directory per window under `logs`; the
            // extension host output there carries the same refusal lines.
            push_logs_deep(&mut paths, &appdata.join("Antigravity IDE/logs"), 5);
        }
    } else {
        for base in [
            home.join(".config/Antigravity/logs"),
            home.join(".config/antigravity/logs"),
        ] {
            push_logs_tree(&mut paths, &base);
        }
        push_logs_deep(&mut paths, &home.join(".config/Antigravity IDE/logs"), 5);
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

/// Collects `.log` files a bounded number of directories below `base`.
fn push_logs_deep(paths: &mut Vec<PathBuf>, base: &Path, depth: u8) {
    push_glob(paths, base, "*.log");
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            push_logs_deep(paths, &entry.path(), depth - 1);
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
    crate::path_resolve::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_ascii_lowercase()
}

/// Adds other local accounts so a root service can read the user's CLI logs.
fn add_local_homes(homes: &mut Vec<PathBuf>) {
    #[cfg(unix)]
    for root in ["/Users", "/home"] {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && !homes.contains(&path) {
                homes.push(path);
            }
        }
    }
    #[cfg(windows)]
    if crate::config::system_mode() {
        for home in crate::users::homes() {
            if !homes.contains(&home) {
                homes.push(home);
            }
        }
    }
    #[cfg(not(any(unix, windows)))]
    let _ = homes;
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
///
/// A token endpoint 402 that follows a location refusal is a consequence of
/// that refusal, not a separate account verdict: in one log the location block
/// keeps priority over a later 402 line.
fn verdict_in(text: &str) -> Option<Verdict> {
    let mut newest = None;
    let mut location = false;
    for line in text.lines().rev() {
        let low = line.to_ascii_lowercase();
        if let Some(verdict) = classify_line(&low) {
            if verdict == Verdict::LocationBlock {
                location = true;
            }
            if newest.is_none() {
                newest = Some(verdict);
            }
        }
    }
    match newest {
        Some(Verdict::Token402) if location => Some(Verdict::LocationBlock),
        other => other,
    }
}

fn no_subscription_line(low: &str) -> bool {
    if low.contains("loadcodeassist response has no paid tier") {
        return true;
    }
    let unified = low.contains("plans of the unified session: 0 listed;");
    let personal = low.contains("(err=<nil>, refusal=\"\", shown=false)");
    // A workspace with its own clean lookup is not a missing personal plan.
    let workspace_business =
        low.contains("workspace: true") && !low.contains("(err=<nil>, shown=false)");
    unified && personal && !workspace_business
}

fn classify_line(low: &str) -> Option<Verdict> {
    if low.contains("tls certificate error")
        || low.contains("tls: failed to verify certificate")
        || low.contains("x509: certificate")
    {
        return Some(Verdict::TlsError);
    }
    if no_subscription_line(low) {
        return Some(Verdict::NoSubscription);
    }
    if low.contains("location is not eligible") || low.contains("detected location") {
        return Some(Verdict::LocationBlock);
    }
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
        || (low.contains("payment required") && low.contains("oauth2.googleapis.com"))
        || (low.contains("status=402") && low.contains("oauth2.googleapis.com"))
    {
        return Some(Verdict::Token402);
    }
    if low.contains("#3501")
        || low.contains("valid license of this product")
        || low.contains("subscription_required")
        || low.contains("eligible paid billing account")
        || low.contains("disallowed by organization policy")
        || low.contains("requested model is not available for this account")
        || low.contains("model_not_available_for_account")
        || low.contains("prepaid")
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
#[path = "logs_tests.rs"]
mod tests;
