//! The last configuration that produced a working model request.
//!
//! `chai check` runs `agy models` through the proxy, so a success is the only
//! proof that the whole path works: relays, DNS, patch and account. The config
//! that produced it is saved here, and `chai doctor --fix` puts it back when the
//! current file has no usable relay path at all. One file, newest success wins:
//! this is a repair aid, not a history.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// First line of the file, so a stray copy is recognisable.
const HEADER: &str = "# chai last good config";

/// Upper bound on a snapshot; a config larger than this is not a chai config.
const MAX_BYTES: usize = 64 * 1024;

fn path() -> PathBuf {
    crate::config::data_dir().join("last-good.conf")
}

/// Saves the current configuration after a successful live check.
pub(crate) fn save() {
    let Ok(text) = std::fs::read_to_string(crate::config::config_path()) else {
        return;
    };
    save_at(&path(), &text);
}

/// Returns the saved configuration, or `None` when there is no usable snapshot.
pub(crate) fn load() -> Option<String> {
    load_at(&path())
}

/// Writes the snapshot back to the user configuration file.
///
/// The service reads the system copy, which needs administrator rights; callers
/// report that path so the user can copy it there or reinstall.
pub(crate) fn restore() -> Result<PathBuf, String> {
    let text = load()
        .ok_or_else(|| "no snapshot yet; `chai check` saves one after a success".to_owned())?;
    let target = crate::config::config_path();
    write(&target, &text).map_err(|error| format!("cannot write {}: {error}", target.display()))?;
    Ok(target)
}

/// Saves `text` under the header with the time it was recorded.
fn save_at(path: &Path, text: &str) {
    let mut out = String::with_capacity(text.len() + 64);
    let _ = writeln!(out, "{HEADER}");
    let _ = writeln!(out, "# recorded {}", now());
    out.push_str(text);
    write(path, &out).ok();
}

/// Reads a snapshot, skipping the header lines.
fn load_at(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    if text.len() > MAX_BYTES {
        return None;
    }
    let mut body = String::new();
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        body.push_str(line);
        body.push('\n');
    }
    (!body.trim().is_empty()).then_some(body)
}

/// Writes atomically; a failed write leaves the previous file in place.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        crate::config::private_dir(parent)?;
    }
    let temporary = path.with_extension("conf.tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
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
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temporary() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let unique = std::process::id() as u64;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.subsec_nanos());
        // Two tests can reach this line in the same clock tick, so a counter
        // keeps their files apart.
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("chai-last-good-{unique}-{nanos}-{sequence}.conf"))
    }

    #[test]
    fn a_saved_config_round_trips_without_the_header() {
        let path = temporary();
        save_at(&path, "relay = 45.91.138.24\nsmart_dns = yes\n");
        let text = load_at(&path).expect("a saved snapshot is readable");
        assert_eq!(text, "relay = 45.91.138.24\nsmart_dns = yes\n");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_missing_snapshot_is_none() {
        let path = temporary().with_extension("absent");
        assert!(load_at(&path).is_none());
    }

    #[test]
    fn an_empty_snapshot_is_not_restored() {
        let path = temporary();
        save_at(&path, "   \n");
        assert!(load_at(&path).is_none());
        let _ = std::fs::remove_file(&path);
    }
}
