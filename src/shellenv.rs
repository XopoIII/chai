//! Managed proxy block in the user's shell startup files.
//!
//! zsh, fish, bash and PowerShell each read a different file, and the syntax
//! differs, so the block is written per shell and removed by its markers later.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::Config;
use crate::service;
use crate::ui::Style;

/// First and last line of the managed block.
pub(crate) const BEGIN: &str = "# >>> chai >>>";
pub(crate) const END: &str = "# <<< chai <<<";

/// Shell dialect used by a startup file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shell {
    Posix,
    Fish,
    Pwsh,
}

pub(crate) fn env_block(config: &Config, shell: Shell) -> String {
    let url = format!("http://127.0.0.1:{}", config.proxy_port);
    let cloud = config
        .cloud_code_url
        .as_deref()
        .unwrap_or("https://daily-cloudcode-pa.googleapis.com");
    let lines = [
        ("CLOUD_CODE_URL", cloud),
        ("HTTPS_PROXY", url.as_str()),
        ("HTTP_PROXY", url.as_str()),
        ("ALL_PROXY", url.as_str()),
        ("https_proxy", url.as_str()),
        ("http_proxy", url.as_str()),
        ("all_proxy", url.as_str()),
        ("NO_PROXY", "localhost,127.0.0.1,::1"),
        ("no_proxy", "localhost,127.0.0.1,::1"),
    ];
    // PowerShell environment variable names are case-insensitive on Windows.
    let ps_lines = [
        ("CLOUD_CODE_URL", cloud),
        ("HTTPS_PROXY", url.as_str()),
        ("HTTP_PROXY", url.as_str()),
        ("ALL_PROXY", url.as_str()),
        ("NO_PROXY", "localhost,127.0.0.1,::1"),
    ];
    let port = config.proxy_port;
    let mut out = format!(
        "{BEGIN}\n# chai background proxy and telemetry opt-out; `chai uninstall` removes this block\n"
    );
    // Telemetry stays off even while the proxy is down.
    for (key, value) in crate::telemetry::ENV_VARS {
        match shell {
            Shell::Posix => {
                let _ = writeln!(out, "export {key}=\"{value}\"");
            }
            Shell::Fish => {
                let _ = writeln!(out, "set -gx {key} \"{value}\"");
            }
            Shell::Pwsh => {
                let _ = writeln!(out, "$env:{key} = \"{value}\"");
            }
        }
    }
    match shell {
        Shell::Posix => {
            if !config.fail_closed {
                let _ = writeln!(
                    out,
                    "if ! command -v nc >/dev/null 2>&1 || nc -z -w 1 127.0.0.1 {port} >/dev/null 2>&1; then"
                );
            }
            for (key, value) in lines {
                let _ = writeln!(out, "  export {key}=\"{value}\"");
            }
            if !config.fail_closed {
                out.push_str("fi\n");
            }
        }
        Shell::Fish => {
            if !config.fail_closed {
                let _ = writeln!(
                    out,
                    "if not command -q nc; or nc -z -w 1 127.0.0.1 {port} >/dev/null 2>&1"
                );
            }
            for (key, value) in lines {
                let _ = writeln!(out, "    set -gx {key} \"{value}\"");
            }
            if !config.fail_closed {
                out.push_str("end\n");
            }
        }
        Shell::Pwsh => {
            if !config.fail_closed {
                out.push_str("$chaiClient = $null\n$chaiProxyOpen = $false\n");
                out.push_str("try {\n");
                out.push_str("  $chaiClient = New-Object System.Net.Sockets.TcpClient\n");
                let _ = writeln!(out, "  $chaiClient.Connect(\"127.0.0.1\", {port})");
                out.push_str("  $chaiProxyOpen = $true\n");
                out.push_str("} catch { } finally {\n");
                out.push_str("  if ($chaiClient) { $chaiClient.Dispose() }\n}\n");
                out.push_str("if ($chaiProxyOpen) {\n");
            }
            let pad = if config.fail_closed { "" } else { "  " };
            for (key, value) in ps_lines {
                let _ = writeln!(out, "{pad}$env:{key} = \"{value}\"");
            }
            if !config.fail_closed {
                out.push_str("}\n");
                out.push_str(
                    "Remove-Variable chaiClient, chaiProxyOpen -ErrorAction SilentlyContinue\n",
                );
            }
        }
    }
    out.push_str(END);
    out.push('\n');
    out
}

