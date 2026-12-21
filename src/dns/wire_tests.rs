use super::*;
use crate::dns::TYPE_AAAA;

#[test]
fn the_smallest_ttl_of_an_answer_is_reported() {
    let query = build_query_type(7, "gemini.google.com", TYPE_A);
    let question = parse_question(&query).expect("a question");
    let response = build_response(&query, &question, &[Ipv4Addr::new(45, 91, 138, 24)], 60)
        .expect("a response");
    assert_eq!(min_ttl(&response), Some(60));
    assert_eq!(
        min_ttl(&build_empty(&query, &question).expect("an empty answer")),
        None
    );
    assert_eq!(min_ttl(&[]), None);
}

#[test]
fn query_and_question_round_trip() {
    let query = build_query_type(7, "gemini.google.com", TYPE_A);
    let question = parse_question(&query).unwrap();
    assert_eq!(question.id, 7);
    assert_eq!(question.name, "gemini.google.com");
    assert_eq!(question.qtype, TYPE_A);
}

#[test]
fn response_carries_the_answers() {
    let query = build_query_type(9, "aistudio.google.com", TYPE_A);
    let question = parse_question(&query).unwrap();
    let addresses = vec![Ipv4Addr::new(45, 131, 64, 204)];
    let response = build_response(&query, &question, &addresses, 60).unwrap();
    assert_eq!(parse_answers(&response), addresses);
}

#[test]
fn every_address_of_a_multi_answer_is_written() {
    let addresses = vec![
        Ipv4Addr::new(45, 131, 64, 204),
        Ipv4Addr::new(45, 131, 64, 205),
    ];
    let query = build_query_type(5, "chatgpt.com", TYPE_A);
    let question = parse_question(&query).unwrap();
    let response = build_response(&query, &question, &addresses, 60).unwrap();
    assert_eq!(parse_answers(&response), addresses);
}

#[test]
fn empty_response_keeps_the_question() {
    let query = build_query_type(4, "chatgpt.com", TYPE_AAAA);
    let question = parse_question(&query).unwrap();
    let response = build_empty(&query, &question).unwrap();
    assert_eq!(response.len(), question.end);
    assert_eq!(parse_answers(&response), Vec::<Ipv4Addr>::new());
    assert_eq!(parse_answers_v6(&response), Vec::<Ipv6Addr>::new());
}

#[test]
fn aaaa_answers_are_parsed_instead_of_silently_lost() {
    let query = build_query_type(5, "gemini.google.com", TYPE_AAAA);
    let question = parse_question(&query).unwrap();
    let mut response = query.clone();
    response[2..4].copy_from_slice(&0x8180u16.to_be_bytes());
    response[6..8].copy_from_slice(&1u16.to_be_bytes());
    response.extend_from_slice(&[0xc0, 0x0c]);
    response.extend_from_slice(&TYPE_AAAA.to_be_bytes());
    response.extend_from_slice(&1u16.to_be_bytes());
    response.extend_from_slice(&60u32.to_be_bytes());
    response.extend_from_slice(&16u16.to_be_bytes());
    response.extend_from_slice(&[0x20, 0x01, 0x48, 0x60, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(question.name, "gemini.google.com");
    let parsed = parse_answers_v6(&response);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].to_string(), "2001:4860::1");
}

#[test]
fn txt_answers_are_joined_and_truncated_ones_refused() {
    let query = build_query_type(6, "_chai.example", TYPE_TXT);
    let mut response = query.clone();
    response[2..4].copy_from_slice(&0x8180u16.to_be_bytes());
    response[6..8].copy_from_slice(&1u16.to_be_bytes());
    response.extend_from_slice(&[0xc0, 0x0c]);
    response.extend_from_slice(&TYPE_TXT.to_be_bytes());
    response.extend_from_slice(&1u16.to_be_bytes());
    response.extend_from_slice(&60u32.to_be_bytes());
    let mut rdata = Vec::new();
    for chunk in [
        b"# chai catalog v1\nrelay = 1.2.3.4".as_slice(),
        b"\n".as_slice(),
    ] {
        rdata.push(chunk.len() as u8);
        rdata.extend_from_slice(chunk);
    }
    response.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    response.extend_from_slice(&rdata);
    assert_eq!(
        parse_txt(&response).as_deref(),
        Some("# chai catalog v1\nrelay = 1.2.3.4\n")
    );
    response[2] |= 0x02; // truncated
    assert_eq!(parse_txt(&response), None);
}
