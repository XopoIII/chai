//! Windows Subsystem for Linux integration.
//!
//! The Windows service listens for WSL2 connections on the private range, and
//! this module writes the proxy block into each distribution's shell startup
//! files. The host address is computed when the shell starts, because WSL2
//! changes it on every reboot.

use std::fmt::Write as _;
use std::path::PathBuf;

use crate::config::Config;
use crate::ui::Style;

mod scripts;
use scripts::{INSTALL_SCRIPT, REMOVE_SCRIPT};

/// Returns true when this is Windows and `wsl.exe` exists.
pub(crate) fn available() -> bool {
    cfg!(windows) && crate::provider::has_cmd("wsl")
}

/// Writes the proxy block into every installed distribution.
pub(crate) fn install(style: &Style) -> Result<(), String> {
    let config = install_config();
    if config.wsl_token.is_none() {
        style.warn(
            "wsl",
            "no proxy token in the system config; run `chai install` so WSL can \
             authenticate to the proxy",
        );
    }
    firewall(style, true);
    let script = install_script(&config);
    run(style, &script, "proxy block written")
}

/// The config the service reads, so the block and the proxy agree on the port.
fn install_config() -> Config {
    std::fs::read_to_string(crate::config::system_config_path())
        .ok()
        .map_or_else(Config::load, |text| Config::parse(&text))
}

/// The install script with the `chai` wrapper filled in for this host.
fn install_script(config: &Config) -> String {
    let exe = host_binary()
        .as_deref()
        .and_then(|path| to_wsl_path(&path.to_string_lossy()));
    let (posix, fish) = shims(exe.as_deref());
    let endpoint = config
        .cloud_code_url
        .as_deref()
        .unwrap_or("https://daily-cloudcode-pa.googleapis.com");
    INSTALL_SCRIPT
        .replace("{{CHAI_COMMAND}}", &posix)
        .replace("{{CHAI_FISH_COMMAND}}", &fish)
        .replace("{{PORT}}", &config.proxy_port.to_string())
        .replace("{{TOKEN}}", config.wsl_token.as_deref().unwrap_or(""))
        .replace("{{CLOUD_POSIX}}", &posix_quote(endpoint))
        .replace("{{CLOUD_FISH}}", &fish_quote(endpoint))
}

/// The Windows binary to call from WSL: the installed one when present.
fn host_binary() -> Option<PathBuf> {
    let installed = crate::service::binary_path();
    if installed.is_file() {
        return Some(installed);
    }
    std::env::current_exe().ok()
}

/// `chai` inside WSL: a native install wins, then `chai.exe` from the Windows
/// PATH, then the absolute path, which works even when WSL drops that PATH.
fn shims(exe: Option<&str>) -> (String, String) {
    let mut posix = String::from(
        "if ! command -v chai >/dev/null 2>&1 && command -v chai.exe >/dev/null 2>&1; then\n  \
         chai() { chai.exe \"$@\"; }\nfi\n",
    );
    let mut fish = String::from(
        "if not command -q chai; and command -q chai.exe\n    function chai\n        \
         chai.exe $argv\n    end\nend\n",
    );
    if let Some(exe) = exe {
        let posix_path = posix_quote(exe);
        let fish_path = fish_quote(exe);
        let _ = write!(
            posix,
            "if ! command -v chai >/dev/null 2>&1 && [ -x '{posix_path}' ]; then\n  \
             chai() {{ '{posix_path}' \"$@\"; }}\nfi\n"
        );
        let _ = write!(
            fish,
            "if not command -q chai; and test -x '{fish_path}'\n    function chai\n        \
             '{fish_path}' $argv\n    end\nend\n"
        );
    }
    (posix, fish)
}

/// `C:\Users\me\chai.exe` becomes `/mnt/c/Users/me/chai.exe`; drives only.
fn to_wsl_path(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    let mut chars = path.chars();
    let drive = chars.next()?;
    if !drive.is_ascii_alphabetic() || chars.next() != Some(':') {
        return None;
    }
    let rest = chars.as_str();
    rest.starts_with('/')
        .then(|| format!("/mnt/{}{rest}", drive.to_ascii_lowercase()))
}

fn posix_quote(text: &str) -> String {
    text.replace('\'', r"'\''")
}

