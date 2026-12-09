//! Windows Subsystem for Linux integration.
//!
//! The Windows service listens for WSL2 connections on the private range, and
//! this module writes the proxy block into each distribution's shell startup
//! files. The host address is computed when the shell starts, because WSL2
//! changes it on every reboot.

use std::fmt::Write as _;
use std::path::PathBuf;

use crate::ui::Style;

/// Shell block written inside every distribution.
const INSTALL_SCRIPT: &str = r#"set -eu
add() {
  file="$1"
  [ -f "$file" ] || return 0
  grep -q '^# >>> chai >>>$' "$file" && return 0
  cat >> "$file" <<'CHAI_BLOCK'

# >>> chai >>>
# chai: Windows service proxy; the host address changes on reboot
chai_host="$(ip route show default 2>/dev/null | awk '{print $3}')"
if [ -n "$chai_host" ]; then
  export CLOUD_CODE_URL="https://daily-cloudcode-pa.googleapis.com"
  export HTTPS_PROXY="http://$chai_host:8899"
  export HTTP_PROXY="http://$chai_host:8899"
  export https_proxy="$HTTPS_PROXY"
  export http_proxy="$HTTP_PROXY"
  export NO_PROXY="localhost,127.0.0.1,::1"
  export no_proxy="$NO_PROXY"
fi
# <<< chai <<<
CHAI_BLOCK
}
add "$HOME/.bashrc"
add "$HOME/.zshrc"
add "$HOME/.profile"
add_fish() {
  directory="$HOME/.config/fish"
  file="$directory/config.fish"
  [ -d "$directory" ] || return 0
  [ -f "$file" ] || : > "$file"
  grep -q '^# >>> chai >>>$' "$file" && return 0
  cat >> "$file" <<'CHAI_FISH'

# >>> chai >>>
# chai: Windows service proxy; the host address changes on reboot
set -l chai_host (ip route show default 2>/dev/null | awk '{print $3}')
if test -n "$chai_host"
    set -gx CLOUD_CODE_URL "https://daily-cloudcode-pa.googleapis.com"
    set -gx HTTPS_PROXY "http://$chai_host:8899"
    set -gx HTTP_PROXY "http://$chai_host:8899"
    set -gx https_proxy "$HTTPS_PROXY"
    set -gx http_proxy "$HTTP_PROXY"
    set -gx NO_PROXY "localhost,127.0.0.1,::1"
    set -gx no_proxy "$NO_PROXY"
end
# <<< chai <<<
CHAI_FISH
}
add_fish
add_command() {
  file="$1"
  [ -f "$file" ] || return 0
  grep -q '^# >>> chai command >>>$' "$file" && return 0
  cat >> "$file" <<'CHAI_COMMAND'

# >>> chai command >>>
# chai: run the Windows binary from WSL; a native chai wins
{{CHAI_COMMAND}}# <<< chai command <<<
CHAI_COMMAND
}
add_command "$HOME/.bashrc"
add_command "$HOME/.zshrc"
add_command "$HOME/.profile"
add_fish_command() {
  directory="$HOME/.config/fish"
  file="$directory/config.fish"
  [ -d "$directory" ] || return 0
  [ -f "$file" ] || : > "$file"
  grep -q '^# >>> chai command >>>$' "$file" && return 0
  cat >> "$file" <<'CHAI_FISH_COMMAND'

# >>> chai command >>>
# chai: run the Windows binary from WSL; a native chai wins
{{CHAI_FISH_COMMAND}}# <<< chai command <<<
CHAI_FISH_COMMAND
}
add_fish_command
"#;

/// Removes the block from the same files.
const REMOVE_SCRIPT: &str = r#"set -eu
for file in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile" "$HOME/.config/fish/config.fish"; do
  [ -f "$file" ] || continue
  sed -i '/^# >>> chai >>>$/,/^# <<< chai <<<$/d' "$file"
  sed -i '/^# >>> chai command >>>$/,/^# <<< chai command <<<$/d' "$file"
done
"#;

/// Returns true when this is Windows and `wsl.exe` exists.
pub(crate) fn available() -> bool {
    cfg!(windows) && crate::provider::has_cmd("wsl")
}

/// Writes the proxy block into every installed distribution.
pub(crate) fn install(style: &Style) -> Result<(), String> {
    firewall(style, true);
    let script = install_script();
    run(style, &script, "proxy block written")
}

/// The install script with the `chai` wrapper filled in for this host.
fn install_script() -> String {
    let exe = host_binary()
        .as_deref()
        .and_then(|path| to_wsl_path(&path.to_string_lossy()));
    let (posix, fish) = shims(exe.as_deref());
    INSTALL_SCRIPT
        .replace("{{CHAI_COMMAND}}", &posix)
        .replace("{{CHAI_FISH_COMMAND}}", &fish)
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

/// Allows the WSL subnet to reach the proxy port on the Windows side.
#[cfg(windows)]
fn firewall(style: &Style, add: bool) {
    const RULE: &str = "name=chai proxy (WSL)";
    let _ = std::process::Command::new("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", RULE])
        .output();
    if !add {
        return;
    }
    let port = crate::config::Config::load().proxy_port;
    let output = std::process::Command::new("netsh")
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
        let output = std::process::Command::new("wsl.exe")
            .args(["-d", &distro, "-e", "sh", "-c", &command])
            .output()
            .map_err(|error| format!("cannot run wsl.exe: {error}"))?;
        if output.status.success() {
            style.ok("wsl", &format!("{distro}: {done}"));
        } else {
            let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            style.warn("wsl", &format!("{distro}: {error}"));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn run(_style: &Style, _script: &str, _done: &str) -> Result<(), String> {
    Err("WSL integration is only available on Windows".to_owned())
}

#[cfg(windows)]
fn distros() -> Result<Vec<String>, String> {
    let output = std::process::Command::new("wsl.exe")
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
