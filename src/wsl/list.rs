//! Listing WSL distributions without starting stopped ones, and decoding the
//! lists `wsl.exe` prints.

/// Every installed distribution, including stopped ones. Listing does not start them.
#[cfg(windows)]
pub(super) fn distros() -> Result<Vec<String>, String> {
    list(&["-l", "-q"])
}

/// Only the distributions that are already running. Never starts a stopped one,
/// so discovery and diagnostics can use it without waking a dormant machine.
#[cfg(windows)]
pub(crate) fn running_distros() -> Result<Vec<String>, String> {
    list(&["--list", "--running", "--quiet"])
}

#[cfg(windows)]
fn list(args: &[&str]) -> Result<Vec<String>, String> {
    let mut child = crate::provider::system_command("wsl.exe")
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run wsl.exe: {error}"))?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() >= std::time::Duration::from_secs(2) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("wsl.exe did not list distributions in time".to_owned());
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(25)),
            Err(error) => return Err(format!("cannot wait for wsl.exe: {error}")),
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("cannot read wsl.exe output: {error}"))?;
    if !output.status.success() {
        return Err("cannot list WSL distributions".to_owned());
    }
    Ok(decode_list(&output.stdout))
}

/// True for the values people write in a flag-like environment variable.
pub(super) fn flag_value(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// Installed distributions split into the ones to act on now and the stopped
/// ones to skip. Without `include_stopped` only running distributions are
/// returned; matching ignores case because WSL names are case-insensitive.
pub(super) fn select_distros(
    installed: &[String],
    running: &[String],
    include_stopped: bool,
) -> (Vec<String>, Vec<String>) {
    if include_stopped {
        return (installed.to_vec(), Vec::new());
    }
    let active: std::collections::BTreeSet<String> = running
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    let mut targets = Vec::new();
    let mut skipped = Vec::new();
    for distro in installed {
        if active.contains(&distro.to_ascii_lowercase()) {
            targets.push(distro.clone());
        } else {
            skipped.push(distro.clone());
        }
    }
    (targets, skipped)
}

/// Decodes `wsl.exe -l -q` and `wsl.exe --list --running --quiet`, which print
/// UTF-16LE on most builds.
fn decode_list(bytes: &[u8]) -> Vec<String> {
    let utf16 = bytes.starts_with(&[0xFF, 0xFE]) || (bytes.len() >= 2 && bytes[1] == 0);
    let text = if utf16 {
        let start = usize::from(bytes.starts_with(&[0xFF, 0xFE])) * 2;
        let units: Vec<u16> = bytes[start..]
            .chunks(2)
            .filter(|pair| pair.len() == 2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .take_while(|unit| *unit != 0)
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| !line.starts_with("docker-desktop"))
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            !lower.starts_with("windows subsystem for linux")
                && !lower.contains("no running distribution")
        })
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf16_and_ascii_lists() {
        let mut utf16 = vec![0xFF, 0xFE];
        for unit in "Ubuntu-24.04\n".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_list(&utf16), vec!["Ubuntu-24.04".to_owned()]);
        assert_eq!(
            decode_list(b"Ubuntu\nDebian\n"),
            vec!["Ubuntu".to_owned(), "Debian".to_owned()]
        );
        assert_eq!(decode_list(b"docker-desktop\n"), Vec::<String>::new());
        assert_eq!(
            decode_list(b"There are no running distributions.\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn only_running_distros_are_selected_by_default() {
        let installed = vec!["Ubuntu".to_owned(), "Debian".to_owned(), "Arch".to_owned()];
        let running = vec!["ubuntu".to_owned()];
        let (targets, skipped) = select_distros(&installed, &running, false);
        assert_eq!(targets, vec!["Ubuntu".to_owned()]);
        assert_eq!(skipped, vec!["Debian".to_owned(), "Arch".to_owned()]);

        let (targets, skipped) = select_distros(&installed, &running, true);
        assert_eq!(targets, installed);
        assert_eq!(skipped, Vec::<String>::new());
    }

    #[test]
    fn flag_values_accept_the_usual_forms() {
        for value in ["1", "true", "TRUE", "yes", "on", " true "] {
            assert!(flag_value(value), "{value}");
        }
        for value in ["0", "false", "no", "off", ""] {
            assert!(!flag_value(value), "{value}");
        }
    }
}
