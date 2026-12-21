use super::*;
use std::time::Instant;

#[test]
fn finds_header_boundary() {
    let raw = b"CONNECT x:443 HTTP/1.1\r\nHost: x\r\n\r\nrest";
    let end = find_headers_end(raw).unwrap();
    assert_eq!(&raw[end..], b"rest");
    assert_eq!(&raw[..end - 4], b"CONNECT x:443 HTTP/1.1\r\nHost: x");
}

#[test]
fn parses_host_and_port() {
    assert_eq!(
        split_host_port("example.com:443"),
        Some(("example.com".to_owned(), 443))
    );
    assert_eq!(
        split_host_port("[::1]:8443"),
        Some(("::1".to_owned(), 8443))
    );
    assert_eq!(split_host_port("nope"), None);
}

#[test]
fn reads_the_connect_target() {
    let head = "CONNECT daily-cloudcode-pa.googleapis.com:443 HTTP/1.1\r\nHost: x\r\n\r\n";
    assert_eq!(
        connect_target(head),
        Some(("daily-cloudcode-pa.googleapis.com".to_owned(), 443))
    );
    assert_eq!(connect_target("GET / HTTP/1.1\r\n\r\n"), None);
}

#[test]
fn only_complete_tls_records_are_replayable() {
    let mut hello = vec![0x16, 0x03, 0x01, 0x00, 0x05];
    hello.extend_from_slice(&[1, 2, 3, 4, 5]);
    assert!(is_complete_tls(&hello));
    assert!(!is_complete_tls(&hello[..7]));
    assert!(!is_complete_tls(b"GET / HTTP/1.1\r\n\r\n"));
}

#[test]
fn an_unknown_host_passes_direct_but_a_blocked_entry_is_refused_in_fail_closed() {
    assert_eq!(
        targets("example.com", &Pins::new(), &Health::default(), true),
        vec![Target::Direct]
    );
    let mut pins = Pins::new();
    pins.insert("blocked.example".to_owned(), Vec::new());
    assert_eq!(
        targets("blocked.example", &pins, &Health::default(), true),
        Vec::<Target>::new()
    );
    assert_eq!(
        targets("blocked.example", &pins, &Health::default(), false),
        vec![Target::Direct]
    );
}

#[test]
fn fail_closed_returns_a_502_without_dialling_the_target() {
    let health = Health::default();
    let mut last = None;
    assert!(open_retry(&[], "example.com", 443, &health, &mut last).is_none());
    assert_eq!(health.epoch(), 0, "nothing was dialled or recorded");
}

#[test]
fn failed_relays_are_tried_last() {
    let health = Health::default();
    health.failed("1.1.1.1");
    let mut pins = Pins::new();
    pins.insert(
        "example.com".to_owned(),
        vec!["1.1.1.1".to_owned(), "2.2.2.2".to_owned()],
    );
    let targets = targets("example.com", &pins, &health, false);
    assert_eq!(
        targets,
        vec![
            Target::Relay("2.2.2.2".to_owned()),
            Target::Relay("1.1.1.1".to_owned())
        ]
    );
}

#[test]
fn the_connect_grace_runs_before_the_502() {
    let health = Health::default();
    let targets = vec![Target::Relay("127.0.0.1".to_owned())];
    let started = Instant::now();
    // Windows takes seconds to refuse a filtered low port, so the test
    // checks the wait and the recorded failure, not the retry count.
    let mut last = None;
    assert!(open_retry(&targets, "example.com", 1, &health, &mut last).is_none());
    assert!(started.elapsed() >= CONNECT_GRACE);
    assert!(health.epoch() >= 1, "the failed dial is recorded");
    assert!(last.unwrap_or_default().contains("failed"));
}

