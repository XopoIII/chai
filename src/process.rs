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
    let candidate = strip_deleted(candidate);
    if candidate.is_empty() {
        return false;
    }
    let candidate = Path::new(candidate);
    if candidate == path {
        return true;
    }
    match (
        crate::path_resolve::canonicalize(path),
        crate::path_resolve::canonicalize(candidate),
    ) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

#[cfg(any(unix, test))]
fn strip_deleted(value: &str) -> &str {
    value.strip_suffix(" (deleted)").unwrap_or(value)
}

/// True when `candidate` is `root` or sits inside it, at a path boundary.
#[cfg(any(unix, test))]
fn under_root(candidate: &Path, root: &Path) -> bool {
    candidate == root || candidate.starts_with(root)
}

/// Resolves `root` once, then checks a process executable against it.
#[cfg(any(unix, test))]
fn candidate_under(candidate: &Path, resolved_root: &Path) -> bool {
    if under_root(candidate, resolved_root) {
        return true;
    }
    crate::path_resolve::canonicalize(candidate)
        .is_ok_and(|resolved| under_root(&resolved, resolved_root))
}

#[cfg(unix)]
fn resolved_root(root: &Path) -> std::path::PathBuf {
    crate::path_resolve::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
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

/// PIDs whose executable is `root` or sits inside it (app bundles, helpers).
pub(crate) fn pids_under(root: &Path) -> Vec<u32> {
    #[cfg(unix)]
    {
        unix_pids_under(root)
    }
    #[cfg(windows)]
    {
        windows_pids_under(root)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = root;
        Vec::new()
    }
}

/// True when at least one process runs from inside `root`.
pub(crate) fn running_under(root: &Path) -> bool {
    !pids_under(root).is_empty()
}

/// Stops every process whose executable sits inside `root`.
pub(crate) fn stop_under(root: &Path) {
    #[cfg(unix)]
    {
        for pid in unix_pids_under(root) {
            let _ = crate::provider::system_command("kill")
                .arg("-TERM")
                .arg(pid.to_string())
                .output();
        }
    }
    #[cfg(windows)]
    {
        let _ = stop_windows_under(root);
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = root;
    }
}

#[cfg(all(unix, target_os = "linux"))]
fn unix_pids(path: &Path) -> Vec<u32> {
    linux_pids_matching(|candidate| same_executable(path, candidate))
}

#[cfg(all(unix, target_os = "linux"))]
fn unix_pids_under(root: &Path) -> Vec<u32> {
    let root = resolved_root(root);
    linux_pids_matching(|candidate| candidate_under(Path::new(candidate), &root))
}

#[cfg(all(unix, target_os = "linux"))]
fn linux_pids_matching(matches: impl Fn(&str) -> bool) -> Vec<u32> {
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
        if matches(strip_deleted(&exe)) {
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

#[cfg(all(unix, not(target_os = "linux")))]
fn unix_pids_under(root: &Path) -> Vec<u32> {
    let Ok(output) = crate::provider::system_command("ps")
        .args(["-axo", "pid=,comm="])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let root = resolved_root(root);
    parse_ps_matching(&String::from_utf8_lossy(&output.stdout), |command| {
        candidate_under(Path::new(strip_deleted(command.trim())), &root)
    })
}

#[cfg(any(test, all(unix, not(target_os = "linux"))))]
fn parse_ps(output: &str, path: &Path) -> Vec<u32> {
    parse_ps_matching(output, |command| same_executable(path, command))
}

#[cfg(any(test, all(unix, not(target_os = "linux"))))]
fn parse_ps_matching(output: &str, matches: impl Fn(&str) -> bool) -> Vec<u32> {
    let mut pids = Vec::new();
    for line in output.lines() {
        let mut parts = line.trim_start().splitn(2, char::is_whitespace);
        let Some(pid) = parts.next().and_then(|value| value.parse::<u32>().ok()) else {
            continue;
        };
        let Some(command) = parts.next() else {
            continue;
        };
        if matches(command.trim()) {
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

#[cfg(windows)]
const UNDER_ROOT_FILTER: &str = r"$r = $env:CHAI_STOP_ROOT.TrimEnd('\');
Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and ($_.Path -ieq $r -or $_.Path.StartsWith($r + '\', [System.StringComparison]::OrdinalIgnoreCase)) }";

#[cfg(windows)]
fn windows_pids_under(root: &Path) -> Vec<u32> {
    let script = format!("{UNDER_ROOT_FILTER} | ForEach-Object {{ $_.Id }}");
    let Ok(output) = crate::provider::system_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .env("CHAI_STOP_ROOT", root)
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.trim().parse::<u32>().ok())
        .collect()
}

#[cfg(windows)]
fn stop_windows_under(root: &Path) -> std::io::Result<()> {
    let script = format!(
        "{UNDER_ROOT_FILTER} | ForEach-Object {{ Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }}"
    );
    crate::provider::system_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .env("CHAI_STOP_ROOT", root)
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

    #[test]
    fn ps_lines_under_an_install_root_match_only_that_root() {
        let output = "  101 /Applications/Antigravity.app/Contents/MacOS/Antigravity\n  202 /Applications/Antigravity Helper.app/Contents/MacOS/Helper\n  303 /Applications/Antigravity.app/Contents/Frameworks/Antigravity Helper (deleted)\n";
        let root = Path::new("/Applications/Antigravity.app");
        let pids = parse_ps_matching(output, |command| {
            candidate_under(Path::new(strip_deleted(command.trim())), root)
        });
        assert_eq!(pids, vec![101, 303]);
    }

    #[test]
    fn root_boundaries_do_not_match_a_prefix_directory() {
        let root = Path::new("/opt/Antigravity");
        assert!(under_root(
            Path::new("/opt/Antigravity/resources/app.asar"),
            root
        ));
        assert!(under_root(Path::new("/opt/Antigravity"), root));
        assert!(!under_root(
            Path::new("/opt/Antigravity IDE/resources/app.asar"),
            root
        ));
        assert!(!under_root(Path::new("/opt/Other/bin"), root));
    }
}
