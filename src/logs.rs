//! Antigravity client logs: the newest line that explains a refusal.
//!
//! The app, the IDE and the CLI write their language-server and CLI logs in
//! different places on every platform. `chai doctor` scans all known roots,
//! keeps only fresh evidence (an old log is reported as stale instead of
//! blamed for the current failure) and maps the newest refusal to the layer
//! that owns it: location, plans/licence, verification, an unpatched build or
//! a failed API path (network timeout and missing model catalog).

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
    AICodeRegion,
    TlsError,
    PlansRefusal,
    NoSubscription,
    Token402,
    AccountLicense,
    Verification,
    Unpatched,
    NetworkTimeout,
    ModelCatalog,
}

impl Verdict {
    pub(crate) fn class(self) -> &'static str {
        match self {
            Self::LocationBlock => "location-block",
            Self::AICodeRegion => "aicode-location",
            Self::TlsError => "tls-error",
            Self::PlansRefusal => "plans-refusal",
            Self::NoSubscription => "no-subscription",
            Self::Token402 => "token-402",
            Self::AccountLicense => "account-license",
            Self::Verification => "verification-required",
            Self::Unpatched => "eligibility-gate",
            Self::NetworkTimeout => "network-timeout",
            Self::ModelCatalog => "model-catalog",
        }
    }

    fn explains(self) -> &'static str {
        match self {
            Self::LocationBlock => {
                "Google refused the exit by location (`location is not supported` / \
                 `not available in your location`); the relay address is refused"
            }
            Self::AICodeRegion => {
                "AICode/Mendel (Gemini 4 Neon/Carbon) refused the exit by region; classic \
                 Gemini/Claude models may still work - try another relay"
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
                "Google asks for account verification; complete it in the browser with the \
                 same account and retry - no local patch or relay changes that"
            }
            Self::Unpatched => {
                "the client eligibility gate refused; the local build may still carry the gate"
            }
            Self::NetworkTimeout => {
                "Antigravity API requests timed out (TLS handshake or deadline exceeded) - \
                 the relay or proxy path did not answer; check `chai doctor` and retry"
            }
            Self::ModelCatalog => {
                "the client could not pick a plan model (`plan model not specified`) because \
                 the model catalog request failed; check the API path with `chai check` and retry"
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
    /// The fresh log that carries `newest_verdict`, when one did.
    evidence: Option<Candidate>,
    error_id: Option<String>,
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
    match (&report.newest_verdict, &report.evidence) {
        (Some(verdict), Some(evidence)) => {
            let error = report
                .error_id
                .as_deref()
                .map_or_else(String::new, |id| format!(" - error id {id}"));
            Check {
                name: "antigravity logs".to_owned(),
                ok: false,
                detail: format!(
                    "recent log ({} old): {} - {} - {}{error}",
                    crate::ui::age(evidence.age_secs),
                    verdict.class(),
                    verdict.explains(),
                    evidence.path.display()
                ),
            }
        }
        _ => Check {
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

mod paths;

#[cfg(test)]
use paths::candidates_for;
use paths::default_paths;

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
    // A long-lived session log can sit behind a newer short-lived `cli-*.log`
    // from an `agy usage` or discovery run. Every fresh candidate is checked
    // newest first, so the short run cannot hide a refusal still in play.
    let mut evidence = None;
    let mut newest_verdict = None;
    let mut error_id = None;
    if !stale {
        for file in &candidates {
            if file.age_secs > STALE_SECS {
                break;
            }
            if let Some((verdict, id)) = evidence_in_file(&file.path) {
                evidence = Some(file.clone());
                newest_verdict = Some(verdict);
                error_id = id;
                break;
            }
        }
    }
    Report {
        newest,
        newest_verdict,
        evidence,
        error_id,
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

/// Reads the tail of a log and returns the newest refusal verdict with the
/// verification error id when that refusal is a verification request.
fn evidence_in_file(path: &Path) -> Option<(Verdict, Option<String>)> {
    let text = read_tail(path)?;
    let verdict = verdict_in(&text)?;
    let error_id = (verdict == Verdict::Verification)
        .then(|| crate::checks::error_id_in(&text))
        .flatten();
    Some((verdict, error_id))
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
            if matches!(verdict, Verdict::LocationBlock | Verdict::AICodeRegion) {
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

/// AICode/Mendel (Gemini 4 Neon/Carbon) has its own regional gate on
/// `aicode.googleapis.com`. A refusal there can appear while the classic
/// Gemini/Claude path through the same relay keeps working.
fn aicode_region_line(low: &str) -> bool {
    let aicode = low.contains("aicode_fallback")
        || low.contains("aicode request")
        || low.contains("aicode.googleapis.com")
        || low.contains("aicode_mendel");
    let refused = low.contains("location is not eligible")
        || low.contains("detected location")
        || low.contains("location is not supported");
    aicode && refused
}

fn classify_line(low: &str) -> Option<Verdict> {
    if low.contains("tls certificate error")
        || low.contains("tls: failed to verify certificate")
        || low.contains("x509: certificate")
    {
        return Some(Verdict::TlsError);
    }
    if low.contains("plan model not specified") {
        return Some(Verdict::ModelCatalog);
    }
    // Telemetry retries to play.googleapis.com cannot reach the host from
    // filtered networks and do not affect the session, so they are not a
    // failure of the client path.
    let network = low.contains("tls handshake timeout")
        || low.contains("context deadline exceeded")
        || low.contains("client.timeout exceeded")
        || low.contains("connection timed out");
    if network && !low.contains("play.googleapis.com/log") {
        return Some(Verdict::NetworkTimeout);
    }
    if no_subscription_line(low) {
        return Some(Verdict::NoSubscription);
    }
    if aicode_region_line(low) {
        return Some(Verdict::AICodeRegion);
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
