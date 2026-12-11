//! When the model last answered a real request.
//!
//! A listening proxy and a routed domain prove nothing about the account: the
//! API can still reject the region or the quota. `chipai check` runs `agy models`
//! through the proxy, and a successful run is recorded here, so the status
//! screen shows an age instead of claiming that everything works because a
//! port answers.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The stamp lives next to the other state.
fn path() -> PathBuf {
    crate::config::data_dir().join("model.stamp")
}

/// Records a successful run with the number of models it listed.
pub(crate) fn record(models: usize) {
    record_at(&path(), models);
}

/// Seconds since the last successful run and the model count it saw.
pub(crate) fn last() -> Option<(u64, usize)> {
    last_at(&path())
}

fn record_at(path: &Path, models: usize) {
    let Some(parent) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let _ = std::fs::write(path, format!("{}\t{models}\n", now()));
}

fn last_at(path: &Path) -> Option<(u64, usize)> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut parts = text.trim().split('\t');
    let at: u64 = parts.next()?.parse().ok()?;
    let models: usize = parts.next()?.parse().ok()?;
    Some((now().saturating_sub(at), models))
}

/// Seconds since the Unix epoch, or zero when the clock is before it.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary() -> PathBuf {
        let unique = std::process::id() as u64;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.subsec_nanos());
        std::env::temp_dir().join(format!("chipai-model-{unique}-{nanos}"))
    }

    #[test]
    fn a_recorded_run_reports_its_age_and_count() {
        let path = temporary();
        record_at(&path, 7);
        let (age, models) = last_at(&path).expect("a recorded run is readable");
        assert!(age < 60);
        assert_eq!(models, 7);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_missing_stamp_is_none() {
        let path = temporary().with_extension("absent");
        assert!(last_at(&path).is_none());
    }

    #[test]
    fn a_broken_stamp_is_none() {
        let path = temporary();
        std::fs::write(&path, "not a stamp").unwrap();
        assert!(last_at(&path).is_none());
        let _ = std::fs::remove_file(&path);
    }
}
