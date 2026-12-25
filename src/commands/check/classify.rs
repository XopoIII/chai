//! Failure classes for `chai check`, shared by the CLI text and `--json`.

use super::Outcome;

/// One failure class, shared by the CLI text and the `--json` output.
///
/// The class is what scripts and the support bundle branch on: "region" means
/// the relay is wrong, "unpatched" means the local build is wrong, and the two
/// used to look identical in the logs users attached to bug reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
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
    pub(super) fn class(self) -> &'static str {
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
            Failure::Verification => "Google asks for account verification; complete it in the \
                 browser with the same account and retry - no local patch or relay changes that"
                .to_owned(),
            Failure::Http => format!("agy exited with code {code}"),
        }
    }
}

fn combined(outcome: &Outcome) -> String {
    format!("{}\n{}", outcome.stdout, outcome.stderr).to_ascii_lowercase()
}

/// Reads `The message size (N bytes) exceeds L MB limit` from a server answer.
pub(super) fn parse_message_size(text: &str) -> Option<(u64, String)> {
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

pub(super) fn failure_detail(failure: Failure, outcome: &Outcome) -> String {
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

pub(super) fn classify(outcome: &Outcome) -> Option<Failure> {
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

/// Reads the `Error ID: ...` token a verification refusal prints beside the
/// message.
pub(super) fn verification_error_id(outcome: &Outcome) -> Option<String> {
    crate::checks::error_id_in(&outcome.stdout)
        .or_else(|| crate::checks::error_id_in(&outcome.stderr))
}