fn fish_quote(text: &str) -> String {
    text.replace('\\', r"\\").replace('\'', r"\'")
}

/// Removes the proxy block from every installed distribution.
pub(crate) fn remove(style: &Style) -> Result<(), String> {
    firewall(style, false);
    run(style, REMOVE_SCRIPT, "proxy block removed")
}

/// Allows the WSL subnet (NAT mode) or loopback (mirrored mode) to reach the
/// proxy port. Only touches the rule when the current process may do so.
#[cfg(windows)]
fn firewall(style: &Style, add: bool) {
    const RULE: &str = "name=chai proxy (WSL)";
    let present = rule_exists(RULE);
    let elevated = crate::service::is_root();
    if !add {
        if !present {
            return;
        }
        if !elevated {
            style.warn("firewall", "run as administrator to remove the WSL rule");
            return;
        }
        let _ = crate::provider::system_command("netsh")
            .args(["advfirewall", "firewall", "delete", "rule", RULE])
            .output();
        return;
    }
    if !elevated {
        if present {
            style.info("firewall", "the WSL rule is already present");
        } else {
            style.warn(
                "firewall",
                "cannot add the WSL rule without administrator rights",
            );
        }
        return;
    }
    let port = install_config().proxy_port;
    let _ = crate::provider::system_command("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", RULE])
        .output();
    let output = crate::provider::system_command("netsh")
        .args([
            "advfirewall",
            "firewall",
            "add",
            "rule",
            RULE,
            "dir=in",
            "action=allow",
            "protocol=TCP",
            &format!("localport={port}"),
            "remoteip=172.16.0.0/12",
        ])
        .output();
    match output {
        Ok(result) if result.status.success() => {
            style.ok("firewall", &format!("TCP {port} open to the WSL subnet"));
        }
        Ok(_) => style.warn(
            "firewall",
            "cannot add the WSL rule; WSL may not reach the proxy",
        ),
        Err(error) => style.warn("firewall", &error.to_string()),
    }
}

#[cfg(windows)]
fn rule_exists(rule: &str) -> bool {
    crate::provider::system_command("netsh")
        .args(["advfirewall", "firewall", "show", "rule", rule])
        .output()
        .is_ok_and(|output| output.status.success())
}

#[cfg(not(windows))]
fn firewall(_style: &Style, _add: bool) {}

#[cfg(windows)]
fn run(style: &Style, script: &str, done: &str) -> Result<(), String> {
    let distros = distros()?;
    if distros.is_empty() {
        style.info("wsl", "no distribution installed");
        return Ok(());
    }
    let encoded = base64(script.as_bytes());
    let command = format!("echo {encoded} | base64 -d | sh");
    for distro in distros {
        let output = crate::provider::system_command("wsl.exe")
            .args(["-d", &distro, "-e", "sh", "-c", &command])
            .output()
            .map_err(|error| format!("cannot run wsl.exe: {error}"))?;
        if output.status.success() {
            report(style, &distro, done, &output.stdout);
        } else {
            let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            style.warn("wsl", &format!("{distro}: {error}"));
        }
    }
    Ok(())
}

/// Prints the block result together with the proxy probe the script ran from
/// inside the distribution.
#[cfg(windows)]
fn report(style: &Style, distro: &str, done: &str, stdout: &[u8]) {
    let text = String::from_utf8_lossy(stdout);
    let probe = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("chai-wsl "));
    let generic = || style.ok("wsl", &format!("{distro}: {done}"));
    match probe {
        Some(rest) => match rest.strip_prefix("ok ") {
            Some(address) => style.ok("wsl", &format!("{distro}: {done}, proxy {address} answers")),
            None if rest == "down" => style.warn(
                "wsl",
                &format!("{distro}: {done}, but no proxy answers; the shell stays direct"),
            ),
            None if rest == "unknown" => style.info(
                "wsl",
                &format!("{distro}: {done}; cannot probe the proxy from here"),
            ),
            None => generic(),
        },
        None => generic(),
    }
}

#[cfg(not(windows))]
fn run(_style: &Style, _script: &str, _done: &str) -> Result<(), String> {
    Err("WSL integration is only available on Windows".to_owned())
}

