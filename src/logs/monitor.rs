//! Fresh-refusal tracking over the Antigravity logs for the service loop.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::{TAIL_BYTES, Verdict, classify_line, default_paths};

/// Watches Antigravity logs for region refusals appended while the service runs.
#[derive(Debug, Default)]
pub(crate) struct Monitor {
    seen: BTreeMap<PathBuf, u64>,
    initialized: bool,
}

impl Monitor {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns the log when it gained a location refusal since the last call.
    pub(crate) fn location_block(&mut self) -> Option<PathBuf> {
        self.poll(&default_paths())
    }

    pub(super) fn poll(&mut self, paths: &[PathBuf]) -> Option<PathBuf> {
        if !self.initialized {
            for path in paths {
                if let Ok(len) = std::fs::metadata(path).map(|meta| meta.len()) {
                    self.seen.insert(path.clone(), len);
                }
            }
            self.initialized = true;
            return None;
        }
        let mut found = None;
        for path in paths {
            let Ok(len) = std::fs::metadata(path).map(|meta| meta.len()) else {
                continue;
            };
            let start = self.seen.get(path).copied().unwrap_or(0);
            let begin = if len >= start {
                start.max(len.saturating_sub(TAIL_BYTES))
            } else {
                len.saturating_sub(TAIL_BYTES)
            };
            self.seen.insert(path.clone(), len);
            if len <= begin {
                continue;
            }
            if let Some(chunk) = read_range(path, begin, len - begin)
                && location_block_in(&chunk)
            {
                found.get_or_insert_with(|| path.clone());
            }
        }
        found
    }
}

/// Reads at most one tail window starting at `start`.
fn read_range(path: &Path, start: u64, len: u64) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(len.min(TAIL_BYTES))
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// True when any line in `text` names a location refusal.
fn location_block_in(text: &str) -> bool {
    text.lines().any(|line| {
        matches!(
            classify_line(&line.to_ascii_lowercase()),
            Some(Verdict::LocationBlock | Verdict::AICodeRegion)
        )
    })
}
