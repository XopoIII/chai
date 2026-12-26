//! `chai exec`: run any command through the session proxy.

use std::process::{Command as Process, ExitCode, Stdio};

use crate::cli::Args;
use crate::commands::session;
use crate::config::Config;
use crate::provider;
use crate::ui::Style;

/// Starts the proxy, applies it to the child and waits for it to finish.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    let config = Config::load();
    Config::write_default_if_missing();
    let _ = crate::telemetry::ensure_default();
    let Some(program) = args.passthrough.first().cloned() else {
        style.err("exec", "no command given");
        style.hint("for example: chai exec claude");
        return ExitCode::from(2);
    };
    if provider::which(&program).is_none() && !std::path::Path::new(&program).is_file() {
        style.err("exec", &format!("{program} not found in PATH"));
        return ExitCode::from(1);
    }
    style.banner(&format!("{program} through the session proxy"));

    let proxy = match session::start_proxy(style, args, &config, false) {
        Ok(proxy) => proxy,
        Err(code) => return code,
    };

    let mut child = Process::new(&program);
    child.args(&args.passthrough[1..]);
    session::apply_environment(&mut child, &config, proxy.as_ref());
    child
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    let status = child.status();
    if let Some(active) = &proxy {
        active.stop();
    }

    match status {
        Ok(code) => {
            let value = code.code().unwrap_or(-1);
            if code.success() {
                ExitCode::SUCCESS
            } else {
                style.err("exit", &format!("{program} returned {value}"));
                ExitCode::from(value.clamp(1, 255) as u8)
            }
        }
        Err(error) => {
            style.err("spawn", &error.to_string());
            ExitCode::from(1)
        }
    }
}
