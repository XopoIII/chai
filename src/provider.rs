use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Agy {
    pub path: PathBuf,
    pub version: String,
    pub size: u64,
}

pub fn has_cmd(name: &str) -> bool {
    which(name).is_some()
}

pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{}.exe", name));
            if is_executable(&exe) {
                return Some(exe);
            }
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn fallback_paths() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default();
    let mut out = Vec::new();
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            out.push(PathBuf::from(local).join("agy").join("bin").join("agy.exe"));
        }
        out.push(home.join(".local").join("bin").join("agy.exe"));
    }
    #[cfg(not(windows))]
    {
        out.push(home.join(".local").join("bin").join("agy"));
        out.push(PathBuf::from("/opt/homebrew/bin/agy"));
        out.push(PathBuf::from("/usr/local/bin/agy"));
    }
    out
}

pub fn detect_agy() -> Result<Agy, String> {
    let path = which("agy")
        .or_else(|| fallback_paths().into_iter().find(|p| is_executable(p)))
        .ok_or_else(|| "agy не найден в PATH".to_string())?;

    let meta =
        std::fs::metadata(&path).map_err(|e| format!("не читается {}: {}", path.display(), e))?;
    let size = meta.len();
    let mut version = "unknown".to_string();
    if let Ok(out) = Command::new(&path).arg("--version").output() {
        let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !v.is_empty() {
            version = v;
        }
    }
    Ok(Agy {
        path,
        version,
        size,
    })
}
