//! The bearer token a non-loopback peer must present to use the proxy.
//!
//! On Windows the service listens on all interfaces so a WSL2 distribution can
//! reach it through the host address. That private range is also a common LAN
//! range, and a proxy that accepts every peer is an open relay: any device on
//! the subnet could send traffic through the user's relays. Loopback stays open
//! (same machine, same user); everything else must carry the token, which the
//! WSL block embeds in the proxy URL as `http://chai:<token>@host:port`.
//!
//! The token lives in the configuration because that is the one file the
//! installer writes with root rights, the service reads as root and `chai wsl
//! install` reads as the user: one value, no separate store to keep in sync.

#[cfg(any(windows, test))]
use std::collections::hash_map::RandomState;
#[cfg(any(windows, test))]
use std::fmt::Write as _;
#[cfg(any(windows, test))]
use std::hash::{BuildHasher, Hasher};

/// Shortest token accepted from the configuration.
pub(crate) const MIN_LEN: usize = 32;

/// 128 bits derived from the standard library's randomly keyed hasher.
///
/// `RandomState` seeds itself from the operating system once per process, so the
/// output is unpredictable to anyone who cannot read this process's memory. The
/// token guards a loopback-adjacent port, not a key: 128 bits of that is more
/// than enough, and it keeps the crate dependency-free.
#[cfg(any(windows, test))]
pub(crate) fn generate() -> String {
    let state = RandomState::new();
    let mut out = String::with_capacity(4 * MIN_LEN);
    for counter in 0u64..2 {
        let mut hasher = state.build_hasher();
        hasher.write(b"chai proxy token");
        hasher.write_u64(counter);
        let _ = write!(out, "{:016x}", hasher.finish());
    }
    out
}

/// True when the CONNECT head carries the token in its proxy credentials.
///
/// The username and the password are both accepted: a client given
/// `http://chai:<token>@host` and one given `http://<token>:@host` send
/// different strings, and neither form is worth rejecting.
pub(crate) fn authorized(head: &str, token: &str) -> bool {
    head.lines().any(|line| {
        let Some((name, value)) = line.split_once(':') else {
            return false;
        };
        name.trim().eq_ignore_ascii_case("proxy-authorization")
            && value
                .trim()
                .split_once(' ')
                .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("basic"))
                .and_then(|(_, encoded)| decode_base64(encoded.trim()))
                .is_some_and(|credentials| credentials_match(&credentials, token))
    })
}

/// Matches either half of the decoded `user:password` against the token.
fn credentials_match(credentials: &[u8], token: &str) -> bool {
    let text = String::from_utf8_lossy(credentials);
    let (user, password) = text.split_once(':').unwrap_or((text.as_ref(), ""));
    user == token || password == token
}

/// Minimal base64 decoder for the credentials of one header.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut block: u32 = 0;
    let mut bits = 0_u32;
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\r' | b'\n' | b'\t' => continue,
            _ => return None,
        };
        block = (block << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((block >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real token, so the length check in `authorized` passes.
    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn the_token_is_accepted_in_either_position() {
        // base64("chai:0123456789abcdef0123456789abcdef")
        let encoded = "Y2hhaTowMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1Njc4OWFiY2RlZg==";
        let head =
            format!("CONNECT x:443 HTTP/1.1\r\nProxy-Authorization: Basic {encoded}\r\n\r\n");
        assert!(authorized(&head, TOKEN));
        assert!(authorized(&head, "chai"));
        assert!(!authorized(&head, "another-token-of-the-same-length!"));
    }

    #[test]
    fn another_header_or_no_header_does_not_authorize() {
        let encoded = "Y2hhaTowMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1Njc4OWFiY2RlZg==";
        let head = format!("CONNECT x:443 HTTP/1.1\r\nAuthorization: Basic {encoded}\r\n\r\n");
        assert!(!authorized(&head, TOKEN));
        assert!(!authorized("CONNECT x:443 HTTP/1.1\r\n\r\n", TOKEN));
    }

    #[test]
    fn a_short_configured_token_still_has_to_match() {
        let encoded = "Y2hhaTpzZWNyZXQ=";
        let head =
            format!("CONNECT x:443 HTTP/1.1\r\nProxy-Authorization: Basic {encoded}\r\n\r\n");
        assert!(authorized(&head, "secret"));
        assert!(!authorized(&head, "another"));
    }

    #[test]
    fn a_generated_token_is_long_and_unique() {
        let first = generate();
        let second = generate();
        assert_eq!(first.len(), MIN_LEN);
        assert_ne!(first, second);
        assert!(first.chars().all(|character| character.is_ascii_hexdigit()));
    }
}
