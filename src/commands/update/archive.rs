//! Unpacking a release archive.

use std::path::Path;
use std::process::Command;

/// Unpacks `archive` into `directory`.
///
/// Windows ships bsdtar since 10 1803, and it reads zip archives. The previous
/// PowerShell extractor loaded a script module, which can fail when the update
/// runs elevated under an `AllSigned` execution policy; it stays as a fallback
/// for old builds.
pub(super) fn extract(archive: &Path, directory: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        if tar_zip(archive, directory) || powershell_zip(archive, directory) {
            return Ok(());
        }
    }
    #[cfg(not(windows))]
    {
        if Command::new("tar")
            .arg("-xzf")
            .arg(archive)
            .arg("-C")
            .arg(directory)
            .status()
            .is_ok_and(|status| status.success())
        {
            return Ok(());
        }
    }
    Err("cannot extract the downloaded archive".to_owned())
}

#[cfg(windows)]
fn tar_zip(archive: &Path, directory: &Path) -> bool {
    Command::new("tar")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(directory)
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(windows)]
fn powershell_zip(archive: &Path, directory: &Path) -> bool {
    Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "Expand-Archive -Force -Path",
        ])
        .arg(archive)
        .arg("-DestinationPath")
        .arg(directory)
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn unique() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |value| value.as_nanos())
    }

    #[test]
    fn tar_reads_a_zip_archive() {
        let dir = std::env::temp_dir().join(format!(
            "chipai-archive-{}-{}",
            std::process::id(),
            unique()
        ));
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(dir.join("chipai.exe"), b"binary").unwrap();
        let archive = dir.join("chipai.zip");
        let created = Command::new("tar")
            .current_dir(&dir)
            .args(["-a", "-cf"])
            .arg(&archive)
            .arg("chipai.exe")
            .status()
            .unwrap();
        assert!(created.success());
        extract(&archive, &out).unwrap();
        assert_eq!(std::fs::read(out.join("chipai.exe")).unwrap(), b"binary");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
