//! `chai install` and `chai uninstall`: the persistent system service.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::cli::Args;
use crate::config::Config;
use crate::service;
use crate::ui::Style;
use crate::web;

const BEGIN: &str = "# >>> chai >>>";
const END: &str = "# <<< chai <<<";

/// Installs the service, its configuration and the shell environment.
pub(crate) fn install(style: &Style, args: &Args) -> ExitCode {
    if !service::supported() {
        style.err("service", "this platform has no supported service manager");
        return ExitCode::from(1);
    }
    if !confirm(style, "Install the chai background service?", args.yes) {
        return ExitCode::from(1);
    }
    let home = user_home();
    let config = user_config(&home);

    if !service::is_root() {
        let code = elevate(style, args, "install");
        if code == ExitCode::SUCCESS
            && !env_present(&home, &config)
            && let Err(error) = write_env_block(style, &home, &config)
        {
            style.warn("shell", &error);
        }
        return code;
    }

    style.banner("install the background service");
    let code = install_system(style, &home, args);
    if code == ExitCode::SUCCESS {
        match write_env_block(style, &home, &config) {
            Ok(()) => {}
            Err(error) => style.warn("shell", &error),
        }
        style.ok("done", "chai now starts at boot and keeps running");
        style.hint("run `chai` to open the menu");
    }
    code
}

