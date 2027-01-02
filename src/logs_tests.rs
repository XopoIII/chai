use super::*;

fn temp_home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "chai-logs-{name}-{}-{}",
        std::process::id(),
        now_secs()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("parent");
    }
    std::fs::write(path, text).expect("fixture");
}

#[test]
fn macos_library_logs_and_gemini_language_server_logs_are_found() {
    let home = temp_home("mac");
    let library = home.join("Library/Logs/Antigravity/language_server.log");
    let gemini = home.join(".gemini/antigravity/log/language_server_2026.log");
    write(&library, "ok\n");
    write(&gemini, "ok\n");
    let paths = candidates_for(&home, None, "macos");
    assert!(paths.contains(&library));
    assert!(paths.contains(&gemini));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn windows_ide_logs_are_found_below_window_directories() {
    let home = temp_home("ide");
    let appdata = home.join("AppData/Roaming");
    let log = appdata.join(
        "Antigravity IDE/logs/20261217T110000/window1/exthost/google.google-antigravity/output.log",
    );
    write(&log, "User location is not supported for the API use\n");
    let paths = candidates_for(&home, Some(&appdata), "windows");
    assert!(paths.contains(&log));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_fresh_region_refusal_in_an_ide_log_is_classified_again() {
    let text = "E1217 11:00:00.000000 1 x.go:1] FAILED_PRECONDITION: \
                User location is not supported for the API use.\n";
    assert_eq!(verdict_in(text), Some(Verdict::LocationBlock));
}

#[test]
fn aicode_mendel_region_refusal_is_named_separately() {
    let text = "W1228 09:23:17.607452 253 aicode_fallback.go:117] AICode request for \
                fetch_config failed (failed to make AI Code FetchConfig request: \
                PERMISSION_DENIED (code 403): Your location is not eligible for this service \
                at this time. Detected location: RU.); falling back to CCPA\n";
    assert_eq!(verdict_in(text), Some(Verdict::AICodeRegion));
    assert_eq!(Verdict::AICodeRegion.class(), "aicode-location");
    assert!(Verdict::AICodeRegion.explains().contains("AICode/Mendel"));
}

fn set_modified(path: &Path, time: SystemTime) {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open log");
    let _ = file.set_times(std::fs::FileTimes::new().set_modified(time));
}

#[test]
fn acp_server_and_orca_logs_are_found() {
    let home = temp_home("orca");
    let acp = home.join(".gemini/antigravity-cli/log/acp-server-20261225_100000-42.log");
    let orca = home.join(".gemini/Orca/antigravity-agy-chat/antigravity-acp/log/acp-server-1.log");
    let session = home.join(".gemini/Orca/agy-sessions/chat-1/log/cli-20261225.log");
    write(&acp, "ok\n");
    write(&orca, "ok\n");
    write(&session, "ok\n");
    let paths = candidates_for(&home, None, "linux");
    assert!(paths.contains(&acp), "{paths:?}");
    assert!(paths.contains(&orca), "{paths:?}");
    assert!(paths.contains(&session), "{paths:?}");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_newer_tool_log_does_not_hide_a_fresh_acp_refusal() {
    let home = temp_home("parallel");
    let acp = home.join(".gemini/antigravity-cli/log/acp-server-20261225_100000-42.log");
    let usage = home.join(".gemini/antigravity-cli/log/cli-20261225_110000.log");
    write(
        &acp,
        "E1225 10:00:00 plans.go:1] failure_kind=license_required\n",
    );
    write(&usage, "I1225 11:00:00 healthy usage run\n");
    set_modified(
        &acp,
        SystemTime::now() - std::time::Duration::from_secs(120),
    );
    set_modified(
        &usage,
        SystemTime::now() - std::time::Duration::from_secs(10),
    );
    let report = scan(&[usage.clone(), acp.clone()]);
    assert_eq!(report.newest.as_ref().map(|file| &file.path), Some(&usage));
    assert_eq!(report.newest_verdict, Some(Verdict::PlansRefusal));
    assert_eq!(report.evidence.as_ref().map(|file| &file.path), Some(&acp));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_newest_file_wins_and_old_evidence_is_ignored() {
    let home = temp_home("newest");
    let old = home.join(".gemini/antigravity/log/cli-old.log");
    let new = home.join("Library/Logs/Antigravity/language_server.log");
    write(&old, "API Error: Reason:UNSUPPORTED_LOCATION\n");
    write(&new, "healthy session\n");
    let old_time = SystemTime::now() - std::time::Duration::from_secs(3600);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&old)
        .expect("old log");
    let _ = file.set_times(std::fs::FileTimes::new().set_modified(old_time));
    drop(file);
    let report = scan(&[old.clone(), new.clone()]);
    assert_eq!(report.newest.as_ref().map(|file| &file.path), Some(&new));
    assert_eq!(report.newest_verdict, None);
    assert!(!report.stale);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_stale_log_is_flagged_not_blamed() {
    let home = temp_home("stale");
    let path = home.join(".gemini/antigravity/log/cli.log");
    write(&path, "failure_kind=license_required\n");
    let report = scan_at(std::slice::from_ref(&path), now_secs() + STALE_SECS + 60);
    assert!(report.newest.is_some());
    assert!(report.stale);
    assert_eq!(report.newest_verdict, None);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn refusal_lines_keep_their_layer() {
    assert_eq!(
        verdict_in("I1212 plans.go:332] refusal=\"not eligible\"\n"),
        Some(Verdict::PlansRefusal)
    );
    assert_eq!(
        verdict_in("failure_kind=licenxe_required\n"),
        Some(Verdict::PlansRefusal)
    );
    assert_eq!(
        verdict_in("Eligibility check failed: not eligible for this feature\n"),
        Some(Verdict::Unpatched)
    );
    assert_eq!(
        verdict_in("[auth-login] status=402 Payment Required (oauth2.googleapis.com)\n"),
        Some(Verdict::Token402)
    );
    // A source line number in a network timeout line is not an HTTP 402.
    assert_eq!(
        verdict_in(
            "W1215 browser.go:402] token refresh failed: Post \
             \"https://oauth2.googleapis.com/token\": net/http: TLS handshake timeout\n"
        ),
        Some(Verdict::NetworkTimeout)
    );
    assert_eq!(
        verdict_in("You do not have a valid license of this product (#3501)\n"),
        Some(Verdict::AccountLicense)
    );
    assert_eq!(
        verdict_in(
            "The requested model requires an eligible paid billing account in a supported \
             region; your project does not have access to it.\n"
        ),
        Some(Verdict::AccountLicense)
    );
    assert_eq!(
        verdict_in(
            "The requested model is disallowed by organization policy \
             (constraints/vertexai.allowedModels); your project does not have access to it.\n"
        ),
        Some(Verdict::AccountLicense)
    );
    assert_eq!(
        verdict_in("API Error: {Reason:UNSUPPORTED_LOCATION}\n"),
        Some(Verdict::LocationBlock)
    );
    assert_eq!(
        verdict_in("redirected to https://flow.google.com/unsupported-country\n"),
        Some(Verdict::LocationBlock)
    );
    assert_eq!(
        verdict_in("Eligibility check failed: verification_required\n"),
        Some(Verdict::Verification)
    );
    assert_eq!(
        verdict_in("Eligibility check failed: your current account is not eligible\n"),
        Some(Verdict::Unpatched)
    );
    assert_eq!(
        verdict_in(
            "E1212 plans.go:1] PERMISSION_DENIED (code 403): Your location is not eligible \
             for this service at this time. Detected location: RU.\n"
        ),
        Some(Verdict::LocationBlock)
    );
}

#[test]
fn transient_api_timeouts_and_missing_plan_model_are_named() {
    let timeout = "E0102 18:41:06.715036 501 errorreport.go:271] Post \
                   \"https://daily-cloudcode-pa.googleapis.com/v1internal:loadCodeAssist\": \
                   net/http: TLS handshake timeout\n";
    assert_eq!(verdict_in(timeout), Some(Verdict::NetworkTimeout));
    assert_eq!(Verdict::NetworkTimeout.class(), "network-timeout");
    assert!(Verdict::NetworkTimeout.explains().contains("relay"));

    let deadline = "W0102 18:41:06.416247 505 cache.go:326] Cache(fetchAdminControls): \
                    Singleflight refresh failed: failed to get load code assist response: \
                    context deadline exceeded\n";
    assert_eq!(verdict_in(deadline), Some(Verdict::NetworkTimeout));

    let plan = "E0102 18:41:54.780499 1088 errorreport.go:271] failed to construct executor: \
                plan model not specified; you must specify a valid model\n";
    assert_eq!(verdict_in(plan), Some(Verdict::ModelCatalog));
    assert_eq!(Verdict::ModelCatalog.class(), "model-catalog");
    assert!(Verdict::ModelCatalog.explains().contains("chai check"));
}

#[test]
fn telemetry_timeouts_do_not_mask_a_healthy_session() {
    let telemetry = "E0102 18:42:36.514260 66 client.go:155] Post \
                     \"https://play.googleapis.com/log\": net/http: TLS handshake timeout\n";
    assert_eq!(verdict_in(telemetry), None);
    let combined = format!(
        "{telemetry}I0102 18:42:49.475555 1313 http_helpers.go:974] URL: \
         https://daily-cloudcode-pa.googleapis.com/v1internal:loadCodeAssist\n"
    );
    assert_eq!(verdict_in(&combined), None);
}

#[test]
fn cli_1_6_3_model_and_tls_lines_are_classified() {
    assert_eq!(
        verdict_in(
            "The requested model is not available for this account. \
             Please select a different model.\n"
        ),
        Some(Verdict::AccountLicense)
    );
    assert_eq!(
        verdict_in("reason=WORKSPACE_MODEL_NOT_AVAILABLE_FOR_ACCOUNT\n"),
        Some(Verdict::AccountLicense)
    );
    assert_eq!(
        verdict_in(
            "Unable to establish a secure connection due to a TLS certificate error. \
             Check your network proxy or system certificate settings.\n"
        ),
        Some(Verdict::TlsError)
    );
    assert_eq!(
        verdict_in(
            "tls: failed to verify certificate: x509: certificate signed by unknown authority\n"
        ),
        Some(Verdict::TlsError)
    );
}

#[test]
fn cli_1_6_4_prepaid_balance_is_account_layer() {
    assert_eq!(
        verdict_in(
            "Your organization's prepaid balance is insufficient. Contact your administrator \
             to add funds.\n"
        ),
        Some(Verdict::AccountLicense)
    );
    assert_eq!(
        verdict_in("Organization prepaid wallet is empty\n"),
        Some(Verdict::AccountLicense)
    );
}

#[test]
fn cli_1_6_6_location_message_is_a_location_block() {
    assert_eq!(
        verdict_in("This feature is not available in your location.\n"),
        Some(Verdict::LocationBlock)
    );
    assert_eq!(
        verdict_in(
            "E1230 09:15:02.000000 1 model.go:42] API error: \
             This feature is not available in your location.\n"
        ),
        Some(Verdict::LocationBlock)
    );
}

#[test]
fn a_missing_plan_or_paid_tier_is_an_account_layer() {
    assert_eq!(
        verdict_in("LoadCodeAssist response has no paid tier\n"),
        Some(Verdict::NoSubscription)
    );
    assert_eq!(
        verdict_in(
            "I1219 plan: plans of the unified session: 0 listed; \
             lookup (err=<nil>, refusal=\"\", shown=false)\n"
        ),
        Some(Verdict::NoSubscription)
    );
    assert_eq!(
        verdict_in(
            "plans of the unified session: 0 listed; workspace: true \
             (err=<nil>, refusal=\"\", shown=false)\n"
        ),
        None
    );
}

#[test]
fn a_later_token_402_does_not_hide_a_location_block() {
    let text = "E1215 10:00:00.000000 1 x.go:1] FAILED_PRECONDITION: \
                User location is not supported\n\
                E1215 10:00:01.000000 1 x.go:2] Post \
                \"https://oauth2.googleapis.com/token\": Payment Required\n";
    assert_eq!(verdict_in(text), Some(Verdict::LocationBlock));
}

#[test]
fn a_go_token_log_without_status_digits_is_token_402() {
    let line = "E1215 10:00:01.000000 1 x.go:2] Post \
                \"https://oauth2.googleapis.com/token\": Payment Required\n";
    assert_eq!(verdict_in(line), Some(Verdict::Token402));
}

#[test]
fn a_verification_log_carries_its_error_id() {
    let home = temp_home("verify-id");
    let path = home.join("Library/Logs/Antigravity/language_server.log");
    write(
        &path,
        "Eligibility check failed: verification_required\nError ID: c4b9e988-f583-4fd7-bb00-3e1c85bb1a67-1\n",
    );
    let report = scan(&[path]);
    assert_eq!(report.newest_verdict, Some(Verdict::Verification));
    assert_eq!(
        report.error_id.as_deref(),
        Some("c4b9e988-f583-4fd7-bb00-3e1c85bb1a67-1")
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn same_file_spelled_twice_is_listed_once() {
    let home = temp_home("dedupe");
    let path = home.join("Library/Logs/Antigravity/language_server.log");
    write(&path, "ok\n");
    let report = scan(&[path.clone(), path.clone()]);
    assert_eq!(report.count, 1);
    let _ = std::fs::remove_dir_all(&home);
}

fn append(path: &Path, text: &str) {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("append");
    file.write_all(text.as_bytes()).expect("write");
}

#[test]
fn monitor_reports_only_a_new_location_refusal() {
    let home = temp_home("monitor");
    let path = home.join(".gemini/antigravity-cli/log/cli-2026.log");
    write(&path, "E1216 13:42:40 old User location is not supported\n");
    let paths = std::slice::from_ref(&path);
    let mut monitor = Monitor::new();
    assert_eq!(monitor.poll(paths), None);
    append(&path, "I1216 13:43:00 healthy session\n");
    assert_eq!(monitor.poll(paths), None);
    append(
        &path,
        "E1216 13:55:35 User location is not supported for the API use.\n",
    );
    assert_eq!(monitor.poll(paths), Some(path.clone()));
    assert_eq!(monitor.poll(paths), None);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn monitor_reports_a_new_aicode_region_refusal() {
    let home = temp_home("monitor-aicode");
    let path = home.join(".gemini/antigravity-cli/log/cli-2026.log");
    write(&path, "I1228 13:42:40 healthy session\n");
    let paths = std::slice::from_ref(&path);
    let mut monitor = Monitor::new();
    assert_eq!(monitor.poll(paths), None);
    append(
        &path,
        "W1228 13:43:00 aicode_fallback.go:117] AICode request for fetch_config failed: \
         PERMISSION_DENIED (code 403): Your location is not eligible ... Detected location: RU.\n",
    );
    assert_eq!(monitor.poll(paths), Some(path.clone()));
    assert_eq!(monitor.poll(paths), None);
    let _ = std::fs::remove_dir_all(&home);
}
