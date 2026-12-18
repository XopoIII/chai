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
fn every_class_has_a_stable_name() {
    let classes: Vec<&str> = [
        Failure::Timeout,
        Failure::Unpatched,
        Failure::Region,
        Failure::Quota,
        Failure::Auth,
        Failure::Http,
    ]
    .into_iter()
    .map(Failure::class)
    .collect();
    assert_eq!(
        classes,
        vec!["timeout", "unpatched", "region", "quota", "auth", "http"]
    );
}
