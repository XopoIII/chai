use super::*;

fn outcome(code: Option<i32>, text: &str, timed_out: bool) -> Outcome {
    Outcome {
        code,
        stdout: text.to_owned(),
        stderr: String::new(),
        timed_out,
    }
}

#[test]
fn a_region_answer_is_not_reported_as_a_quota_issue() {
    // The real answer is `400 FAILED_PRECONDITION`, which also mentions the
    // location; the class must be region so the relay is set aside.
    let text = "{\"error\":{\"code\":400,\"message\":\"User location is not supported \
                for the API use.\",\"status\":\"FAILED_PRECONDITION\"}}";
    assert_eq!(
        classify(&outcome(Some(1), text, false)),
        Some(Failure::Region)
    );
}

#[test]
fn an_eligibility_answer_points_at_the_build() {
    let text = "Your current account is not eligible for Antigravity";
    assert_eq!(
        classify(&outcome(Some(1), text, false)),
        Some(Failure::Unpatched)
    );
}

#[test]
fn a_location_not_eligible_answer_is_a_region_failure() {
    let text = "PERMISSION_DENIED (code 403): Your location is not eligible for this \
                service at this time. Detected location: RU.";
    assert_eq!(
        classify(&outcome(Some(1), text, false)),
        Some(Failure::Region)
    );
    let cli_1_6_6 = "Error: This feature is not available in your location.";
    assert_eq!(
        classify(&outcome(Some(1), cli_1_6_6, false)),
        Some(Failure::Region)
    );
}

#[test]
fn account_and_plan_refusals_are_not_unpatched_or_http() {
    let license = "Error: You do not have a valid license of this product (#3501)";
    assert_eq!(
        classify(&outcome(Some(1), license, false)),
        Some(Failure::Account)
    );
    let token = "status=402 Payment Required (oauth2.googleapis.com)";
    assert_eq!(
        classify(&outcome(Some(1), token, false)),
        Some(Failure::Account)
    );
    let go_token = "Post \"https://oauth2.googleapis.com/token\": Payment Required";
    assert_eq!(
        classify(&outcome(Some(1), go_token, false)),
        Some(Failure::Account)
    );
    let plans = "failure_kind=license_required plans.go refusal=\"not eligible\"";
    assert_eq!(
        classify(&outcome(Some(1), plans, false)),
        Some(Failure::Plans)
    );
    let verify = "Eligibility check failed: verification required";
    assert_eq!(
        classify(&outcome(Some(1), verify, false)),
        Some(Failure::Verification)
    );
}

#[test]
fn paid_billing_and_org_policy_are_account_failures() {
    let billing = "FAILED_PRECONDITION (code 400): The requested model requires an \
                    eligible paid billing account in a supported region; your project \
                    does not have access to it.";
    assert_eq!(
        classify(&outcome(Some(1), billing, false)),
        Some(Failure::Account)
    );
    let org = "The requested model is disallowed by organization policy \
               (constraints/vertexai.allowedModels); your project does not have access to it.";
    assert_eq!(
        classify(&outcome(Some(1), org, false)),
        Some(Failure::Account)
    );
}

#[test]
fn cli_1_6_3_model_timeout_and_tls_messages_are_classified() {
    let model = "The requested model is not available for this account. \
                 Please select a different model.";
    assert_eq!(
        classify(&outcome(Some(1), model, false)),
        Some(Failure::Account)
    );
    assert_eq!(
        classify(&outcome(
            Some(1),
            "reason=MODEL_NOT_AVAILABLE_FOR_ACCOUNT",
            false
        )),
        Some(Failure::Account)
    );
    let workspace = "WORKSPACE_MODEL_NOT_AVAILABLE_FOR_ACCOUNT";
    assert_eq!(
        classify(&outcome(Some(1), workspace, false)),
        Some(Failure::Account)
    );
    let timeout = "The request timed out waiting for a response from the server. Please try again.";
    assert_eq!(
        classify(&outcome(Some(1), timeout, false)),
        Some(Failure::Timeout)
    );
    let tls = "Unable to establish a secure connection due to a TLS certificate error. \
               Check your network proxy or system certificate settings.";
    assert_eq!(classify(&outcome(Some(1), tls, false)), Some(Failure::Tls));
    let missing = "The requested model was not found, or your project does not have access to it.";
    assert_eq!(
        classify(&outcome(Some(1), missing, false)),
        Some(Failure::NotFound)
    );
}

#[test]
fn cli_1_6_4_quota_credit_and_prepaid_messages_are_classified() {
    for quota in [
        "Your AI credits balance is too low to continue.",
        "You've reached your quota limit. Resets in 3 hours.",
        "You've reached your Google AI Pro daily limit. Resets in 3 hours.",
        "Upgrade to a Google AI plan for higher usage limits.",
        "Quota limit reached",
    ] {
        assert_eq!(
            classify(&outcome(Some(1), quota, false)),
            Some(Failure::Quota),
            "{quota}"
        );
    }
    for message in [
        "Your organization's prepaid balance is insufficient. Contact your administrator \
         to add funds.",
        "Organization prepaid wallet is empty",
    ] {
        assert_eq!(
            classify(&outcome(Some(1), message, false)),
            Some(Failure::Account),
            "{message}"
        );
    }
}

