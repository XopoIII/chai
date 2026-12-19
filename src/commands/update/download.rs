//! Downloading, size checks and private staging for release updates.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use super::fetch::DOWNLOADS;
use crate::sha256;

/// A private staging directory removed when the update ends.
pub(super) struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn temp_suffix() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let mut mixed = (nanos as u64)
        ^ ((nanos >> 64) as u64).rotate_left(17)
        ^ ((std::process::id() as u64) << 32);
    mixed ^= mixed >> 33;
    mixed = mixed.wrapping_mul(0xff51_afd7_ed55_8ccd);
    mixed ^= mixed >> 33;
    mixed
}

fn create_private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        std::fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir(path)
    }
}

/// Creates a `0700` staging directory with an unpredictable name.
pub(super) fn temp_update_dir() -> Result<TempDir, String> {
    let base = std::env::temp_dir();
    let seed = temp_suffix();
    for attempt in 0..16_u64 {
        let suffix = seed
            .wrapping_add(attempt.wrapping_mul(0x9e37_79b9_7f4a_7c15))
            .rotate_left((attempt as u32).wrapping_mul(7));
        let path = base.join(format!("chai-update-{suffix:016x}"));
        match create_private_dir(&path) {
            Ok(()) => return Ok(TempDir { path }),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(format!(
                    "cannot create the update directory {}: {error}",
                    path.display()
                ));
            }
        }
    }
    Err("cannot create a private update directory".to_owned())
}

/// Downloads `url` into `path`, returning the number of bytes received.
pub(super) fn download(url: &str, path: &Path) -> Result<u64, String> {
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "120",
            "--retry",
            "2",
            "--retry-delay",
            "1",
            "-w",
            "%{size_download}",
            url,
            "-o",
        ])
        .arg(path)
        .output()
        .map_err(|error| format!("cannot run curl: {error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if detail.is_empty() {
            format!("cannot download {url}")
        } else {
            format!("cannot download {url}: {detail}")
        });
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<u64>()
        .map_err(|_| format!("cannot read the download size for {url}"))
}

/// Checks the asset size when the API reported one, then its SHA-256 from
/// `checksums.txt`.
pub(super) fn verify(
    directory: &Path,
    asset: &str,
    archive: &Path,
    expected_size: Option<u64>,
) -> Result<(), String> {
    let size = std::fs::metadata(archive)
        .map_err(|error| format!("cannot read the downloaded asset: {error}"))?
        .len();
    if let Some(expected) = expected_size
        && size != expected
    {
        return Err(format!(
            "size mismatch for {asset}: expected {expected} bytes, got {size}"
        ));
    }
    let sums = directory.join("checksums.txt");
    download(&format!("{DOWNLOADS}/checksums.txt"), &sums)?;
    let text = std::fs::read_to_string(&sums)
        .map_err(|error| format!("cannot read checksums: {error}"))?;
    let expected = parse_checksum(&text, asset)
        .ok_or_else(|| format!("checksums.txt has no entry for {asset}"))?;
    let actual =
        sha256::file_hex(archive).map_err(|error| format!("cannot hash the download: {error}"))?;
    if expected.eq_ignore_ascii_case(&actual) {
        Ok(())
    } else {
        Err(format!(
            "checksum mismatch for {asset}: expected {expected}, got {actual}"
        ))
    }
}

fn parse_checksum(text: &str, asset: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        (name == asset).then(|| hash.to_owned())
    })
}

#[cfg(test)]
#[path = "download_tests.rs"]
mod tests;
