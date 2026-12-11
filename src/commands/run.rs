//! `chipai` default command: preflight, start the proxy, run `agy`.

use std::process::{Command as Process, ExitCode, ExitStatus, Stdio};
use std::sync::atomic::Ordering;

use crate::cli::Args;
use crate::commands::session;
use crate::config::Config;
use crate::journal;
use crate::provider::{self, Agy};
use crate::ui::Style;

/// Runs the whole session: checks, proxy, child process, cleanup.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    let config = Config::load();
    Config::write_default_if_missing();
    style.banner("Antigravity CLI through a session proxy");

    let agy = match provider::detect_agy() {
        Ok(agy) => agy,
        Err(error) => {
            style.err("agy", &error);
            style.hint("install Antigravity CLI and try again");
            return ExitCode::from(1);
        }
    };
    report_agy(style, &agy);
    recover_journal(style);

    let proxy = match session::start_proxy(style, args, &config, false) {
        Ok(proxy) => proxy,
        Err(code) => return code,
    };

    if proxy.is_some() {
        style.info("session", "agy starts here; Ctrl-C stops everything");
    }
    style.blank();

    let status = launch(args, &config, &agy, proxy.as_ref());
    let connections = proxy
        .as_ref()
        .map_or(0, |active| active.connections.load(Ordering::Relaxed));
    if let Some(active) = &proxy {
        active.stop();
    }
    style.blank();
    report(style, status, connections, proxy.is_some())
}

fn report_agy(style: &Style, agy: &Agy) {
    style.ok(
        "agy",
        &format!(
            "v{} · {:.0} MB · {}",
            agy.version,
            agy.size as f64 / 1_000_000.0,
            agy.path.display()
        ),
    );
}

fn recover_journal(style: &Style) {
    if journal::is_dirty() {
        style.warn(
            "journal",
            "unfinished changes found; restoring before start",
        );
        let _ = journal::restore_all();
    }
}

fn launch(
    args: &Args,
    config: &Config,
    agy: &Agy,
    proxy: Option<&crate::proxy::Proxy>,
) -> std::io::Result<ExitStatus> {
    let mut child = Process::new(&agy.path);
    child.args(&args.passthrough);
    session::apply_environment(&mut child, config, proxy);
    child
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    child.status()
}

fn report(
    style: &Style,
    status: std::io::Result<ExitStatus>,
    connections: u64,
    had_proxy: bool,
) -> ExitCode {
    match status {
        Ok(code) => {
            let value = code.code().unwrap_or(-1);
            style.ok("agy", &format!("exited with code {value}"));
            if had_proxy {
                style.info("connections", &connections.to_string());
            }
            style.ok("cleanup", "proxy stopped; system files were not changed");
            if code.success() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(value.clamp(0, 255) as u8)
            }
        }
        Err(error) => {
            style.err("spawn", &error.to_string());
            ExitCode::from(1)
        }
    }
}
