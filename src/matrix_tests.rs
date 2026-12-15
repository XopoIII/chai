use super::*;

#[test]
fn a_smart_group_is_measured_on_the_provider_relay() {
    let smart = std::collections::BTreeMap::from([(
        "Gemini".to_owned(),
        vec![Ipv4Addr::new(45, 91, 138, 24)],
    )]);
    let relays = [Ipv4Addr::new(45, 131, 64, 204)];
    let targets = assess_targets(&smart, &relays);

    let gemini: Vec<&Target> = targets
        .iter()
        .filter(|target| target.domain == "gemini.google.com")
        .collect();
    assert_eq!(gemini.len(), 1);
    assert!(gemini[0].smart);
    assert_eq!(gemini[0].relay, Ipv4Addr::new(45, 91, 138, 24));

    let accounts: Vec<&Target> = targets
        .iter()
        .filter(|target| target.domain == "accounts.google.com")
        .collect();
    assert_eq!(accounts.len(), 1);
    assert!(!accounts[0].smart);
    assert_eq!(accounts[0].relay, Ipv4Addr::new(45, 131, 64, 204));
}

#[test]
fn a_smart_dns_row_is_marked_in_the_output() {
    let check = RelayCheck {
        ip: "45.91.138.24".to_owned(),
        code: 302,
        latency_ms: 10,
        ok: true,
        throttled: false,
        unsupported: false,
        refusal: egress::Refusal::None,
        error: None,
    };
    let row = Row {
        domain: "accounts.google.com".to_owned(),
        relay: Ipv4Addr::new(45, 91, 138, 24),
        smart: true,
        cells: vec![(Variant::Http1, check)],
    };
    assert_eq!(row.origin(), "45.91.138.24 · smart dns");
}

#[test]
fn a_row_reports_the_worst_cell() {
    let check = |ok: bool| RelayCheck {
        ip: "45.131.64.204".to_owned(),
        code: if ok { 200 } else { 0 },
        latency_ms: 10,
        ok,
        throttled: false,
        unsupported: false,
        refusal: egress::Refusal::None,
        error: (!ok).then(|| "refused".to_owned()),
    };
    let row = Row {
        domain: "chatgpt.com".to_owned(),
        relay: Ipv4Addr::new(45, 131, 64, 204),
        smart: false,
        cells: vec![
            (Variant::Http1, check(true)),
            (Variant::Tls12, check(true)),
            (Variant::Tls13, check(false)),
        ],
    };
    assert_eq!(row.verdict(), Verdict::Failed);
    assert_eq!(row.reason(), Some("refused"));
}

#[test]
fn a_locally_unsupported_protocol_does_not_fail_the_row() {
    let check = |ok: bool, unsupported: bool| RelayCheck {
        ip: "45.131.64.204".to_owned(),
        code: if ok { 200 } else { 0 },
        latency_ms: 10,
        ok,
        throttled: false,
        unsupported,
        refusal: egress::Refusal::None,
        error: (!ok).then(|| "refused".to_owned()),
    };
    let row = Row {
        domain: "gemini.google.com".to_owned(),
        relay: Ipv4Addr::new(45, 131, 64, 204),
        smart: false,
        cells: vec![
            (Variant::Http1, check(true, false)),
            (Variant::Tls12, check(true, false)),
            (Variant::Tls13, check(false, true)),
        ],
    };
    assert_eq!(row.verdict(), Verdict::Ok);
}

#[test]
fn a_captcha_on_a_pinned_protocol_is_a_challenge_not_a_failure() {
    let check = |refusal: egress::Refusal, code: u16| RelayCheck {
        ip: "45.91.138.24".to_owned(),
        code,
        latency_ms: 10,
        ok: refusal == egress::Refusal::None,
        throttled: false,
        unsupported: false,
        refusal,
        error: (refusal == egress::Refusal::Captcha).then(|| "captcha redirect".to_owned()),
    };
    let row = Row {
        domain: "gemini.google.com".to_owned(),
        relay: Ipv4Addr::new(45, 91, 138, 24),
        smart: true,
        cells: vec![
            (Variant::Http1, check(egress::Refusal::Captcha, 302)),
            (Variant::Tls12, check(egress::Refusal::Captcha, 302)),
            (
                Variant::Tls13,
                RelayCheck {
                    ip: "45.91.138.24".to_owned(),
                    code: 0,
                    latency_ms: 0,
                    ok: false,
                    throttled: false,
                    unsupported: true,
                    refusal: egress::Refusal::None,
                    error: Some("TLS 1.3 refused".to_owned()),
                },
            ),
        ],
    };
    assert_eq!(row.verdict(), Verdict::Challenged);
    assert_eq!(row.reason(), Some("captcha redirect"));
}

#[test]
fn a_challenge_does_not_hide_a_working_protocol() {
    let check = |captcha: bool, ok: bool| RelayCheck {
        ip: "45.91.138.24".to_owned(),
        code: if ok { 200 } else { 302 },
        latency_ms: 10,
        ok,
        throttled: false,
        unsupported: false,
        refusal: if captcha {
            egress::Refusal::Captcha
        } else {
            egress::Refusal::None
        },
        error: captcha.then(|| "captcha redirect".to_owned()),
    };
    let row = Row {
        domain: "gemini.google.com".to_owned(),
        relay: Ipv4Addr::new(45, 91, 138, 24),
        smart: true,
        cells: vec![
            (Variant::Http1, check(true, false)),
            (Variant::Tls12, check(false, true)),
        ],
    };
    assert_eq!(row.verdict(), Verdict::Ok);
}
