use std::time::Duration;

use super::*;

fn local_rules() -> Rules {
    let mut rules = BTreeMap::new();
    rules.insert(
        "gemini.google.com".to_owned(),
        vec![Ipv4Addr::new(45, 131, 64, 204)],
    );
    rules
}

fn client() -> UdpSocket {
    let socket = UdpSocket::bind(("127.0.0.1", 0)).expect("client socket");
    socket
        .set_read_timeout(Some(Duration::from_millis(500)))
        .expect("client timeout");
    socket
}

fn idle_stub() -> (UdpSocket, SocketAddr) {
    let stub = UdpSocket::bind(("127.0.0.1", 0)).expect("stub upstream");
    let address = stub.local_addr().expect("stub address");
    (stub, address)
}

#[test]
fn local_answers_do_not_wait_for_a_slow_upstream() {
    let (stub, upstream) = idle_stub();
    let relay = start(0, local_rules(), Some(upstream)).expect("relay");
    let client = client();

    let slow = build_query_type(0x1111, "slow.example", TYPE_A);
    assert!(client.send_to(&slow, ("127.0.0.1", relay.port)).is_ok());
    thread::sleep(Duration::from_millis(30));

    let started = Instant::now();
    let local = build_query_type(0x2222, "gemini.google.com", TYPE_A);
    assert!(client.send_to(&local, ("127.0.0.1", relay.port)).is_ok());
    let mut buffer = [0_u8; 4096];
    let (length, _) = client.recv_from(&mut buffer).expect("local answer");
    assert_eq!(u16::from_be_bytes([buffer[0], buffer[1]]), 0x2222);
    assert_eq!(
        parse_answers(&buffer[..length]),
        vec![Ipv4Addr::new(45, 131, 64, 204)]
    );
    assert!(
        started.elapsed() < Duration::from_millis(400),
        "a local answer waited {:?}",
        started.elapsed()
    );
    let _ = stub;
    relay.stop();
}

#[test]
fn a_cached_answer_is_served_while_workers_wait() {
    let stub = UdpSocket::bind(("127.0.0.1", 0)).expect("stub upstream");
    let upstream = stub.local_addr().expect("stub address");
    let responder = thread::spawn(move || {
        let mut buffer = [0_u8; 4096];
        if let Ok((length, peer)) = stub.recv_from(&mut buffer) {
            let packet = &buffer[..length];
            if let Some(question) = parse_question(packet)
                && let Some(response) =
                    build_response(packet, &question, &[Ipv4Addr::new(203, 0, 113, 5)], 60)
            {
                let _ = stub.send_to(&response, peer);
            }
        }
        // Keep the socket open without answering any further query.
        thread::sleep(Duration::from_secs(3));
    });
    let relay = start(0, BTreeMap::new(), Some(upstream)).expect("relay");
    let client = client();

    let first = build_query_type(0x0101, "cached.example", TYPE_A);
    assert!(client.send_to(&first, ("127.0.0.1", relay.port)).is_ok());
    let mut buffer = [0_u8; 4096];
    let (length, _) = client.recv_from(&mut buffer).expect("first answer");
    assert_eq!(
        parse_answers(&buffer[..length]),
        vec![Ipv4Addr::new(203, 0, 113, 5)]
    );

    for index in 0_u16..8 {
        let query = build_query_type(0x1000 + index, &format!("slow{index}.example"), TYPE_A);
        assert!(client.send_to(&query, ("127.0.0.1", relay.port)).is_ok());
    }
    thread::sleep(Duration::from_millis(30));

    let started = Instant::now();
    let again = build_query_type(0x0202, "cached.example", TYPE_A);
    assert!(client.send_to(&again, ("127.0.0.1", relay.port)).is_ok());
    let (length, _) = client.recv_from(&mut buffer).expect("cached answer");
    assert_eq!(u16::from_be_bytes([buffer[0], buffer[1]]), 0x0202);
    assert_eq!(
        parse_answers(&buffer[..length]),
        vec![Ipv4Addr::new(203, 0, 113, 5)]
    );
    assert!(
        started.elapsed() < Duration::from_millis(400),
        "a cached answer waited {:?}",
        started.elapsed()
    );
    relay.stop();
    drop(responder);
}

#[test]
fn a_flood_of_forwarded_queries_does_not_stall_local_answers() {
    let (stub, upstream) = idle_stub();
    let relay = start(0, local_rules(), Some(upstream)).expect("relay");
    let client = client();

    for index in 0_u16..200 {
        let query = build_query_type(0x3000 + index, &format!("flood{index}.example"), TYPE_A);
        let _ = client.send_to(&query, ("127.0.0.1", relay.port));
    }

    let started = Instant::now();
    let local = build_query_type(0x4000, "gemini.google.com", TYPE_A);
    assert!(client.send_to(&local, ("127.0.0.1", relay.port)).is_ok());
    let mut buffer = [0_u8; 4096];
    let (length, _) = client.recv_from(&mut buffer).expect("local answer");
    assert_eq!(u16::from_be_bytes([buffer[0], buffer[1]]), 0x4000);
    assert_eq!(
        parse_answers(&buffer[..length]),
        vec![Ipv4Addr::new(45, 131, 64, 204)]
    );
    assert!(started.elapsed() < Duration::from_millis(400));
    let _ = stub;
    relay.stop();
}
