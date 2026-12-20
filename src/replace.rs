//! Replacing the installed binary, including while it is still running.
//!
//! Windows cannot overwrite a mapped executable. The replacement is copied next
//! to the target and renamed into place; when the old image is still locked, it
//! is moved aside first and the service deletes the `.old` file on its next
//! start.

use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

/// How long to wait for a stopped service to release the running image.
const RETRIES: u32 = 10;
const RETRY_WAIT: Duration = Duration::from_millis(200);

pub(crate) fn is_busy(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::PermissionDenied
        || (cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33)))
}

/// Formats a failed replacement, naming a program that still holds the file.
pub(crate) fn replacement_error(target: &Path, error: &std::io::Error) -> String {
    format!(
        "cannot replace {}: {error}{}",
        target.display(),
        if is_busy(error) {
            "; the file is still in use, close the program using it and retry"
        } else {
            ""
        }
    )
}

pub(crate) fn replace(source: &Path, target: &Path) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    let temporary = target.with_extension("new");
    std::fs::copy(source, &temporary)
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755));
    }
    for _ in 0..RETRIES {
        if std::fs::rename(&temporary, target).is_ok() {
            return Ok(());
        }
        sleep(RETRY_WAIT);
    }
    let old = target.with_extension("old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(target, &old).map_err(|error| replacement_error(target, &error))?;
    std::fs::rename(&temporary, target).map_err(|error| replacement_error(target, &error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_file_is_named_in_the_error() {
        let target = Path::new("/opt/agy");
        let busy = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        let message = replacement_error(target, &busy);
        assert!(message.contains("in use"), "{message}");
        let missing = std::io::Error::new(std::io::ErrorKind::NotFound, "gone");
        let message = replacement_error(target, &missing);
        assert!(!message.contains("in use"), "{message}");
    }

    #[test]
    fn replaces_the_target_and_keeps_no_temporary_file() {
        let directory = std::env::temp_dir().join(format!("chai-replace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let source = directory.join("source");
        let target = directory.join("target");
        std::fs::write(&source, "new").unwrap();
        std::fs::write(&target, "old").unwrap();

        replace(&source, &target).unwrap();

        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        assert!(!target.with_extension("new").exists());
        assert!(!target.with_extension("old").exists());
        let _ = std::fs::remove_dir_all(&directory);
    }
}