#[test]
fn a_silent_relay_is_skipped_for_the_next_one() {
    use std::net::TcpListener;
    use std::sync::Arc;

    // Two relays on the same port: the IPv6 loopback accepts and stays
    // silent, the other answers the hello. The tunnel must replay it.
    let good = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = good.local_addr().unwrap().port();
    let silent = TcpListener::bind(("::1", port)).unwrap();

    let quiet = thread::spawn(move || {
        if let Ok((mut stream, _)) = silent.accept() {
            let mut chunk = [0u8; 256];
            let _ = stream.read(&mut chunk);
            thread::sleep(Duration::from_millis(500));
        }
    });
    let answer = thread::spawn(move || {
        if let Ok((mut stream, _)) = good.accept() {
            let mut chunk = [0u8; 256];
            let _ = stream.read(&mut chunk);
            let _ = stream.write_all(b"ok");
        }
    });

    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let server_port = server.local_addr().unwrap().port();
    let mut hello = vec![0x16, 0x03, 0x01, 0x00, 0x05];
    hello.extend_from_slice(&[1, 2, 3, 4, 5]);
    let client = thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", server_port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut request = format!("CONNECT example.com:{port} HTTP/1.1\r\n\r\n").into_bytes();
        request.extend_from_slice(&hello);
        stream.write_all(&request).unwrap();
        let mut reply = Vec::new();
        let mut chunk = [0u8; 256];
        while let Ok(read) = stream.read(&mut chunk) {
            if read == 0 {
                break;
            }
            reply.extend_from_slice(&chunk[..read]);
        }
        reply
    });

    let health = Arc::new(Health::default());
    let mut pins = Pins::new();
    pins.insert(
        "example.com".to_owned(),
        vec!["::1".to_owned(), "127.0.0.1".to_owned()],
    );
    let (accepted, _) = server.accept().unwrap();
    handle(accepted, &pins, &health, None, false, None).unwrap();

    let reply = client.join().unwrap();
    let text = String::from_utf8_lossy(&reply);
    assert!(text.starts_with("HTTP/1.1 200 Connection established"));
    assert!(text.ends_with("ok"));
    assert_eq!(health.epoch(), 0, "a slow candidate is not a hard failure");
    assert_eq!(
        health.order(vec!["::1".to_owned(), "127.0.0.1".to_owned()]),
        vec!["127.0.0.1".to_owned(), "::1".to_owned()]
    );
    let _ = quiet.join();
    let _ = answer.join();
}

#[test]
fn a_dead_path_answers_with_the_reason_in_the_body() {
    let relay_only = vec![Target::Relay("45.91.138.24".to_owned())];
    let answer = gateway::timeout_body(&relay_only, "example.com", None);
    assert!(answer.starts_with("HTTP/1.1 502 Bad Gateway"));
    assert!(answer.contains("Content-Length:"));
    assert!(answer.contains("`chai check`"));
    assert!(answer.contains("example.com"));

    let direct = vec![Target::Direct];
    let answer = gateway::timeout_body(&direct, "example.com", None);
    assert!(answer.contains("no relay is configured"));
}

/// Serves one CONNECT and returns what the client read back.
fn one_connect(head: &str, token: Option<&str>) -> String {
    use std::io::{Read, Write as _};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
    let port = listener.local_addr().expect("address").port();
    let request = head.to_owned();
    let client = thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        stream.write_all(request.as_bytes()).expect("write");
        let mut reply = String::new();
        let _ = stream.read_to_string(&mut reply);
        reply
    });
    let (accepted, _) = listener.accept().expect("accepted");
    let token = token.map(str::to_owned);
    handle(
        accepted,
        &Pins::new(),
        &Health::default(),
        token.as_deref(),
        false,
        None,
    )
    .expect("handled");
    client.join().expect("client")
}

#[test]
fn a_peer_without_the_token_is_challenged() {
    let reply = one_connect(
        "CONNECT example.com:443 HTTP/1.1\r\n\r\n",
        Some("0123456789abcdef0123456789abcdef"),
    );
    assert!(reply.starts_with("HTTP/1.1 407 Proxy Authentication Required"));
    assert!(reply.contains("Proxy-Authenticate: Basic"));
}

#[test]
fn a_peer_with_the_token_reaches_the_routing_table() {
    // base64("chai:0123456789abcdef0123456789abcdef")
    let credentials = "Y2hhaTowMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1Njc4OWFiY2RlZg==";
    let request = format!(
        "CONNECT example.invalid:443 HTTP/1.1\r\nProxy-Authorization: Basic {credentials}\r\n\r\n"
    );
    let reply = one_connect(&request, Some("0123456789abcdef0123456789abcdef"));
    // No route is configured, so the answer is the documented 502, not a 407.
    assert!(reply.starts_with("HTTP/1.1 502"), "got {reply}");
}
