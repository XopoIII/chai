//! Rate-limited event lines for the service log.
//!
//! The daemon keeps its log in a file; the proxy worker threads have no
//! terminal or `Style`, so failures that only happen inside a tunnel would
//! otherwise vanish. This writer records them concisely, at most once per
//! host per window, without changing the proxy hot path.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Shortest gap between two identical-host failure rows.
const REPEAT_WINDOW: Duration = Duration::from_secs(30);

/// Shared append-only writer for service events.
#[derive(Debug)]
pub(crate) struct Events {
    file: Mutex<File>,
    recent: Mutex<BTreeMap<String, Instant>>,
    offset: i64,
}

impl Events {
    /// Opens the service log for appending, creating its directory when needed.
    pub(crate) fn open(path: &Path) -> Option<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok()?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()?;
        Some(Self {
            file: Mutex::new(file),
            recent: Mutex::new(BTreeMap::new()),
            offset: crate::clock::local_offset_seconds(),
        })
    }

    /// The persistent service log, when the process runs as that service.
    pub(crate) fn service() -> Option<Self> {
        if !crate::config::system_mode() {
            return None;
        }
        Self::open(&crate::service::log_path())
    }

    /// Records one failed proxy connection, suppressing repeats from the same
    /// host inside [`REPEAT_WINDOW`].
    pub(crate) fn gateway_502(&self, host: &str, reason: &str) {
        let now = Instant::now();
        if let Ok(mut recent) = self.recent.lock() {
            if let Some(previous) = recent.get(host)
                && now.duration_since(*previous) < REPEAT_WINDOW
            {
                return;
            }
            recent.insert(host.to_owned(), now);
            if recent.len() > 256 {
                recent.retain(|_, seen| now.duration_since(*seen) < REPEAT_WINDOW);
            }
        }
        let reason = one_line(reason);
        let line = format!("{} ! proxy 502 {host} · {reason}\n", self.stamp());
        if let Ok(mut file) = self.file.lock() {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn stamp(&self) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs());
        let local = (now as i64 + self.offset).rem_euclid(86_400);
        format!(
            "[{:02}:{:02}:{:02}]",
            local / 3_600,
            local % 3_600 / 60,
            local % 60
        )
    }
}

/// Keeps a value on one log line.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|character| match character {
            '\n' | '\r' | '\t' => ' ',
            plain => plain,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_failure_from_the_same_host_is_logged_once() {
        let path = std::env::temp_dir().join(format!("chai-events-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let events = Events::open(&path).expect("event log");
        events.gateway_502("example.com", "every relay stayed silent");
        events.gateway_502("example.com", "every relay stayed silent");
        events.gateway_502("other.example", "every relay stayed silent");
        let text = std::fs::read_to_string(&path).expect("read log");
        assert_eq!(text.lines().count(), 2);
        assert!(text.contains("proxy 502 example.com"));
        assert!(text.contains("proxy 502 other.example"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn newlines_never_break_the_log_format() {
        assert_eq!(one_line("a\nb\tc"), "a b c");
    }
}
