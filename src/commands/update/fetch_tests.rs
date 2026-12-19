use super::*;

#[test]
fn parses_a_conditional_release_response_with_asset_size() {
    let body = "{\"tag_name\":\"v0.34.0\",\"assets\":[{\"name\":\"chai-darwin-arm64.tar.gz\",\"size\":12345}]}";
    let output = format!(
        "HTTP/2 200\r\netag: W/\"abc\"\r\ncontent-type: application/json\r\n\r\n{body}{STATUS_MARK}200"
    );
    let reply = parse_api_output(&output, Some("chai-darwin-arm64.tar.gz"));
    assert_eq!(
        reply,
        Ok(ApiReply::Tag {
            tag: "v0.34.0".to_owned(),
            etag: Some("W/\"abc\"".to_owned()),
            size: Some(12345),
        })
    );
}

#[test]
fn a_proxy_connect_header_block_is_skipped_before_the_release_headers() {
    let body = "{\"tag_name\":\"v0.35.0\",\"assets\":[{\"name\":\"chai-darwin-arm64.tar.gz\",\"size\":777}]}";
    let output = format!(
        "HTTP/1.1 200 Connection established\r\n\r\n\
         HTTP/2 200 \r\netag: W/\"proxy\"\r\ncontent-type: application/json\r\n\r\n\
         {body}{STATUS_MARK}200"
    );
    let reply = parse_api_output(&output, Some("chai-darwin-arm64.tar.gz"));
    assert_eq!(
        reply,
        Ok(ApiReply::Tag {
            tag: "v0.35.0".to_owned(),
            etag: Some("W/\"proxy\"".to_owned()),
            size: Some(777),
        })
    );
}

#[test]
fn a_not_modified_answer_needs_no_body() {
    let output = format!("HTTP/2 304\r\netag: \"old\"\r\n\r\n{STATUS_MARK}304");
    assert_eq!(parse_api_output(&output, None), Ok(ApiReply::NotModified));
}

#[test]
fn a_rate_limited_answer_names_the_status() {
    let output = format!("HTTP/2 403\r\n\r\n{{\"message\":\"rate limited\"}}{STATUS_MARK}403");
    assert_eq!(
        parse_api_output(&output, None),
        Err("GitHub API returned HTTP 403".to_owned())
    );
}

#[test]
fn reads_the_tag_from_the_release_redirect() {
    let headers =
        "HTTP/2 302\r\nlocation: https://github.com/XopoIII/chai/releases/tag/v0.33.1\r\n";
    assert_eq!(parse_location_tag(headers).as_deref(), Some("v0.33.1"));
    assert_eq!(parse_location_tag("HTTP/2 200\r\n"), None);
}

#[test]
fn cache_fields_keep_etag_and_size_and_ignore_control_bytes() {
    let entry = parse_cache("v0.33.1\t100\t\"etag\"\t555\n").expect("cache entry");
    assert_eq!(entry.tag, "v0.33.1");
    assert_eq!(entry.stamp, 100);
    assert_eq!(entry.etag.as_deref(), Some("\"etag\""));
    assert_eq!(entry.size, Some(555));
    assert_eq!(parse_cache("v0.33.1\t100\n").and_then(|e| e.etag), None);
    assert_eq!(clean_field("a\tb\nc"), "abc");
    assert_eq!(
        extract_tag("{\"tag_name\": \"v1.2.3\"}").as_deref(),
        Some("v1.2.3")
    );
    assert_eq!(asset_size("{\"name\":\"other\",\"size\":1}", "mine"), None);
}
