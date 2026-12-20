//! Local home directories used by discovery, including other signed-in profiles.
//!
//! The installed Windows service runs as SYSTEM. Its `%USERPROFILE%` is the
//! system profile, while Antigravity installs the CLI, the app and their logs
//! into the person's profile. Service-side discovery therefore walks the local
//! profile directories too; a normal user command stays inside its own account.

use std::path::{Path, PathBuf};

/// The home directory of the current process, when the environment names one.
pub(crate) fn current_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Home directories to inspect: the current one first, then the other local
/// profiles when the caller is the installed service.
pub(crate) fn homes() -> Vec<PathBuf> {
    let mut homes: Vec<PathBuf> = Vec::new();
    if let Some(home) = current_home() {
        homes.push(home);
    }
    if crate::config::system_mode() {
        for home in profile_homes() {
            if !homes.iter().any(|known| same_path(known, &home)) {
                homes.push(home);
            }
        }
    }
    homes
}

/// Every local profile directory, without the system-only accounts.
fn profile_homes() -> Vec<PathBuf> {
    let mut homes = Vec::new();
    #[cfg(windows)]
    {
        let drive =
            std::env::var_os("SystemDrive").map_or_else(|| PathBuf::from("C:"), PathBuf::from);
        let root = drive.join("Users");
        let Ok(entries) = std::fs::read_dir(root) else {
            return homes;
        };
        for entry in entries.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            let file_name = entry.file_name();
            let name = file_name.to_string_lossy();
            if is_system_profile(&name) {
                continue;
            }
            homes.push(entry.path());
        }
    }
    #[cfg(unix)]
    {
        for root in ["/Users", "/home"] {
            let Ok(entries) = std::fs::read_dir(root) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    homes.push(path);
                }
            }
        }
    }
    homes
}

/// True for the shared and service-only profile directories under `C:\Users`.
#[cfg(windows)]
fn is_system_profile(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "public" | "default" | "default user" | "all users" | "systemprofile"
    )
}

/// `%LOCALAPPDATA%` directories the service can see on Windows.
#[cfg(windows)]
pub(crate) fn local_app_data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local);
    }
    if crate::config::system_mode() {
        for home in profile_homes() {
            let local = home.join("AppData").join("Local");
            if !dirs.iter().any(|known| same_path(known, &local)) {
                dirs.push(local);
            }
        }
    }
    dirs
}

/// True when both paths name the same directory, resolving links when both exist.
fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (
        crate::path_resolve::canonicalize(left),
        crate::path_resolve::canonicalize(right),
    ) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn the_shared_and_service_profiles_are_skipped() {
        for name in [
            "Public",
            "Default",
            "Default User",
            "All Users",
            "systemprofile",
        ] {
            assert!(is_system_profile(name));
        }
        assert!(!is_system_profile("TempAdmin"));
    }

    #[test]
    fn current_home_is_first_and_never_repeated() {
        let homes = homes();
        assert!(homes.len() <= 1 || homes[0] != homes[1]);
    }
}
