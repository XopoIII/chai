//! Managed proxy block in the user's shell startup files.
//!
//! zsh, fish and bash each read a different file, and the syntax differs, so
//! the block is written per shell and removed by its markers later.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::Config;
use crate::service;
use crate::ui::Style;

/// First and last line of the managed block.
pub(crate) const BEGIN: &str = "# >>> chipai >>>";
pub(crate) const END: &str = "# <<< chipai <<<";

/// Shell dialect used by a startup file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shell {
    Posix,
    Fish,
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
        ("https_proxy", url.as_str()),
        ("http_proxy", url.as_str()),
        ("NO_PROXY", "localhost,127.0.0.1,::1"),
        ("no_proxy", "localhost,127.0.0.1,::1"),
    ];
    let mut out =
        format!("{BEGIN}\n# chipai background proxy; `chipai uninstall` removes this block\n");
    for (key, value) in lines {
        match shell {
            Shell::Posix => {
                let _ = writeln!(out, "export {key}=\"{value}\"");
            }
            Shell::Fish => {
                let _ = writeln!(out, "set -gx {key} \"{value}\"");
            }
        }
    }
    out.push_str(END);
    out.push('\n');
    out
}

/// Startup files chipai manages for the invoking user.
pub(crate) fn shell_targets(home: &Path) -> Vec<(PathBuf, Shell)> {
    let mut targets = vec![(home.join(".zshenv"), Shell::Posix)];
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

/// Returns true when every shell file already has our block for this port.
pub(crate) fn present(home: &Path, config: &Config) -> bool {
    let marker = format!("127.0.0.1:{}", config.proxy_port);
    shell_targets(home).into_iter().all(|(path, _)| {
        std::fs::read_to_string(&path)
            .is_ok_and(|text| text.contains(BEGIN) && text.contains(&marker))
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
    fn adds_a_block_once() {
        let original = "export PATH=/bin\n";
        let first = upsert_block(original, &env_block(&Config::default(), Shell::Posix));
        assert!(first.contains(BEGIN));
        assert!(first.starts_with(original));
        let second = upsert_block(&first, &env_block(&Config::default(), Shell::Posix));
        assert_eq!(first, second);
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
        assert!(second.contains("127.0.0.1:9000"));
        assert!(!second.contains("127.0.0.1:8899"));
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
