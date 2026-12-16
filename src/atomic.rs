//! Atomic file replacement for patched binaries.
//!
//! Two processes patching the same copy must not write the same temporary
//! file or replace each other's work, so every target has an advisory lock and
//! a unique staged file. The staged file is synced and, on macOS, signed and
//! verified before it is renamed over the target; a failed signature leaves
//! the original untouched.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::sleep;
use std::time::{Duration, SystemTime};

static SEQUENCE: AtomicU64 = AtomicU64::new(1);

/// How long to wait for another patcher holding the same target.
const LOCK_WAIT: Duration = Duration::from_secs(3);

/// A lock older than this belongs to a crashed process and is reclaimed.
const LOCK_STALE: Duration = Duration::from_mins(5);

/// An advisory lock guarding one target path until dropped.
#[derive(Debug)]
pub(crate) struct Lock {
    path: PathBuf,
}

impl Lock {
    pub(crate) fn acquire(target: &Path) -> Result<Self, String> {
        let path = lock_path(target);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let started = SystemTime::now();
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut file) => {
                    let _ = writeln!(file, "pid={}\ntime={}", std::process::id(), now());
                    return Ok(Self { path });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    if let Ok(metadata) = std::fs::metadata(&path)
                        && let Ok(modified) = metadata.modified()
                        && SystemTime::now()
                            .duration_since(modified)
                            .is_ok_and(|age| age > LOCK_STALE)
                    {
                        let _ = std::fs::remove_file(&path);
                        continue;
                    }
                    let waited = SystemTime::now()
                        .duration_since(started)
                        .unwrap_or_default();
                    if waited >= LOCK_WAIT {
                        return Err(format!(
                            "another chai process is updating {}; retry when it finishes",
                            target.display()
                        ));
                    }
                    sleep(Duration::from_millis(20));
                }
                Err(error) => {
                    return Err(format!(
                        "cannot create the patch lock {}: {error}",
                        path.display()
                    ));
                }
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn lock_path(target: &Path) -> PathBuf {
    let mut name = target
        .file_name()
        .map_or_default(std::ffi::OsStr::to_os_string);
    name.push(".chailock");
    target.with_file_name(name)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

/// A unique temporary path next to the target.
fn temp_path(target: &Path, tag: &str) -> PathBuf {
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let name = target.file_name().map_or_else(
        || "file".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let temporary = format!(".{name}.{}.{sequence}.{tag}", std::process::id());
    target.with_file_name(temporary)
}

/// Writes `data` to a synced temporary file with executable permissions.
pub(crate) fn write_staged(target: &Path, tag: &str, data: &[u8]) -> Result<PathBuf, String> {
    let temporary = temp_path(target, tag);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| format!("cannot create {}: {error}", temporary.display()))?;
    if let Err(error) = file.write_all(data).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("cannot write {}: {error}", temporary.display()));
    }
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755));
    }
    Ok(temporary)
}

/// Renames the staged file into place and syncs the directory where possible.
pub(crate) fn install(temporary: &Path, target: &Path) -> Result<(), String> {
    std::fs::rename(temporary, target).map_err(|error| {
        let _ = std::fs::remove_file(temporary);
        format!("cannot replace {}: {error}", target.display())
    })?;
    sync_parent(target);
    Ok(())
}

/// Writes `data` to `destination` through a unique temporary and rename.
///
/// A backup or metadata file must never be left half-written: an interrupted
/// write would look like a valid record until a restore tried to read it.
pub(crate) fn write_atomic(destination: &Path, data: &[u8]) -> Result<(), String> {
    let temporary = temp_path(destination, "write");
    let written = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| format!("cannot create {}: {error}", temporary.display()))?;
        file.write_all(data)
            .and_then(|()| file.sync_all())
            .map_err(|error| format!("cannot write {}: {error}", temporary.display()))
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    if let Err(error) = std::fs::rename(&temporary, destination) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("cannot replace {}: {error}", destination.display()));
    }
    sync_parent(destination);
    Ok(())
}

fn sync_parent(target: &Path) {
    #[cfg(unix)]
    if let Some(parent) = target.parent()
        && let Ok(directory) = std::fs::File::open(parent)
    {
        let _ = directory.sync_all();
    }
    #[cfg(not(unix))]
    let _ = target;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("chai-atomic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");
        path
    }

    #[test]
    fn a_lock_is_exclusive_and_released_on_drop() {
        let root = dir("lock");
        let target = root.join("binary");
        let first = Lock::acquire(&target).expect("first lock");
        assert!(Lock::acquire(&target).is_err());
        drop(first);
        assert!(Lock::acquire(&target).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn atomic_writes_replace_the_destination() {
        let root = dir("write");
        let destination = root.join("destination");
        write_atomic(&destination, b"first").expect("atomic write");
        assert_eq!(std::fs::read(&destination).expect("read"), b"first");
        write_atomic(&destination, b"second").expect("atomic replace");
        assert_eq!(std::fs::read(&destination).expect("read"), b"second");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn staging_uses_unique_names_and_install_replaces_the_target() {
        let root = dir("stage");
        let target = root.join("binary");
        std::fs::write(&target, b"old").expect("old");
        let first = write_staged(&target, "test", b"new").expect("staged");
        let second = write_staged(&target, "test", b"new2").expect("staged");
        assert_ne!(first, second);
        install(&first, &target).expect("install");
        assert_eq!(std::fs::read(&target).expect("read"), b"new");
        assert!(second.exists());
        let _ = std::fs::remove_file(&second);
        let _ = std::fs::remove_dir_all(&root);
    }
}
