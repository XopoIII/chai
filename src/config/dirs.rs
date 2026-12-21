//! Private directories and Windows system-directory ACLs.

use std::path::Path;

use super::{system_config_dir, system_data_dir};

/// Creates a state or configuration directory only its owner can enter.
///
/// An existing directory is tightened too: state left from an earlier install
/// should not stay readable by every local user.
pub(crate) fn private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(path)
    }
}

/// Restricts a system directory on Windows to SYSTEM and Administrators.
///
/// Data directories may additionally grant read access to `Users` so a
/// non-elevated diagnostic can still read logs; configuration directories
/// carrying the WSL token grant nothing to ordinary users.
///
/// The directory ACL is set without `/T`; existing children are reset so they
/// inherit from the directory. Combining `/inheritance:r` with `/T` strips the
/// inherited ACEs from child files without granting the new ones, leaving them
/// with an empty DACL that even an administrator cannot open.
#[cfg(windows)]
pub(crate) fn harden_system_dir(dir: &Path, users_read: bool) {
    if !dir.is_dir() || !crate::service::is_root() {
        return;
    }
    harden_dir(dir, users_read);
}

#[cfg(windows)]
fn harden_dir(dir: &Path, users_read: bool) {
    let mut command = crate::provider::system_command("icacls");
    command.arg(dir).args([
        "/inheritance:r",
        "/grant:r",
        "*S-1-5-18:(OI)(CI)F",
        "*S-1-5-32-544:(OI)(CI)F",
    ]);
    if users_read {
        command.args(["/grant:r", "*S-1-5-32-545:(OI)(CI)RX"]);
    }
    command.args(["/Q"]);
    let _ = command.output();
    if !has_children(dir) {
        return;
    }
    if reset_acl(dir) && tree_readable(dir) {
        return;
    }
    // A tree damaged by an earlier version can have files owned by another
    // account with an empty DACL. Taking ownership lets the reset repair it.
    take_ownership(dir);
    let _ = reset_acl(dir);
}

/// True when the directory has at least one entry.
#[cfg(windows)]
fn has_children(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some())
}

/// Resets every existing child so it inherits the directory's ACL.
#[cfg(windows)]
fn reset_acl(dir: &Path) -> bool {
    let children = dir.join("*");
    crate::provider::system_command("icacls")
        .arg(&children)
        .args(["/reset", "/T", "/C", "/Q"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Gives the tree to Administrators so a reset can open every file.
#[cfg(windows)]
fn take_ownership(dir: &Path) {
    let _ = crate::provider::system_command("takeown")
        .arg("/F")
        .arg(dir)
        .args(["/R", "/A", "/D", "Y"])
        .output();
}

/// True when every regular file in the tree can be opened for reading.
#[cfg(windows)]
fn tree_readable(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            return false;
        };
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        if kind.is_dir() {
            if !tree_readable(&path) {
                return false;
            }
        } else if std::fs::File::open(&path).is_err() {
            return false;
        }
    }
    true
}

#[cfg(not(windows))]
pub(crate) fn harden_system_dir(_dir: &Path, _users_read: bool) {}

/// Hardens the installed configuration and state directories on Windows;
/// other platforms rely on owner-only modes written when the directories are
/// created.
pub(crate) fn harden_installed_system_dirs() {
    harden_system_dir(&system_config_dir(), false);
    harden_system_dir(&system_data_dir(), true);
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn hardening_repairs_children_and_keeps_existing_files_readable() {
        let dir = std::env::temp_dir().join(format!("chai-harden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        let old = dir.join("old.txt");
        let child = dir.join("nested").join("child.txt");
        std::fs::write(&old, b"old").unwrap();
        std::fs::write(&child, b"child").unwrap();

        // Simulate the old hardening bug: an existing file no account can read.
        // `/inheritance:r` alone leaves an empty DACL on a normal runner but not
        // when the temp directory carries explicit ACEs, so deny Everyone too.
        let denied = crate::provider::system_command("icacls")
            .arg(&old)
            .args(["/inheritance:r", "/deny", "*S-1-1-0:(R)"])
            .output();
        assert!(
            denied.is_ok_and(|output| output.status.success()),
            "icacls must deny the file before hardening"
        );
        assert!(std::fs::read(&old).is_err());

        harden_dir(&dir, true);
        assert_eq!(std::fs::read(&old).unwrap(), b"old");
        assert_eq!(std::fs::read(&child).unwrap(), b"child");

        // Running it again on an already hardened tree must stay safe.
        harden_dir(&dir, true);
        assert_eq!(std::fs::read(&old).unwrap(), b"old");
        assert_eq!(std::fs::read(&child).unwrap(), b"child");

        let _ = crate::provider::system_command("icacls")
            .arg(&dir)
            .args(["/reset", "/T", "/C", "/Q"])
            .output();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
