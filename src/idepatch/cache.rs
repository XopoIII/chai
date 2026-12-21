//! Bytecode caches that keep serving the old IDE tier gate.
//!
//! VS Code caches compiled JavaScript in `CachedData` and `Code Cache/js`
//! under its user-data folder. After `main.js` is patched the cached bytecode
//! can still carry the stock expression, so those two cache directories are
//! removed; they are regenerated on the next start. Only the exact cache
//! paths below the Antigravity user-data folders are touched.

#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;

const USER_DATA_NAMES: [&str; 3] = ["Antigravity", "Antigravity IDE", "Google Antigravity"];
const CACHE_PATHS: [&str; 2] = ["CachedData", "Code Cache/js"];

/// Every Antigravity IDE user-data directory on this machine.
fn user_data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for home in crate::users::homes() {
        #[cfg(target_os = "macos")]
        let base = home.join("Library").join("Application Support");
        #[cfg(windows)]
        let base = home.join("AppData").join("Roaming");
        #[cfg(all(unix, not(target_os = "macos")))]
        let base = home.join(".config");
        for name in USER_DATA_NAMES {
            dirs.push(base.join(name));
        }
    }
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let base = PathBuf::from(appdata);
        for name in USER_DATA_NAMES {
            let path = base.join(name);
            if !dirs.contains(&path) {
                dirs.push(path);
            }
        }
    }
    dirs.sort();
    dirs.dedup();
    dirs
}

/// Removes the bytecode caches under `roots`; returns the removed directories.
fn clear_in(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    for root in roots {
        for relative in CACHE_PATHS {
            let path = root.join(relative);
            match std::fs::remove_dir_all(&path) {
                Ok(()) => removed.push(path),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {}
            }
        }
    }
    removed
}

/// Clears the Antigravity IDE bytecode caches after an IDE gate change.
pub(super) fn clear() {
    let _ = clear_in(&user_data_dirs());
}

/// True when `path` is one of the cache directories this module removes.
#[cfg(test)]
fn is_cache_path(path: &Path) -> bool {
    CACHE_PATHS.iter().any(|relative| path.ends_with(relative))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "chai-ide-cache-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos())
        ));
        std::fs::create_dir_all(&root).expect("temp root");
        root
    }

    #[test]
    fn only_the_bytecode_cache_directories_are_removed() {
        let root = temp_root("clear");
        let data = root.join("Antigravity");
        let cached = data.join("CachedData");
        let code_cache = data.join("Code Cache/js");
        std::fs::create_dir_all(&cached).expect("cached");
        std::fs::create_dir_all(&code_cache).expect("code cache");
        std::fs::write(cached.join("entry"), b"old").expect("entry");
        std::fs::write(data.join("settings.json"), b"{}").expect("settings");
        let removed = clear_in(std::slice::from_ref(&data));
        assert_eq!(removed.len(), 2);
        assert!(removed.iter().all(|path| is_cache_path(path)));
        assert!(!cached.exists());
        assert!(!code_cache.exists());
        assert!(data.join("settings.json").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_cache_directories_are_ignored() {
        let root = temp_root("missing");
        assert_eq!(clear_in(std::slice::from_ref(&root)), Vec::<PathBuf>::new());
        let _ = std::fs::remove_dir_all(&root);
    }
}
