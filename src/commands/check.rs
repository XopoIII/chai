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

mod classify;
#[cfg(test)]
use classify::parse_message_size;
use classify::{Failure, classify, failure_detail, verification_error_id};

const LIVE_TIMEOUT: Duration = Duration::from_secs(90);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

struct Outcome {
    code: Option<i32>,
    stdout: String,
    stderr: String,
    timed_out: bool,
}

/// One live attempt: the proxy it ran through, what `agy` answered, and the
/// addresses that carried the request.
struct Attempt {
    models: usize,
    outcome: Outcome,
    primary: Vec<String>,
}

/// Runs `agy models` through the proxy and reports what happened.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    core(style, args, true)
}

/// Runs the same live check without a banner, for the installer's last step.
///
/// It is the only step that proves the model answers, and an install that never
/// proves it is exactly what users cannot debug later.
pub(crate) fn verify(style: &Style) -> ExitCode {
    core(style, &Args::default(), false)
}

fn core(style: &Style, args: &Args, banner: bool) -> ExitCode {
    let config = Config::load();
    Config::write_default_if_missing();
    if args.matrix {
        return crate::matrix::run(style, &config);
    }
    if args.google {
        return crate::google::run(style, &config);
    }
    if banner && !args.json {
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

    // A region rejection is a property of the relay, not of the account, so one
    // more attempt with the next address is cheap and turns a dead end into a
    // working setup. Only the region class retries: a quota or auth failure
    // would fail identically everywhere.
    let mut tries = 0;
    loop {
        tries += 1;
        let attempt = match live(style, args, &config, &agy.path) {
            Ok(attempt) => attempt,
            Err(code) => return code,
        };
        let failure = classify(&attempt.outcome);
        if failure == Some(Failure::Region) && !attempt.primary.is_empty() {
            crate::quarantine::block_all(&attempt.primary, "the API rejected the relay's region");
        }
        if should_retry(
            failure,
            tries,
            crate::relaylist::live(&config).len(),
            args.relay.is_none(),
        ) {
            if !args.json {
                style.warn("relay", "the region was rejected; trying the next address");
            }
            continue;
        }
        if failure.is_none() && attempt.models > 0 {
            crate::modelstamp::record(attempt.models);
            // A success is the only proof that the whole path works; keep the
            // configuration that produced it for `chai doctor --fix`.
            crate::snapshot::save();
        }
        let detail = failure.map_or_else(
            || "ok".to_owned(),
            |failure| failure_detail(failure, &attempt.outcome),
        );
        report(
            style,
            args,
            failure,
            &attempt.outcome,
            attempt.models,
            &detail,
            &attempt.primary,
        );

        return if failure.is_none() && attempt.models > 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }
}

/// Starts a proxy, runs the live command and stops the proxy again.
fn live(style: &Style, args: &Args, config: &Config, agy: &Path) -> Result<Attempt, ExitCode> {
    let proxy = match session::start_proxy(style, args, config, args.json) {
        Ok(proxy) => proxy,
        Err(code) => {
            if args.json {
                println!("{{\"ok\":false,\"models\":0,\"detail\":\"proxy setup failed\"}}");
            }
            return Err(code);
        }
    };

    let outcome = match ui::spin(style, "running agy models", || {
        run_models(agy, config, proxy.as_ref())
    }) {
        Ok(outcome) => outcome,
        Err(error) => {
            if let Some(active) = &proxy {
                active.stop();
            }
            style.err("run", &error.to_string());
            return Err(ExitCode::from(1));
        }
    };
    // The address that carried the request is the one the region rejection
    // applies to; the proxy is stopped after the pins are read.
    let primary = proxy.as_ref().map_or_else(Vec::new, Proxy::primary);
    if let Some(active) = &proxy {
        active.stop();
    }
    Ok(Attempt {
        models: count_models(&outcome.stdout),
        outcome,
        primary,
    })
}

/// Only a region rejection is worth a second attempt, and only when another
/// address is left and the address was not pinned by hand: an explicit `--relay`
/// would be used again, so the retry would repeat the same failure.
fn should_retry(failure: Option<Failure>, tries: usize, live: usize, automatic: bool) -> bool {
    failure == Some(Failure::Region) && tries < 2 && live > 0 && automatic
}

/// Prints the result once, in the shape the caller asked for.
fn report(
    style: &Style,
    args: &Args,
    failure: Option<Failure>,
    outcome: &Outcome,
    models: usize,
    detail: &str,
    primary: &[String],
) {
    let relay = primary.first().map_or("", String::as_str);
    let error_id = (failure == Some(Failure::Verification))
        .then(|| verification_error_id(outcome))
        .flatten();
    if args.json {
        let error = error_id
            .as_deref()
            .map_or_else(|| "null".to_owned(), |id| format!("\"{}\"", escape(id)));
        println!(
            "{{\"schema\":1,\"ok\":{},\"models\":{},\"code\":{},\"timed_out\":{},\"class\":\"{}\",\"relay\":\"{}\",\"detail\":\"{}\",\"error_id\":{error}}}",
            failure.is_none() && models > 0,
            models,
            outcome.code.unwrap_or(-1),
            outcome.timed_out,
            failure.map_or("ok", Failure::class),
            escape(relay),
            escape(detail),
        );
    } else if let Some(failure) = failure {
        style.err("live", detail);
        if !relay.is_empty() {
            style.info("relay", relay);
        }
        if failure == Failure::Region {
            style.hint(
                "the rejected relay is set aside for 30 minutes; \
                 `chai relay list` shows it, `chai relay clear` retries it",
            );
        }
        if failure == Failure::Unpatched || failure == Failure::Plans {
            style.hint(
                "run `chai patch status`; a `chai update` may add a signature \
                 for this agy version",
            );
        }
        if failure == Failure::TooLarge {
            style.hint(
                "the path works; start a new chat or trim the conversation under the size limit",
            );
        }
        if failure == Failure::NotFound {
            style.hint(
                "retry once or pick another model; this is a server-side miss, not the relay",
            );
        }
        if failure == Failure::Account || failure == Failure::Verification {
            style.hint("this layer belongs to the account, not to the relay or the patch");
        }
        if failure == Failure::Verification {
            style.hint(
                "complete the account verification in the browser with the same account, \
                 then run `chai check` again",
            );
            if let Some(id) = &error_id {
                style.info("error id", id);
            }
        }
        if failure == Failure::Tls {
            style.hint(
                "TLS stays end to end: check the system date and time, a corporate \
                 intercepting proxy, or the OS certificate store",
            );
        }
    } else if models > 0 {
        style.ok("models", &format!("{models} available"));
        style.ok("live", "the proxied path works end to end");
        if !relay.is_empty() {
            style.info("relay", relay);
        }
    } else {
        style.warn("models", "no model list returned");
        style.warn("live", "the command succeeded but produced no models");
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

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