#[test]
fn a_429_is_a_quota_failure() {
    let text = "RESOURCE_EXHAUSTED: quota exceeded";
    assert_eq!(
        classify(&outcome(Some(1), text, false)),
        Some(Failure::Quota)
    );
}

#[test]
fn out_of_ai_credits_is_a_quota_failure() {
    // CLI 1.6.1 recovery menu wording; it does not contain the word quota.
    let text = "Out of AI credits - Upgrade to keep going";
    assert_eq!(
        classify(&outcome(Some(1), text, false)),
        Some(Failure::Quota)
    );
}

#[test]
fn a_silent_run_is_a_timeout() {
    assert_eq!(classify(&outcome(None, "", true)), Some(Failure::Timeout));
}

#[test]
fn only_a_region_rejection_is_retried_and_only_once() {
    assert!(should_retry(Some(Failure::Region), 1, 2, true));
    assert!(!should_retry(Some(Failure::Region), 2, 2, true));
    assert!(!should_retry(Some(Failure::Region), 1, 0, true));
    assert!(!should_retry(Some(Failure::Region), 1, 2, false));
    assert!(!should_retry(Some(Failure::Quota), 1, 2, true));
    assert!(!should_retry(None, 1, 2, true));
}

#[test]
fn a_clean_run_has_no_failure() {
    assert_eq!(classify(&outcome(Some(0), "gemini-3\tpro", false)), None);
}

#[test]
fn a_message_size_400_is_not_a_region_or_quota_failure() {
    let text = "FAILED_PRECONDITION (code 400): The message size (37529697 bytes) \
                exceeds 31.457MB limit.";
    let outcome = outcome(Some(1), text, false);
    assert_eq!(classify(&outcome), Some(Failure::TooLarge));
    let detail = failure_detail(Failure::TooLarge, &outcome);
    assert!(detail.contains("37529697"), "{detail}");
    assert!(detail.contains("31.457 MB"), "{detail}");
    assert_eq!(
        parse_message_size("the message size (123 bytes) exceeds"),
        None
    );
}

#[test]
fn a_google_not_found_is_distinct_from_a_relay_failure() {
    let text = "agent executor error: NOT_FOUND (code 404): Requested entity was not found.";
    assert_eq!(
        classify(&outcome(Some(1), text, false)),
        Some(Failure::NotFound)
    );
    assert_eq!(
        classify(&outcome(
            Some(1),
            "proxyconnect tcp: HTTP 404 Not Found",
            false
        )),
        Some(Failure::Http)
    );
}

#[test]
fn a_missing_plan_or_paid_tier_is_a_plans_failure() {
    assert_eq!(
        classify(&outcome(
            Some(1),
            "LoadCodeAssist response has no paid tier",
            false
        )),
        Some(Failure::Plans)
    );
    assert_eq!(
        classify(&outcome(
            Some(1),
            "plans of the unified session: 0 listed; (err=<nil>, refusal=\"\", shown=false)",
            false
        )),
        Some(Failure::Plans)
    );
}

#[test]
fn verification_failure_names_the_browser_step_and_keeps_the_error_id() {
    let text = "⚠ Verification Required\nError ID: c4b9e988-f583-4fd7-bb00-3e1c85bb1a67-1";
    let failed = outcome(Some(1), text, false);
    assert_eq!(classify(&failed), Some(Failure::Verification));
    assert_eq!(
        verification_error_id(&failed).as_deref(),
        Some("c4b9e988-f583-4fd7-bb00-3e1c85bb1a67-1")
    );
    let detail = failure_detail(Failure::Verification, &failed);
    assert!(detail.contains("browser"), "{detail}");
    assert!(
        detail.contains("no local patch or relay changes"),
        "{detail}"
    );
    assert_eq!(
        verification_error_id(&outcome(Some(1), "no id here", false)),
        None
    );
    let malformed = outcome(Some(1), "Error ID: not one token", false);
    assert_eq!(verification_error_id(&malformed), None);
}

#[test]
fn every_class_has_a_stable_name() {
    let classes: Vec<&str> = [
        Failure::Timeout,
        Failure::Tls,
        Failure::Unpatched,
        Failure::Region,
        Failure::Quota,
        Failure::TooLarge,
        Failure::NotFound,
        Failure::Auth,
        Failure::Plans,
        Failure::Account,
        Failure::Verification,
        Failure::Http,
    ]
    .into_iter()
    .map(Failure::class)
    .collect();
    assert_eq!(
        classes,
        vec![
            "timeout",
            "tls",
            "unpatched",
            "region",
            "quota",
            "message-size",
            "not-found",
            "auth",
            "plans",
            "account",
            "verification",
            "http"
        ]
    );
}
