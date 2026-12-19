//! Update-check timestamps, retry backoff and diagnostics state.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config;

/// Growing pauses before the daily check tries the network again.
const FAILURE_BACKOFF_SECS: &[u64] = &[15, 60, 5 * 60, 15 * 60, 60 * 60];
/// Longest pause the schedule reaches.
const FAILURE_RETRY_MAX_SECS: u64 = 60 * 60;

pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |value| value.as_secs())
}

fn read_stamp(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path)
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
}

fn stamp_dirs() -> Vec<PathBuf> {
    let user = config::data_dir();
    let system = config::system_data_dir();
    if user == system {
        vec![user]
    } else {
        vec![user, system]
    }
}

/// Wait before retrying after `attempt` consecutive failures (1-based).
fn failure_wait(attempt: u64) -> u64 {
    let index = usize::try_from(attempt.saturating_sub(1))
        .unwrap_or(usize::MAX)
        .min(FAILURE_BACKOFF_SECS.len().saturating_sub(1));
    FAILURE_BACKOFF_SECS
        .get(index)
        .copied()
        .unwrap_or(FAILURE_RETRY_MAX_SECS)
}

fn due_from(check: Option<u64>, failure: Option<(u64, u64)>, now: u64) -> bool {
    if let Some((failed, attempts)) = failure
        && now.saturating_sub(failed) < failure_wait(attempts)
    {
        return false;
    }
    check.is_none_or(|last| now.saturating_sub(last) >= 24 * 60 * 60)
}

/// True when a daily check is due; the stamp lives in the state directory.
pub(crate) fn due() -> bool {
    let directory = config::data_dir();
    let check = read_stamp(&directory.join("last-update-check"));
    let failure = read_stamp(&directory.join("last-update-failure")).map(|failed| {
        let attempts = read_stamp(&directory.join("last-update-failure-count")).unwrap_or(1);
        (failed, attempts.max(1))
    });
    due_from(check, failure, now())
}

/// Records that a check just happened, so the next one waits a day.
pub(crate) fn mark_checked() {
    let path = config::data_dir().join("last-update-check");
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, format!("{}\n", now()));
    for directory in stamp_dirs() {
        let _ = std::fs::remove_file(directory.join("last-update-failure"));
        let _ = std::fs::remove_file(directory.join("last-update-failure-count"));
        let _ = std::fs::remove_file(directory.join("last-update-error"));
    }
}

/// Records a failed auto-update and the reason, so the next attempt waits for
/// a growing pause and `doctor` can name it.
pub(crate) fn note_failure(error: &str) {
    let directory = config::data_dir();
    if let Some(parent) = directory.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::create_dir_all(&directory);
    let previous = read_stamp(&directory.join("last-update-failure"));
    let attempts = if previous.is_some() {
        read_stamp(&directory.join("last-update-failure-count"))
            .unwrap_or(0)
            .saturating_add(1)
            .min(10)
    } else {
        1
    };
    let _ = std::fs::write(
        directory.join("last-update-failure"),
        format!("{}\n", now()),
    );
    let _ = std::fs::write(
        directory.join("last-update-failure-count"),
        format!("{attempts}\n"),
    );
    let clean: String = error
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(240)
        .collect();
    let _ = std::fs::write(directory.join("last-update-error"), clean);
}

/// How long the next automatic retry still waits, when a failure is recent.
pub(crate) fn failure_retry_secs() -> Option<u64> {
    let directory = config::data_dir();
    let failed = read_stamp(&directory.join("last-update-failure"))?;
    let attempts = read_stamp(&directory.join("last-update-failure-count"))
        .unwrap_or(1)
        .max(1);
    let wait = failure_wait(attempts);
    let remaining = wait.saturating_sub(now().saturating_sub(failed));
    (remaining > 0).then_some(remaining)
}

/// How long ago the last update check ran, across user and service state.
pub(crate) fn last_check_secs() -> Option<u64> {
    let current = now();
    stamp_dirs()
        .into_iter()
        .filter_map(|directory| read_stamp(&directory.join("last-update-check")))
        .map(|stamp| current.saturating_sub(stamp))
        .min()
}

/// Age and reason of the last failed auto-update, when one is recent.
pub(crate) fn last_failure() -> Option<(u64, String)> {
    let current = now();
    let mut found: Option<(u64, String)> = None;
    for directory in stamp_dirs() {
        let Some(stamp) = read_stamp(&directory.join("last-update-failure")) else {
            continue;
        };
        let age = current.saturating_sub(stamp);
        if found.as_ref().is_some_and(|(old, _)| *old <= age) {
            continue;
        }
        let error = std::fs::read_to_string(directory.join("last-update-error"))
            .unwrap_or_else(|_| "unknown error".to_owned());
        found = Some((age, error.trim().to_owned()));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_backs_off_in_growing_steps() {
        let day = 24 * 60 * 60;
        assert!(due_from(None, None, 1_000));
        assert!(!due_from(Some(0), None, day - 1));
        assert!(due_from(Some(0), None, day));
        assert!(!due_from(None, Some((1_000, 1)), 1_000 + 14));
        assert!(due_from(None, Some((1_000, 1)), 1_000 + 15));
        assert!(!due_from(None, Some((1_000, 2)), 1_000 + 59));
        assert!(due_from(None, Some((1_000, 2)), 1_000 + 60));
        assert!(!due_from(None, Some((1_000, 3)), 1_000 + 299));
        assert!(due_from(None, Some((1_000, 3)), 1_000 + 300));
        assert!(!due_from(None, Some((1_000, 9)), 1_000 + 3_599));
        assert!(due_from(None, Some((1_000, 9)), 1_000 + 3_600));
        assert_eq!(failure_wait(0), 15);
        assert_eq!(failure_wait(100), 3_600);
    }
}
