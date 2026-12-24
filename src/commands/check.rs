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
    if args.json {
        println!(
            "{{\"schema\":1,\"ok\":{},\"models\":{},\"code\":{},\"timed_out\":{},\"class\":\"{}\",\"relay\":\"{}\",\"detail\":\"{}\"}}",
            failure.is_none() && models > 0,
            models,
            outcome.code.unwrap_or(-1),
            outcome.timed_out,
            failure.map_or("ok", Failure::class),
            escape(relay),
            escape(detail)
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

/// One failure class, shared by the CLI text and the `--json` output.
///
/// The class is what scripts and the support bundle branch on: "region" means
/// the relay is wrong, "unpatched" means the local build is wrong, and the two
/// used to look identical in the logs users attached to bug reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    Timeout,
    Tls,
    Unpatched,
    Region,
    Quota,
    TooLarge,
    NotFound,
    Auth,
    Plans,
    Account,
    Verification,
    Http,
}

impl Failure {
    fn class(self) -> &'static str {
        match self {
            Failure::Timeout => "timeout",
            Failure::Tls => "tls",
            Failure::Unpatched => "unpatched",
            Failure::Region => "region",
            Failure::Quota => "quota",
            Failure::TooLarge => "message-size",
            Failure::NotFound => "not-found",
            Failure::Auth => "auth",
            Failure::Plans => "plans",
            Failure::Account => "account",
            Failure::Verification => "verification",
            Failure::Http => "http",
        }
    }

    fn message(self, code: i32) -> String {
        match self {
            Failure::Timeout => "agy did not answer within 90 seconds".to_owned(),
            Failure::Tls => "the client rejected a TLS certificate; check the system clock, an \
                 intercepting proxy or the certificate store — chai does not terminate TLS"
                .to_owned(),
            Failure::Unpatched => {
                "the client eligibility check failed; the agy build is not patched".to_owned()
            }
            Failure::Region => {
                "the server rejected the region; this relay cannot be used".to_owned()
            }
            Failure::Quota => "quota or AI credits exhausted; not a region failure".to_owned(),
            Failure::TooLarge => {
                "the request exceeded the server's message size limit; this is not a relay or \
                 region failure"
                    .to_owned()
            }
            Failure::NotFound => {
                "Google answered NOT_FOUND (code 404); a transient shard, cache or model miss, \
                 not a relay failure"
                    .to_owned()
            }
            Failure::Auth => "agy is not signed in; run it once interactively".to_owned(),
            Failure::Plans => {
                "the unified sign-in plans gate refused the account; this is a plan layer"
                    .to_owned()
            }
            Failure::Account => {
                "the account, billing, prepaid balance or organization policy refused the \
                 model (#3501 / SUBSCRIPTION_REQUIRED / 402 / paid billing / org policy); \
                 this is not a network failure"
                    .to_owned()
            }
            Failure::Verification => {
                "Google asks for account verification; no local patch or relay changes that"
                    .to_owned()
            }
            Failure::Http => format!("agy exited with code {code}"),
        }
    }
}

fn combined(outcome: &Outcome) -> String {
    format!("{}\n{}", outcome.stdout, outcome.stderr).to_ascii_lowercase()
}

/// Reads `The message size (N bytes) exceeds L MB limit` from a server answer.
fn parse_message_size(text: &str) -> Option<(u64, String)> {
    let start = text.find("message size (")?;
    let rest = &text[start + "message size (".len()..];
    let end = rest.find(" bytes)")?;
    let bytes: u64 = rest[..end].parse().ok()?;
    let rest = rest[end + " bytes)".len()..].trim_start();
    let rest = rest.strip_prefix("exceeds ")?;
    let mb_end = rest.find("mb limit")?;
    let limit = rest[..mb_end].trim().to_owned();
    if limit.is_empty() || !limit.chars().all(|ch| ch.is_ascii_digit() || ch == '.') {
        return None;
    }
    Some((bytes, limit))
}

fn failure_detail(failure: Failure, outcome: &Outcome) -> String {
    let code = outcome.code.unwrap_or(-1);
    if failure == Failure::TooLarge
        && let Some((bytes, limit)) = parse_message_size(&combined(outcome))
    {
        return format!(
            "the message is {bytes} bytes, over the server's {limit} MB limit; \
             start a new chat or trim the conversation"
        );
    }
    failure.message(code)
}

fn classify(outcome: &Outcome) -> Option<Failure> {
    let text = combined(outcome);
    if outcome.timed_out {
        return Some(Failure::Timeout);
    }
    if text.contains("request timed out waiting for a response")
        || text.contains("timed out waiting for a response from the server")
    {
        return Some(Failure::Timeout);
    }
    if text.contains("tls certificate error")
        || text.contains("tls: failed to verify certificate")
        || text.contains("x509: certificate")
    {
        return Some(Failure::Tls);
    }
    // A message-size 400 also carries FAILED_PRECONDITION, so it must be
    // checked before the region branch claims that word.
    if parse_message_size(&text).is_some() {
        return Some(Failure::TooLarge);
    }
    if text.contains("not_found (code 404)") || text.contains("requested model was not found") {
        return Some(Failure::NotFound);
    }
    if text.contains("402 payment required")
        || (text.contains("payment required") && text.contains("oauth2.googleapis.com"))
        || (text.contains("status=402") && text.contains("oauth2.googleapis.com"))
        || text.contains("valid license of this product")
        || text.contains("#3501")
        || text.contains("subscription_required")
        || text.contains("eligible paid billing account")
        || text.contains("disallowed by organization policy")
        || text.contains("requested model is not available for this account")
        || text.contains("model_not_available_for_account")
        || text.contains("prepaid")
    {
        return Some(Failure::Account);
    }
    if text.contains("verification_required") || text.contains("verification required") {
        return Some(Failure::Verification);
    }
    if text.contains("failure_kind=license_required")
        || text.contains("failure_kind=licenxe_required")
        || text.contains("license_required")
        || text.contains("licenxe_required")
        || text.contains("plans.go")
        || text.contains("loadcodeassist response has no paid tier")
        || text.contains("plans of the unified session: 0 listed")
    {
        return Some(Failure::Plans);
    }
    // The region answer is a 400 with FAILED_PRECONDITION, so it has to be
    // checked before the generic exit-code branch. Newer clients also wrap it
    // as "Your location is not eligible ... Detected location: RU", which must
    // beat the generic eligibility wording below.
    if text.contains("location is not supported")
        || text.contains("location is not eligible")
        || text.contains("detected location")
        || text.contains("not available in your location")
        || text.contains("failed_precondition")
        || text.contains("user location")
    {
        return Some(Failure::Region);
    }
    if text.contains("not eligible") || text.contains("eligibility check failed") {
        return Some(Failure::Unpatched);
    }
    if text.contains("resource_exhausted")
        || text.contains("429")
        || text.contains("quota")
        || text.contains("out of ai credits")
        || text.contains("ai credits balance")
        || text.contains("you've reached your")
        || text.contains("upgrade to a google ai plan")
    {
        return Some(Failure::Quota);
    }
    if text.contains("not logged")
        || text.contains("unauthenticated")
        || text.contains("unauthorized")
        || text.contains("401")
    {
        return Some(Failure::Auth);
    }
    if outcome.code.unwrap_or(1) != 0 {
        return Some(Failure::Http);
    }
    None
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