/// Startup files chai manages for the invoking user.
pub(crate) fn shell_targets(home: &Path) -> Vec<(PathBuf, Shell)> {
    let mut targets = Vec::new();
    #[cfg(not(windows))]
    targets.push((home.join(".zshenv"), Shell::Posix));
    #[cfg(windows)]
    {
        let documents = home.join("Documents");
        for directory in ["PowerShell", "WindowsPowerShell"] {
            let profile = documents
                .join(directory)
                .join("Microsoft.PowerShell_profile.ps1");
            targets.push((profile, Shell::Pwsh));
        }
    }
    #[cfg(not(windows))]
    {
        let powershell = home.join(".config").join("powershell");
        if powershell.exists() {
            let profile = powershell.join("Microsoft.PowerShell_profile.ps1");
            targets.push((profile, Shell::Pwsh));
        }
    }
    let fish = home.join(".config").join("fish");
    if fish.exists() {
        targets.push((fish.join("config.fish"), Shell::Fish));
    }
    let bash = home.join(".bash_profile");
    if bash.exists() {
        targets.push((bash, Shell::Posix));
    }
    targets
}

pub(crate) fn write(style: &Style, home: &Path, config: &Config) -> Result<(), String> {
    let mut written = Vec::new();
    for (path, shell) in shell_targets(home) {
        let block = env_block(config, shell);
        let existing = std::fs::read_to_string(&path).unwrap_or_default();
        let updated = upsert_block(&existing, &block);
        if updated == existing {
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        std::fs::write(&path, updated)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        if service::is_root()
            && let Some(owner) = std::env::var_os("SUDO_USER")
        {
            let _ = Command::new("chown").arg(&owner).arg(&path).status();
        }
        written.push(path);
    }
    if written.is_empty() {
        style.info("shell", "proxy variables already present");
    } else {
        for path in written {
            style.ok("shell", &format!("{BEGIN} added to {}", path.display()));
        }
    }
    Ok(())
}

/// Returns true when every shell file already has the current block.
///
/// Comparing the whole block makes an upgrade rewrite an older, unguarded
/// block instead of keeping it because the port still matches.
pub(crate) fn present(home: &Path, config: &Config) -> bool {
    shell_targets(home).into_iter().all(|(path, shell)| {
        let block = env_block(config, shell);
        std::fs::read_to_string(&path).is_ok_and(|text| text.contains(&block))
    })
}

pub(crate) fn remove(home: &Path) -> Result<bool, String> {
    let mut removed = false;
    for (path, _) in shell_targets(home) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Some(updated) = strip_block(&text) else {
            continue;
        };
        std::fs::write(&path, updated)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        removed = true;
    }
    Ok(removed)
}

fn range(text: &str) -> Option<(usize, usize)> {
    let start = text.find(BEGIN)?;
    let rest = &text[start..];
    let mut end = start + rest.find(END)? + END.len();
    if text[end..].starts_with('\n') {
        end += 1;
    }
    Some((start, end))
}

fn upsert_block(text: &str, block: &str) -> String {
    if let Some((start, end)) = range(text) {
        return format!("{}{}{}", &text[..start], block, &text[end..]);
    }
    if text.is_empty() {
        return block.to_owned();
    }
    if text.ends_with('\n') {
        format!("{text}{block}")
    } else {
        format!("{text}\n{block}")
    }
}

