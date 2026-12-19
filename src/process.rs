//! Stopping only the process that runs one specific binary path.
//!
//! Matching by image name kills unrelated copies owned by other installs or
//! users. Every caller here passes the resolved target path and the helpers
//! match the executable of each process against it.

use std::path::Path;

/// An anchored extended regular expression for `pkill -f` and its kind.
pub(crate) fn match_pattern(path: &Path) -> String {
    let text = path.to_string_lossy();
    let mut pattern = String::with_capacity(text.len() + 4);
    pattern.push('^');
    for ch in text.chars() {
        if matches!(
            ch,
            '.' | '^' | '$' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\'
        ) {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern.push_str("( |$)");
    pattern
}

#[cfg(any(unix, test))]
fn same_executable(path: &Path, candidate: &str) -> bool {
    let candidate = candidate.strip_suffix(" (deleted)").unwrap_or(candidate);
    if candidate.is_empty() {
        return false;
    }
    let candidate = Path::new(candidate);
    if candidate == path {
        return true;
    }
    match (path.canonicalize(), candidate.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

/// Stops local processes whose executable is `path` and nothing else.
pub(crate) fn stop_path(path: &Path) {
    #[cfg(unix)]
    {
        for pid in unix_pids(path) {
            let _ = crate::provider::system_command("kill")
                .arg("-TERM")
                .arg(pid.to_string())
                .output();
        }
    }
    #[cfg(windows)]
    {
        let _ = stop_windows(path);
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
    }
}

#[cfg(all(unix, target_os = "linux"))]
fn unix_pids(path: &Path) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut pids = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(text) = name.to_str() else {
            continue;
        };
        let Ok(pid) = text.parse::<u32>() else {
            continue;
        };
        let Ok(exe) = std::fs::read_link(entry.path().join("exe")) else {
            continue;
        };
        let exe = exe.to_string_lossy();
        let candidate = exe.strip_suffix(" (deleted)").unwrap_or(exe.as_ref());
        if same_executable(path, candidate) {
            pids.push(pid);
        }
    }
    pids
}

#[cfg(all(unix, not(target_os = "linux")))]
fn unix_pids(path: &Path) -> Vec<u32> {
    let Ok(output) = crate::provider::system_command("ps")
        .args(["-axo", "pid=,comm="])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    parse_ps(&String::from_utf8_lossy(&output.stdout), path)
}

#[cfg(any(test, all(unix, not(target_os = "linux"))))]
fn parse_ps(output: &str, path: &Path) -> Vec<u32> {
    let mut pids = Vec::new();
    for line in output.lines() {
        let mut parts = line.trim_start().splitn(2, char::is_whitespace);
        let Some(pid) = parts.next().and_then(|value| value.parse::<u32>().ok()) else {
            continue;
        };
        let Some(command) = parts.next() else {
            continue;
        };
        if same_executable(path, command.trim()) {
            pids.push(pid);
        }
    }
    pids
}

#[cfg(windows)]
fn stop_windows(path: &Path) -> std::io::Result<()> {
    let script = "Get-Process -ErrorAction SilentlyContinue | \
        Where-Object { $_.Path -and ($_.Path -ieq $env:CHAI_STOP_PATH) } | \
        ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }";
    crate::provider::system_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("CHAI_STOP_PATH", path)
        .output()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pattern_matches_only_the_exact_path() {
        let pattern = match_pattern(Path::new("/opt/Antigravity/bin/language_server"));
        assert_eq!(pattern, "^/opt/Antigravity/bin/language_server( |$)");
        let dotted = match_pattern(Path::new("/opt/Antigravity/language_server.exe"));
        assert_eq!(dotted, "^/opt/Antigravity/language_server\\.exe( |$)");
    }

    #[test]
    fn ps_lines_are_matched_by_executable_path() {
        let output = "  101 /opt/Antigravity/language_server\n  202 /opt/other/language_server\n  303 /opt/Antigravity/language_server (deleted)\n  404 /opt/Antigravity/language_server-helper\n";
        let pids = parse_ps(output, Path::new("/opt/Antigravity/language_server"));
        assert_eq!(pids, vec![101, 303]);
    }

    #[test]
    fn an_empty_or_foreign_command_is_ignored() {
        let output = "not a pid line\n  12 \n";
        assert_eq!(
            parse_ps(output, Path::new("/opt/Antigravity/language_server")),
            Vec::<u32>::new()
        );
        assert!(!same_executable(
            Path::new("/opt/Antigravity/language_server"),
            "/opt/other/language_server"
        ));
    }
}
