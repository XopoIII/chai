//! Backup metadata, including the oversized records of the first release.

use std::path::Path;

use crate::sha256;

/// Reads a backup's metadata, shrinking one written by the first release.
///
/// 0.18.1 hex-encoded the whole binary into the `sha256=` value, which made the
/// `.meta` file as large as the backup. Its tail still carries the source path,
/// so the record is rebuilt from there with a real hash.
pub(super) fn fields(meta: &Path, backup: &Path) -> Option<(String, String, String)> {
    let size = std::fs::metadata(meta).ok()?.len();
    if size > 1_048_576 && !repair(meta, backup) {
        return None;
    }
    let text = std::fs::read_to_string(meta).ok()?;
    let mut version = String::new();
    let mut hash = String::new();
    let mut source = String::new();
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("version=") {
            value.trim().clone_into(&mut version);
        } else if let Some(value) = line.strip_prefix("sha256=") {
            value.trim().clone_into(&mut hash);
        } else if let Some(value) = line.strip_prefix("source=") {
            value.trim().clone_into(&mut source);
        }
    }
    Some((version, hash, source))
}

fn repair(meta: &Path, backup: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(meta) else {
        return false;
    };
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return false;
    };
    if file
        .seek(SeekFrom::Start(len.saturating_sub(4096)))
        .is_err()
    {
        return false;
    }
    let mut tail = Vec::new();
    if file.read_to_end(&mut tail).is_err() {
        return false;
    }
    let text = String::from_utf8_lossy(&tail);
    let Some(source) = text
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("source="))
    else {
        return false;
    };
    let source = source.trim().to_owned();
    let Ok(hash) = sha256::file_hex(backup) else {
        return false;
    };
    let version = Path::new(&source)
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| name != "bin" && name != "resources")
        .unwrap_or_else(|| "unknown".to_owned());
    let size = std::fs::metadata(backup).map_or(0, |metadata| metadata.len());
    let contents = format!("version={version}\nsize={size}\nsha256={hash}\nsource={source}\n");
    crate::atomic::write_atomic(meta, contents.as_bytes()).is_ok()
}
