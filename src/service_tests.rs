use super::*;

#[test]
fn unit_text_names_the_binary() {
    let text = unit_text(Path::new("/opt/chai"));
    assert!(text.contains("/opt/chai"));
    assert!(text.contains("service"));
}

#[test]
fn bootout_wait_polls_until_the_job_is_gone_or_the_budget_ends() {
    let budget = Duration::from_millis(500);
    let poll = Duration::from_millis(100);
    let mut queries = 0;
    let mut slept = Duration::ZERO;
    let gone = macos::wait_for_launchd_unload(
        || {
            queries += 1;
            queries < 3
        },
        |duration| slept += duration,
        budget,
        poll,
    );
    assert!(gone);
    assert_eq!(queries, 3);
    assert_eq!(slept, poll * 2);

    let mut queries = 0;
    let mut slept = Duration::ZERO;
    let gone = macos::wait_for_launchd_unload(
        || {
            queries += 1;
            true
        },
        |duration| slept += duration,
        budget,
        poll,
    );
    assert!(!gone);
    assert_eq!(queries, 6);
    assert_eq!(slept, budget);
    assert!(macos::UNLOAD_BUDGET >= Duration::from_secs(10));
    assert!(macos::UNLOAD_POLL < macos::UNLOAD_BUDGET);
}
