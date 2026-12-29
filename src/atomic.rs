//! Atomic file replacement for patched binaries.
//!
//! Two processes patching the same copy must not write the same temporary
//! file or replace each other's work, so every target has an advisory lock and
//! a unique staged file. The staged file is synced and, on macOS, signed and
//! verified before it is renamed over the target; a failed signature leaves
//! the original untouched.

use std::fs::{File, TryLockError};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

static SEQUENCE: AtomicU64 = AtomicU64::new(1);

/// How long to wait for another patcher holding the same target.
///
/// Patching a large `agy` build reads it, writes a backup, signs a staged copy
/// and verifies it again; the installer must wait for the service's own patch
/// instead of reporting a spurious lock error after a few seconds.
const LOCK_WAIT: Duration = Duration::from_secs(120);

/// An advisory lock guarding one target path until dropped.
///
/// The lock is held with the operating system's advisory file lock rather than
/// by creating and deleting a marker with `create_new`. When a process dies
/// from a crash, `SIGKILL` or Ctrl-C, the kernel releases the lock immediately,
/// so a stale `.chailock` file never blocks the next patcher.
#[derive(Debug)]
pub(crate) struct Lock {
    file: File,
}

impl Lock {
    pub(crate) fn acquire(target: &Path) -> Result<Self, String> {
        Self::acquire_with_wait(target, LOCK_WAIT)
    }

    fn acquire_with_wait(target: &Path, wait: Duration) -> Result<Self, String> {
        let path = lock_path(target);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let file = open_lock_file(&path)?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => {
                    let mut handle = &file;
                    let _ = handle.set_len(0);
                    let _ = writeln!(handle, "pid={}\ntime={}", std::process::id(), now());
                    return Ok(Self { file });
                }
                Err(TryLockError::WouldBlock) => {
                    if started.elapsed() >= wait {
                        let suffix =
                            lock_holder(&path).map_or_default(|pid| format!(" (pid {pid})"));
                        return Err(format!(
                            "the chai service or another chai command is updating {}{suffix}; \
                             wait for it to finish and retry",
                            target.display()
                        ));
                    }
                    sleep(Duration::from_millis(20));
                }
                Err(TryLockError::Error(error)) => {
                    return Err(format!(
                        "cannot lock the patch lock {}: {error}",
                        path.display()
                    ));
                }
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
        // Keep the lock file in place: removing it after unlocking would let a
        // waiter keep the old inode locked while a new process creates and
        // locks a fresh file at the same path.
    }
}

fn open_lock_file(path: &Path) -> Result<File, String> {
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path);
    match opened {
        Ok(file) => Ok(file),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied && path.exists() => {
            // A root service may have created the file in a user directory;
            // the advisory lock itself works on a read-only descriptor too.
            std::fs::OpenOptions::new()
                .read(true)
                .open(path)
                .map_err(|error| format!("cannot open the patch lock {}: {error}", path.display()))
        }
        Err(error) => Err(format!(
            "cannot open the patch lock {}: {error}",
            path.display()
        )),
    }
}

fn lock_holder(path: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines()
        .find_map(|line| line.strip_prefix("pid="))
        .and_then(|value| value.trim().parse().ok())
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

fn create_private(path: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

/// Writes `data` to a synced temporary file with executable permissions.
pub(crate) fn write_staged(target: &Path, tag: &str, data: &[u8]) -> Result<PathBuf, String> {
    let temporary = temp_path(target, tag);
    let mut file = create_private(&temporary)
        .map_err(|error| format!("cannot create {}: {error}", temporary.display()))?;
    if let Err(error) = file.write_all(data).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("cannot write {}: {error}", temporary.display()));
    }
    drop(file);
    #[cfg(unix)]
    preserve_metadata(target, &temporary);
    Ok(temporary)
}

/// Renames the staged file into place and syncs the directory where possible.
///
/// A process that was just stopped can hold the Windows file for a moment
/// longer; a busy replacement is retried for two seconds before giving up.
pub(crate) fn install(temporary: &Path, target: &Path) -> Result<(), String> {
    const RETRIES: u32 = 10;
    const RETRY_WAIT: Duration = Duration::from_millis(200);
    let mut attempt = 0_u32;
    loop {
        attempt += 1;
        match std::fs::rename(temporary, target) {
            Ok(()) => {
                sync_parent(target);
                return Ok(());
            }
            Err(error) if cfg!(windows) && crate::replace::is_busy(&error) && attempt < RETRIES => {
                sleep(RETRY_WAIT);
            }
            Err(error) => {
                let _ = std::fs::remove_file(temporary);
                return Err(crate::replace::replacement_error(target, &error));
            }
        }
    }
}