/// Distributions whose proxy block predates the mirrored-network detection.
///
/// Read-only: `chai doctor` uses it to point at a one-time `chai wsl install`.
#[cfg(windows)]
pub(crate) fn stale_blocks() -> Vec<String> {
    let Ok(distros) = distros() else {
        return Vec::new();
    };
    distros
        .into_iter()
        .filter(|distro| {
            crate::provider::system_command("wsl.exe")
                .args(["-d", distro, "-e", "sh", "-c", scripts::STALE_SCRIPT])
                .output()
                .is_ok_and(|output| output.status.success())
        })
        .collect()
}

#[cfg(windows)]
pub(crate) fn distros() -> Result<Vec<String>, String> {
    let output = crate::provider::system_command("wsl.exe")
        .args(["-l", "-q"])
        .output()
        .map_err(|error| format!("cannot run wsl.exe: {error}"))?;
    if !output.status.success() {
        return Err("cannot list WSL distributions".to_owned());
    }
    Ok(decode_list(&output.stdout))
}

/// Decodes `wsl.exe -l -q`, which prints UTF-16LE on most builds.
#[cfg(any(windows, test))]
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
        .map(str::to_owned)
        .collect()
}

#[cfg(any(windows, test))]
fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let bytes = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        out.push(ALPHABET[(bytes[0] >> 2) as usize] as char);
        out.push(ALPHABET[(((bytes[0] & 0x03) << 4) | (bytes[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(((bytes[1] & 0x0F) << 2) | (bytes[2] >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(bytes[2] & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_windows_paths_for_wsl() {
        assert_eq!(
            to_wsl_path(r"C:\Users\me\chai.exe").as_deref(),
            Some("/mnt/c/Users/me/chai.exe")
        );
        assert_eq!(
            to_wsl_path(r"\\?\C:\ProgramData\chai\chai.exe").as_deref(),
            Some("/mnt/c/ProgramData/chai/chai.exe")
        );
        assert_eq!(to_wsl_path(r"\\server\share\chai.exe"), None);
        assert_eq!(to_wsl_path("/usr/local/bin/chai"), None);
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64(b"hello"), "aGVsbG8=");
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
    }

    #[test]
    fn fills_the_port_and_the_endpoint_from_the_config() {
        let config = Config {
            proxy_port: 9000,
            cloud_code_url: Some("https://example.test".to_owned()),
            ..Config::default()
        };
        let script = install_script(&config);
        assert!(script.contains("chai_port='9000'"));
        assert!(script.contains("https://example.test"));
        assert!(script.contains("export ALL_PROXY=\"$HTTPS_PROXY\""));
        assert!(script.contains("set -gx ALL_PROXY \"$HTTPS_PROXY\""));
        assert!(script.contains("export DO_NOT_TRACK=1"));
        assert!(script.contains("export OTEL_SDK_DISABLED=true"));
        assert!(script.contains("export ANTIGRAVITY_DISABLE_TELEMETRY=1"));
        assert!(script.contains("set -gx DO_NOT_TRACK 1"));
        assert!(script.contains("set -gx OTEL_SDK_DISABLED true"));
        assert!(script.contains("wslinfo --networking-mode"));
        assert!(!script.contains("{{"));
    }

    #[test]
    fn leaves_the_shell_direct_when_no_proxy_answers() {
        let script = install_script(&Config::default());
        assert!(script.contains("chai-wsl down"));
        assert!(script.contains("unset CLOUD_CODE_URL"));
    }

    #[test]
    fn the_block_carries_the_token_when_the_config_has_one() {
        let token = "0123456789abcdef0123456789abcdef";
        let config = Config {
            wsl_token: Some(token.to_owned()),
            ..Config::default()
        };
        let script = install_script(&config);
        assert!(script.contains(&format!("chai_token='{token}'")));
        assert!(script.contains("http://chai:$chai_token@$chai_host:$chai_port"));
        assert!(!script.contains("{{TOKEN}}"));

        let bare = install_script(&Config::default());
        assert!(bare.contains("chai_token=''"));
    }

    #[test]
    fn replaces_the_block_instead_of_skipping_it() {
        let script = install_script(&Config::default());
        assert!(!script.contains("grep -q '^# >>> chai >>>$'"));
        assert!(script.contains("write_blocks"));
        assert!(script.contains("# <<< chai command <<<"));
    }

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
    }
}