fn strip_block(text: &str) -> Option<String> {
    let (start, end) = range(text)?;
    let mut out = format!("{}{}", &text[..start], &text[end..]);
    if out == "\n" {
        out.clear();
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_block_exports_only_while_the_proxy_answers() {
        let block = env_block(&Config::default(), Shell::Posix);
        assert!(block.contains("nc -z -w 1 127.0.0.1 8899"));
        assert!(block.contains("  export HTTPS_PROXY="));
        assert!(block.contains("  export ALL_PROXY=\"http://127.0.0.1:8899\""));
        assert!(block.contains("  export all_proxy=\"http://127.0.0.1:8899\""));
        assert!(block.contains("export DO_NOT_TRACK=\"1\""));
        assert!(block.contains("export DISABLE_TELEMETRY=\"1\""));
        assert!(block.contains("export DISABLE_ERROR_REPORTING=\"1\""));
        assert!(block.contains("export OTEL_SDK_DISABLED=\"true\""));
        for (key, value) in crate::telemetry::ENV_VARS {
            assert!(block.contains(&format!("export {key}=\"{value}\"")));
        }
        let telemetry = block.find("export DO_NOT_TRACK").expect("telemetry line");
        let guard = block.find("if ! command -v nc").expect("guard");
        assert!(
            telemetry < guard,
            "telemetry exports must stay outside the proxy guard"
        );
        let fish = env_block(&Config::default(), Shell::Fish);
        assert!(fish.contains("nc -z -w 1 127.0.0.1 8899"));
        assert!(fish.contains("    set -gx HTTPS_PROXY \""));
        assert!(fish.contains("    set -gx ALL_PROXY \""));
        assert!(fish.contains("set -gx ANTIGRAVITY_DISABLE_TELEMETRY \"1\""));
        assert!(
            fish.find("set -gx DO_NOT_TRACK").expect("fish telemetry")
                < fish.find("if not command -q nc").expect("fish guard")
        );
    }

    #[test]
    fn the_powershell_block_sets_proxy_and_telemetry() {
        let block = env_block(&Config::default(), Shell::Pwsh);
        assert!(block.contains("$env:HTTPS_PROXY = \"http://127.0.0.1:8899\""));
        assert!(block.contains("$env:HTTP_PROXY = \"http://127.0.0.1:8899\""));
        assert!(block.contains("$env:ALL_PROXY = \"http://127.0.0.1:8899\""));
        assert!(
            block.contains("$env:CLOUD_CODE_URL = \"https://daily-cloudcode-pa.googleapis.com\"")
        );
        assert!(block.contains("$env:ANTIGRAVITY_DISABLE_TELEMETRY = \"1\""));
        assert!(block.contains("$env:DO_NOT_TRACK = \"1\""));
        assert!(block.contains("TcpClient"));
        assert!(block.contains("  $env:HTTPS_PROXY = "));
        let telemetry = block.find("$env:DO_NOT_TRACK").expect("telemetry line");
        let guard = block.find("$chaiClient = $null").expect("guard");
        assert!(
            telemetry < guard,
            "telemetry exports must stay outside the proxy guard"
        );
        assert!(!block.contains("export "));
        assert!(!block.contains(":https_proxy"));
    }

    #[test]
    fn fail_closed_powershell_block_has_no_liveness_probe() {
        let config = Config {
            fail_closed: true,
            ..Config::default()
        };
        let block = env_block(&config, Shell::Pwsh);
        assert!(!block.contains("TcpClient"));
        assert!(block.contains("$env:HTTPS_PROXY = \"http://127.0.0.1:8899\""));
        assert!(block.contains("$env:ANTIGRAVITY_DISABLE_TELEMETRY = \"1\""));
    }

    #[test]
    fn adds_a_block_once() {
        let original = "export PATH=/bin\n";
        let first = upsert_block(original, &env_block(&Config::default(), Shell::Posix));
        assert!(first.contains(BEGIN));
        assert!(first.starts_with(original));
        let second = upsert_block(&first, &env_block(&Config::default(), Shell::Posix));
        assert_eq!(first, second);
    }

    #[test]
    fn fail_closed_keeps_proxy_variables_without_a_liveness_probe() {
        let config = Config {
            fail_closed: true,
            ..Config::default()
        };
        let block = env_block(&config, Shell::Posix);
        assert!(!block.contains("nc -z"));
        assert!(block.contains("export HTTPS_PROXY=\"http://127.0.0.1:8899\""));
        let fish = env_block(&config, Shell::Fish);
        assert!(!fish.contains("nc -z"));
        assert!(fish.contains("set -gx HTTPS_PROXY"));
    }

    #[test]
    fn replaces_the_block_for_a_new_port() {
        let first = upsert_block("export X=1\n", &env_block(&Config::default(), Shell::Posix));
        let second = upsert_block(
            &first,
            &env_block(
                &Config {
                    proxy_port: 9000,
                    ..Config::default()
                },
                Shell::Posix,
            ),
        );
        assert!(second.contains("127.0.0.1 9000"));
        assert!(!second.contains("127.0.0.1 8899"));
        assert_eq!(second.matches(BEGIN).count(), 1);
    }

    #[test]
    fn strips_the_block_and_keeps_the_rest() {
        let text = upsert_block("export X=1\n", &env_block(&Config::default(), Shell::Posix));
        assert_eq!(strip_block(&text).unwrap(), "export X=1\n");
        assert!(strip_block("export X=1\n").is_none());
    }

    #[test]
    fn block_round_trips_through_a_missing_file() {
        let text = upsert_block("", &env_block(&Config::default(), Shell::Posix));
        assert!(text.starts_with(BEGIN));
        assert_eq!(strip_block(&text).unwrap(), "");
    }
}