/// Refuses a destination that exists and is not a regular file.
///
/// A directory, FIFO, socket or device at the destination path cannot be
/// atomically replaced by a file, and the raw rename error hides the cause.
/// Symlinks are followed, so a link to a regular file is accepted while a
/// link to a directory is refused with the same clear sentence.
pub(crate) fn ensure_replaceable(destination: &Path) -> Result<(), String> {
    match std::fs::metadata(destination) {
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(_) => Err(format!(
            "write target {} is not a regular file (directory or special file); \
             refusing to replace it",
            destination.display()
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("cannot inspect {}: {error}", destination.display())),
    }
}

/// Writes `data` to `destination` through a unique temporary and rename.
///
/// A backup or metadata file must never be left half-written: an interrupted
/// write would look like a valid record until a restore tried to read it.
pub(crate) fn write_atomic(destination: &Path, data: &[u8]) -> Result<(), String> {
    ensure_replaceable(destination)?;
    let temporary = temp_path(destination, "write");
    let written = (|| -> Result<(), String> {
        let mut file = create_private(&temporary)
            .map_err(|error| format!("cannot create {}: {error}", temporary.display()))?;
        file.write_all(data)
            .and_then(|()| file.sync_all())
            .map_err(|error| format!("cannot write {}: {error}", temporary.display()))
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    #[cfg(unix)]
    preserve_owner(destination, &temporary);
    if let Err(error) = std::fs::rename(&temporary, destination) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("cannot replace {}: {error}", destination.display()));
    }
    sync_parent(destination);
    Ok(())
}

/// Keeps the owner and mode of an existing target on a staged replacement.
#[cfg(unix)]
fn preserve_metadata(target: &Path, temporary: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(metadata) = std::fs::metadata(target) else {
        let _ = std::fs::set_permissions(temporary, std::fs::Permissions::from_mode(0o755));
        return;
    };
    let mode = metadata.permissions().mode() & 0o777;
    let _ = std::fs::set_permissions(temporary, std::fs::Permissions::from_mode(mode));
    let (uid, gid) = owner_for(&metadata, target);
    let _ = std::os::unix::fs::chown(temporary, Some(uid), Some(gid));
}

/// Keeps the owner of an existing file when it is replaced from a temp file.
#[cfg(unix)]
fn preserve_owner(target: &Path, temporary: &Path) {
    let Ok(metadata) = std::fs::metadata(target) else {
        return;
    };
    let (uid, gid) = owner_for(&metadata, target);
    let _ = std::os::unix::fs::chown(temporary, Some(uid), Some(gid));
}

/// The owner to keep, recovering a user file that a root daemon once replaced.
///
/// A root-owned file inside a directory owned by an ordinary user belongs to
/// that user; taking the directory owner repairs files left by older versions.
#[cfg(unix)]
fn owner_for(metadata: &std::fs::Metadata, target: &Path) -> (u32, u32) {
    use std::os::unix::fs::MetadataExt;
    if metadata.uid() == 0
        && let Some(parent) = target.parent()
        && let Ok(parent_metadata) = std::fs::metadata(parent)
        && parent_metadata.uid() != 0
    {
        return (parent_metadata.uid(), parent_metadata.gid());
    }
    (metadata.uid(), metadata.gid())
}

fn sync_parent(target: &Path) {
    #[cfg(unix)]
    if let Some(parent) = target.parent()
        && let Ok(directory) = File::open(parent)
    {
        let _ = directory.sync_all();
    }
    #[cfg(not(unix))]
    let _ = target;
}

/// Confirms the target still holds `expected` right before it is rewritten.
///
/// A background auto-update can replace a binary between the read and the
/// write. Hashing the file again catches that race; nothing is written when
/// the bytes changed.
pub(crate) fn verify_unchanged(target: &Path, expected: &[u8]) -> Result<(), String> {
    let metadata = std::fs::metadata(target)
        .map_err(|error| format!("cannot read {}: {error}", target.display()))?;
    if metadata.len() != expected.len() as u64 {
        return Err(format!(
            "{} changed while the patch was prepared; nothing was written, retry",
            target.display()
        ));
    }
    let actual = crate::sha256::file_hex(target)
        .map_err(|error| format!("cannot read {}: {error}", target.display()))?;
    let mut hasher = crate::sha256::Sha256::new();
    hasher.update(expected);
    if actual != crate::sha256::hex(&hasher.finalize()) {
        return Err(format!(
            "{} changed while the patch was prepared; nothing was written, retry",
            target.display()
        ));
    }
    Ok(())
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
        let wait = Duration::from_millis(30);
        assert!(Lock::acquire_with_wait(&target, wait).is_err());
        drop(first);
        assert!(Lock::acquire_with_wait(&target, wait).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_orphaned_lock_file_does_not_block_acquisition() {
        let root = dir("orphan");
        let target = root.join("binary");
        let lock = lock_path(&target);
        std::fs::write(&lock, format!("pid={}\ntime=1\n", u32::MAX)).expect("stale lock");
        let acquired = Lock::acquire_with_wait(&target, Duration::from_millis(30))
            .expect("orphaned lock file is reclaimed");
        drop(acquired);
        assert!(lock.exists(), "the lock file stays for the next locker");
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
    fn atomic_write_refuses_a_directory_target() {
        let root = dir("not-regular");
        let destination = root.join("destination");
        std::fs::create_dir(&destination).expect("dir target");
        let error = write_atomic(&destination, b"data").expect_err("directory target");
        assert!(
            error.contains("is not a regular file"),
            "unexpected error: {error}"
        );
        assert!(destination.is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_new_atomic_file_starts_private() {
        use std::os::unix::fs::PermissionsExt;
        let root = dir("private");
        let destination = root.join("backup");
        write_atomic(&destination, b"secret").expect("atomic write");
        let mode = std::fs::metadata(&destination)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn staging_preserves_the_target_mode() {
        use std::os::unix::fs::PermissionsExt;
        let root = dir("mode");
        let target = root.join("binary");
        std::fs::write(&target, b"old").expect("old");
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o700)).expect("mode");
        let staged = write_staged(&target, "mode", b"new").expect("staged");
        let mode = std::fs::metadata(&staged)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
        let _ = std::fs::remove_file(&staged);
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

    #[test]
    fn verify_unchanged_accepts_identical_bytes_and_refuses_an_update() {
        let root = dir("unchanged");
        let target = root.join("binary");
        std::fs::write(&target, b"first").expect("write");
        verify_unchanged(&target, b"first").expect("identical");
        std::fs::write(&target, b"other").expect("rewrite");
        let error = verify_unchanged(&target, b"first").expect_err("changed");
        assert!(
            error.contains("changed while the patch was prepared"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
