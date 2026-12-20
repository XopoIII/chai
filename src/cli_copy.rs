//! Remembering and updating the user-facing CLI copy during auto-update.

use std::path::{Path, PathBuf};
/// File remembering the user-facing binary that installed the service.
///
/// The installer puts the shell command in `~/.local/bin/chai` (or
/// `%LOCALAPPDATA%\chai\bin\chai.exe`) and copies it to the system path for
/// launchd/systemd. Without this file an auto-update replaces only the service
/// binary and the command the user runs stays on the old version.
fn cli_source_file() -> PathBuf {
    crate::config::system_data_dir().join("cli-source")
}

/// Remembers the user-facing command from the install that copied the service.
pub(crate) fn record_cli_source(source: &Path) -> Result<(), String> {
    let target = cli_source_file();
    if source == crate::service::binary_path() {
        clear_cli_source();
        return Ok(());
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    std::fs::write(&target, format!("{}\n", source.display()))
        .map_err(|error| format!("cannot write {}: {error}", target.display()))
}

/// Forgets the user-facing command when the service binary is the only copy.
pub(crate) fn clear_cli_source() {
    let _ = std::fs::remove_file(cli_source_file());
}

/// The user-facing command recorded by the last install, if any.
pub(crate) fn cli_source() -> Option<PathBuf> {
    let text = std::fs::read_to_string(cli_source_file()).ok()?;
    let path = PathBuf::from(text.trim());
    (!path.as_os_str().is_empty()).then_some(path)
}

/// Copies a freshly installed service binary over the recorded user command.
///
/// Returns the updated path when it changed something, `Ok(None)` when there
/// is no recorded copy or the path is already the same file.
pub(crate) fn sync_user_binary(new_binary: &Path) -> Result<Option<PathBuf>, String> {
    let Some(user) = cli_source() else {
        return Ok(None);
    };
    if !user.is_file() {
        return Ok(None);
    }
    let same = match (
        crate::path_resolve::canonicalize(new_binary),
        crate::path_resolve::canonicalize(&user),
    ) {
        (Ok(left), Ok(right)) => left == right,
        _ => new_binary == user,
    };
    if same {
        return Ok(None);
    }
    copy_binary_to(new_binary, &user)?;
    Ok(Some(user))
}

/// Replaces one binary with another, keeping the old owner and mode on Unix.
fn copy_binary_to(source: &Path, target: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt, chown};
        let data = std::fs::read(source)
            .map_err(|error| format!("cannot read {}: {error}", source.display()))?;
        let metadata = std::fs::metadata(target);
        let mode = metadata
            .as_ref()
            .map_or(0o755, |meta| meta.permissions().mode() & 0o777);
        let owner = metadata.ok().map(|meta| (meta.uid(), meta.gid()));
        let temporary = crate::atomic::write_staged(target, "user", &data)?;
        let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(mode));
        if let Some((uid, gid)) = owner {
            let _ = chown(&temporary, Some(uid), Some(gid));
        }
        crate::atomic::install(&temporary, target)?;
    }
    #[cfg(windows)]
    {
        crate::replace::replace(source, target)?;
        let old = target.with_extension("old");
        let _ = std::fs::remove_file(old);
    }
    #[cfg(not(any(unix, windows)))]
    {
        let data = std::fs::read(source)
            .map_err(|error| format!("cannot read {}: {error}", source.display()))?;
        std::fs::write(target, &data)
            .map_err(|error| format!("cannot write {}: {error}", target.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_user_binary_copy_is_replaced_with_the_new_service_binary() {
        let dir = std::env::temp_dir().join(format!("chai-user-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let new = dir.join("service");
        let user = dir.join("user");
        std::fs::write(&new, b"new-version").unwrap();
        std::fs::write(&user, b"old-version").unwrap();
        copy_binary_to(&new, &user).unwrap();
        assert_eq!(std::fs::read(&user).unwrap(), b"new-version");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
