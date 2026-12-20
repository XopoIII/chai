use super::*;

#[test]
fn a_failed_connection_asks_for_one_switch_per_pause() {
    let proxy = Proxy::start(Pins::new()).unwrap();
    let mut failures = 0;
    let mut switched = None;
    assert!(!switch_due(Some(&proxy), &mut failures, &mut switched));
    proxy.record_failure("45.131.64.204");
    assert!(switch_due(Some(&proxy), &mut failures, &mut switched));
    proxy.record_failure("45.131.64.204");
    assert!(!switch_due(Some(&proxy), &mut failures, &mut switched));
}

#[test]
fn without_a_proxy_there_is_nothing_to_switch() {
    let mut failures = 0;
    let mut switched = None;
    assert!(!switch_due(None, &mut failures, &mut switched));
}

#[test]
fn a_broken_surface_rebuilds_at_most_once_per_pause() {
    let mut last = None;
    assert!(!watch_due(false, false, &mut last));
    assert!(watch_due(true, false, &mut last));
    assert!(!watch_due(true, false, &mut last));
}

#[test]
fn a_down_uplink_also_rate_limits_the_retry() {
    let mut last = None;
    assert!(watch_due(true, true, &mut last));
    assert!(!watch_due(true, true, &mut last));
}
