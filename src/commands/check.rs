//! `chai check`: live end-to-end verification of the proxied path.

use std::io::Read;
use std::path::Path;
use std::process::{Command as Process, ExitCode, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::cli::Args;
use crate::commands::session;
use crate::config::Config;
use crate::provider;
use crate::proxy::Proxy;
use crate::ui::{self, Style};

const LIVE_TIMEOUT: Duration = Duration::from_secs(90);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

struct Outcome {
    code: Option<i32>,
    stdout: String,
    stderr: String,
    timed_out: bool,
}

/// Runs `agy models` through the proxy and reports what happened.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    let config = Config::load();
    Config::write_default_if_missing();
    if args.matrix {
        return crate::matrix::run(style, &config);
    }
    if args.google {
        return crate::google::run(style, &config);
    }
    if !args.json {
        style.banner("live check");
    }

    let agy = match provider::detect_agy() {
        Ok(agy) => agy,
        Err(error) => {
            style.err("agy", &error);
            style.hint("install Antigravity CLI and try again");
            return ExitCode::from(1);
        }
    };
    if !args.json {
        style.ok("agy", &format!("v{} · {}", agy.version, agy.path.display()));
    }

    let proxy = match session::start_proxy(style, args, &config, args.json) {
        Ok(proxy) => proxy,
        Err(code) => {
            if args.json {
                println!("{{\"ok\":false,\"models\":0,\"detail\":\"proxy setup failed\"}}");
            }
            return code;
        }
    };

    let outcome = match ui::spin(style, "running agy models", || {
        run_models(&agy.path, &config, proxy.as_ref())
    }) {
        Ok(outcome) => outcome,
        Err(error) => {
            if let Some(active) = &proxy {
                active.stop();
            }
            style.err("run", &error.to_string());
            return ExitCode::from(1);
        }
    };
    if let Some(active) = &proxy {
        active.stop();
    }

    let models = count_models(&outcome.stdout);
    let failure = classify(&outcome);

    if args.json {
        println!(
            "{{\"ok\":{},\"models\":{},\"code\":{},\"timed_out\":{},\"detail\":\"{}\"}}",
            failure.is_none() && models > 0,
            models,
            outcome.code.unwrap_or(-1),
            outcome.timed_out,
            escape(failure.as_deref().unwrap_or("ok"))
        );
    } else if let Some(reason) = &failure {
        style.err("live", reason);
    } else if models > 0 {
        style.ok("models", &format!("{models} available"));
        style.ok("live", "the proxied path works end to end");
    } else {
        style.warn("models", "no model list returned");
        style.warn("live", "the command succeeded but produced no models");
    }

    if failure.is_none() && models > 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn run_models(path: &Path, config: &Config, proxy: Option<&Proxy>) -> std::io::Result<Outcome> {
    let mut child = Process::new(path);
    child
        .arg("models")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    session::apply_environment(&mut child, config, proxy);
    let mut child = child.spawn()?;

    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if started.elapsed() >= LIVE_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            timed_out = true;
            break None;
        }
        sleep(POLL_INTERVAL);
    };

    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stdout.take() {
        let _ = pipe.read_to_string(&mut stdout);
    }
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }

    Ok(Outcome {
        code: status.and_then(|status| status.code()),
        stdout,
        stderr,
        timed_out,
    })
}

fn count_models(output: &str) -> usize {
    output
        .lines()
        .filter(|line| line.contains('\t') && !line.trim().is_empty())
        .count()
}

fn classify(outcome: &Outcome) -> Option<String> {
    let text = format!("{}\n{}", outcome.stdout, outcome.stderr).to_ascii_lowercase();
    if outcome.timed_out {
        return Some("agy did not answer within 90 seconds".to_owned());
    }
    if text.contains("not eligible") || text.contains("eligibility check failed") {
        return Some(
            "the client eligibility check failed; the agy build is not patched".to_owned(),
        );
    }
    if text.contains("location is not supported") || text.contains("not available in your location")
    {
        return Some("the server rejected the region; the relay is not working".to_owned());
    }
    if text.contains("resource_exhausted") || text.contains("429") || text.contains("quota") {
        return Some("the account quota is exhausted; this is not a region failure".to_owned());
    }
    if text.contains("not logged") || text.contains("unauthorized") || text.contains("401") {
        return Some("agy is not signed in; run it once interactively".to_owned());
    }
    if outcome.code.unwrap_or(1) != 0 {
        return Some(format!(
            "agy exited with code {}",
            outcome.code.unwrap_or(-1)
        ));
    }
    None
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}
