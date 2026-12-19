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
#[cfg(windows)]
pub(crate) fn harden_system_dir(dir: &Path, users_read: bool) {
    if !dir.is_dir() || !crate::service::is_root() {
        return;
    }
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
    command.args(["/T", "/Q", "/C"]);
    let _ = command.output();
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