/// Removes the service, every file it wrote and the shell environment.
pub(crate) fn uninstall(style: &Style, args: &Args) -> ExitCode {
    if !args.yes
        && !confirm(
            style,
            "Remove the chai service and all its files?",
            args.yes,
        )
    {
        return ExitCode::from(1);
    }
    if !service::is_root() {
        return elevate(style, args, "uninstall");
    }
    style.banner("full removal");
    let home = user_home();
    let mut failures = 0;

    if let Err(error) = service::unload().and_then(|()| service::remove_unit()) {
        style.warn("service", &error);
        failures += 1;
    } else {
        style.ok("service", "stopped and removed");
    }
    if web::has_state() {
        match web::revert() {
            Ok(paths) => style.ok("resolver", &format!("{} files restored", paths.len())),
            Err(error) => {
                style.warn("resolver", &error);
                failures += 1;
            }
        }
    }
    web::clear_state();
    match remove_env_block(&home) {
        Ok(true) => style.ok("shell", "proxy variables removed"),
        Ok(false) => {}
        Err(error) => {
            style.warn("shell", &error);
            failures += 1;
        }
    }
    remove_system_files(style);
    if failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn install_system(style: &Style, home: &Path, args: &Args) -> ExitCode {
    let binary = service::binary_path();
    match install_binary(&binary) {
        Ok(()) => style.ok("binary", &binary.display().to_string()),
        Err(error) => {
            style.err("binary", &error);
            return ExitCode::from(1);
        }
    }

    let target = crate::config::system_config_path();
    if target.exists() {
        style.info("config", &format!("kept {}", target.display()));
    } else {
        match copy_user_config(home) {
            Ok(()) => style.ok("config", &target.display().to_string()),
            Err(error) => style.warn("config", &format!("cannot write the copy: {error}")),
        }
    }

    if let Err(error) = service::write_unit(&binary) {
        style.err("unit", &error);
        return ExitCode::from(1);
    }
    style.ok("unit", "written");
    if let Err(error) = service::load() {
        style.err("service", &error);
        return ExitCode::from(1);
    }
    style.ok("service", "loaded");
    std::thread::sleep(std::time::Duration::from_millis(1500));
    if web::supported() && web::applied_count() == 0 {
        style.info(
            "browser",
            "rules are being prepared; `chai status` shows when they are ready",
        );
    }
    if args.verbose {
        style.info("log", &service::log_path().display().to_string());
    }
    ExitCode::SUCCESS
}

/// Copies the invoking user's config to the system path.
pub(crate) fn copy_user_config(home: &Path) -> Result<(), String> {
    let target = crate::config::system_config_path();
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    let source = user_config_path(home);
    if source.exists() {
        std::fs::copy(&source, &target)
            .map(|_| ())
            .map_err(|error| format!("cannot write {}: {error}", target.display()))
    } else {
        crate::config::write_template(&target)
            .map_err(|error| format!("cannot write {}: {error}", target.display()))
    }
}

/// Ensures the service has a system config after an update.
pub(crate) fn ensure_system_config(style: &Style) {
    if crate::config::system_config_path().exists() {
        return;
    }
    match copy_user_config(&user_home()) {
        Ok(()) => style.ok(
            "config",
            &crate::config::system_config_path().display().to_string(),
        ),
        Err(error) => style.warn("config", &error),
    }
}

fn install_binary(target: &Path) -> Result<(), String> {
    let source = std::env::current_exe()
        .map_err(|error| format!("cannot find the current executable: {error}"))?;
    if source == target {
        return Ok(());
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    if service::is_active() {
        let _ = service::stop();
        service::wait_until_inactive();
    }
    let temporary = target.with_extension("new");
    std::fs::copy(&source, &temporary)
        .map_err(|error| format!("cannot copy to {}: {error}", temporary.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&temporary, target)
        .map_err(|error| format!("cannot replace {}: {error}", target.display()))?;
    Ok(())
}

fn remove_system_files(style: &Style) {
    let binary = service::binary_path();
    if binary.exists() {
        match std::fs::remove_file(&binary) {
            Ok(()) => style.ok("binary", "removed"),
            Err(error) => style.warn("binary", &error.to_string()),
        }
    }
    for directory in [
        crate::config::system_config_dir(),
        crate::config::system_data_dir(),
    ] {
        if directory.exists() {
            let _ = std::fs::remove_dir_all(&directory);
            style.ok("files", &directory.display().to_string());
        }
    }
    let log = service::log_path();
    if log.exists() {
        let _ = std::fs::remove_file(&log);
        style.ok("log", &log.display().to_string());
    }
}

#[cfg(not(windows))]
fn elevate(style: &Style, args: &Args, verb: &str) -> ExitCode {
    let Ok(executable) = std::env::current_exe() else {
        style.err("sudo", "cannot resolve the current executable");
        return ExitCode::from(1);
    };
    let mut command = Command::new("sudo");
    command.arg("--").arg(executable).arg(verb).arg("--yes");
    if args.force {
        command.arg("--force");
    }
    if args.verbose {
        command.arg("--verbose");
    }
    style.info("sudo", "requesting administrator rights");
    match command.status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(error) => {
            style.err("sudo", &error.to_string());
            ExitCode::from(1)
        }
    }
}

#[cfg(windows)]
fn elevate(style: &Style, _args: &Args, _verb: &str) -> ExitCode {
    style.err("admin", "installing the service needs administrator rights");
    style.hint("open PowerShell as administrator and run `chai install` again");
    ExitCode::from(1)
}

fn confirm(style: &Style, question: &str, forced: bool) -> bool {
    if forced {
        return true;
    }
    if !std::io::stdin().is_terminal() {
        style.warn("confirm", "not a terminal; pass --yes");
        return false;
    }
    print!("  {question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Home directory of the invoking user, even under sudo.
fn user_home() -> PathBuf {
    if let Some(name) = std::env::var_os("SUDO_USER") {
        let name = name.to_string_lossy().into_owned();
        if name != "root"
            && !name.is_empty()
            && let Some(home) = passwd_home(&name)
        {
            return home;
        }
    }
    crate::config::home()
}

fn passwd_home(name: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string("/etc/passwd").ok()?;
    for line in text.lines() {
        let mut fields = line.split(':');
        if fields.next()? != name {
            continue;
        }
        let home = fields.nth(4)?;
        if !home.is_empty() {
            return Some(PathBuf::from(home));
        }
    }
    None
}

fn user_config_path(home: &Path) -> PathBuf {
    home.join(".config").join("chai").join("config.conf")
}

fn user_config(home: &Path) -> Config {
    std::fs::read_to_string(user_config_path(home))
        .map_or_else(|_| Config::default(), |text| Config::parse(&text))
}

fn env_block(config: &Config) -> String {
    let url = format!("http://127.0.0.1:{}", config.proxy_port);
    let cloud = config
        .cloud_code_url
        .as_deref()
        .unwrap_or("https://daily-cloudcode-pa.googleapis.com");
    format!(
        "{BEGIN}\n\
# chai background proxy; `chai uninstall` removes this block\n\
export CLOUD_CODE_URL=\"{cloud}\"\n\
export HTTPS_PROXY=\"{url}\"\n\
export HTTP_PROXY=\"{url}\"\n\
export https_proxy=\"{url}\"\n\
export http_proxy=\"{url}\"\n\
export NO_PROXY=\"localhost,127.0.0.1,::1\"\n\
export no_proxy=\"localhost,127.0.0.1,::1\"\n\
{END}\n"
    )
}

#[cfg(unix)]
fn shell_env_path(home: &Path) -> Option<PathBuf> {
    Some(home.join(".zshenv"))
}

#[cfg(windows)]
fn shell_env_path(_home: &Path) -> Option<PathBuf> {
    None
}

fn write_env_block(style: &Style, home: &Path, config: &Config) -> Result<(), String> {
    let Some(path) = shell_env_path(home) else {
        style.info(
            "shell",
            "set HTTPS_PROXY by hand on this platform; the service port is shown by `chai status`",
        );
        return Ok(());
    };
    let block = env_block(config);
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let updated = upsert_block(&existing, &block);
    if updated == existing {
        style.info("shell", "proxy variables already present");
        return Ok(());
    }
    std::fs::write(&path, updated)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    if service::is_root()
        && let Some(owner) = std::env::var_os("SUDO_USER")
    {
        let _ = Command::new("chown").arg(&owner).arg(&path).status();
    }
    style.ok("shell", &format!("{BEGIN} added to {}", path.display()));
    Ok(())
}

/// Returns true when the shell file already has our block for this port.
fn env_present(home: &Path, config: &Config) -> bool {
    let Some(path) = shell_env_path(home) else {
        return true;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return false;
    };
    text.contains(BEGIN) && text.contains(&format!("127.0.0.1:{}", config.proxy_port))
}

fn remove_env_block(home: &Path) -> Result<bool, String> {
    let Some(path) = shell_env_path(home) else {
        return Ok(false);
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(false);
    };
    let Some(updated) = strip_block(&text) else {
        return Ok(false);
    };
    std::fs::write(&path, updated)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    Ok(true)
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
        let first = upsert_block(original, &env_block(&Config::default()));
        assert!(first.contains(BEGIN));
        assert!(first.starts_with(original));
        let second = upsert_block(&first, &env_block(&Config::default()));
        assert_eq!(first, second);
    }

    #[test]
    fn replaces_the_block_for_a_new_port() {
        let first = upsert_block("export X=1\n", &env_block(&Config::default()));
        let second = upsert_block(
            &first,
            &env_block(&Config {
                proxy_port: 9000,
                ..Config::default()
            }),
        );
        assert!(second.contains("127.0.0.1:9000"));
        assert!(!second.contains("127.0.0.1:8899"));
        assert_eq!(second.matches(BEGIN).count(), 1);
    }

    #[test]
    fn strips_the_block_and_keeps_the_rest() {
        let text = upsert_block("export X=1\n", &env_block(&Config::default()));
        assert_eq!(strip_block(&text).unwrap(), "export X=1\n");
        assert!(strip_block("export X=1\n").is_none());
    }

    #[test]
    fn block_round_trips_through_a_missing_file() {
        let text = upsert_block("", &env_block(&Config::default()));
        assert!(text.starts_with(BEGIN));
        assert_eq!(strip_block(&text).unwrap(), "");
    }
}
