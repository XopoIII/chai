//! Relay health checks performed through `curl`.

use std::process::Command;

/// How a probe pins the protocol version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Variant {
    /// Whatever curl negotiates by default.
    Default,
    Http1,
    Tls12,
    Tls13,
}

impl Variant {
    /// The three protocol checks used by the matrix and the installer.
    pub(crate) const ALL: [Variant; 3] = [Variant::Http1, Variant::Tls12, Variant::Tls13];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Variant::Default => "default",
            Variant::Http1 => "HTTP/1.1",
            Variant::Tls12 => "TLS 1.2",
            Variant::Tls13 => "TLS 1.3",
        }
    }

    fn args(self) -> &'static [&'static str] {
        match self {
            Variant::Default => &[],
            Variant::Http1 => &["--http1.1"],
            Variant::Tls12 => &["--tlsv1.2", "--tls-max", "1.2"],
            Variant::Tls13 => &["--tlsv1.3", "--tls-max", "1.3"],
        }
    }
}

/// The result of probing one URL through the proxy or directly.
#[derive(Debug)]
pub(crate) struct UrlCheck {
    pub(crate) code: u16,
    pub(crate) latency_ms: u128,
    pub(crate) bytes: u64,
    /// Why curl produced no HTTP answer; `None` when the server answered.
    pub(crate) error: Option<String>,
}

impl UrlCheck {
    /// True when the server answered, whatever the status code.
    ///
    /// A 4xx or a 5xx is the server's decision, not a broken path, and the
    /// caller must not report it as a relay failure.
    pub(crate) fn answered(&self) -> bool {
        self.error.is_none() && (100..600).contains(&self.code)
    }
}

/// Fetches one URL with `curl`, optionally through a proxy.
///
/// The body is discarded: a probe never prints data from the answer or a token
/// that was pasted into the URL.
pub(crate) fn check_url(url: &str, proxy: Option<&str>, timeout_secs: u64) -> UrlCheck {
    let timeout = timeout_secs.to_string();
    let mut command = Command::new("curl");
    command.args([
        "-sS",
        "-o",
        DEV_NULL,
        "-w",
        "%{http_code} %{time_total} %{size_download}",
        "--max-time",
        timeout.as_str(),
    ]);
    match proxy {
        // The point is to exercise the proxied path, so an inherited NO_PROXY
        // must not silently turn this into a direct request.
        Some(proxy) => command.args(["--noproxy", "", "-x", proxy]),
        // With no proxy asked for, stop curl from picking one up from the
        // environment: a direct probe must really be direct.
        None => command.args(["--noproxy", "*"]),
    };
    command.arg(url);
    match command.output() {
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stdout);
            let (code, latency_ms, bytes) = parse_metrics(&text);
            let answered = output.status.success() && (100..600).contains(&code);
            let error = if answered {
                None
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                Some(if stderr.is_empty() {
                    format!("HTTP {code}")
                } else {
                    stderr
                })
            };
            UrlCheck {
                code,
                latency_ms,
                bytes,
                error,
            }
        }
        Err(error) => UrlCheck {
            code: 0,
            latency_ms: 0,
            bytes: 0,
            error: Some(format!("curl: {error}")),
        },
    }
}

/// Reads the status, time and size produced by curl's `-w` format.
fn parse_metrics(text: &str) -> (u16, u128, u64) {
    let mut parts = text.split_whitespace();
    let code = parts
        .next()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(0);
    let seconds = parts
        .next()
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(0.0);
    let bytes = parts
        .next()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    (code, (seconds * 1000.0).round() as u128, bytes)
}

/// A redirect that answered instead of serving the probed surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    None,
    /// The site answered with its captcha page. The relay reached it; the
    /// challenge is a browser answer, not a dead relay.
    Captcha,
    /// The site says the relay address is in an unsupported region.
    Region,
}

/// The result of probing one relay address.
#[derive(Debug)]
pub(crate) struct RelayCheck {
    pub(crate) ip: String,
    pub(crate) code: u16,
    pub(crate) latency_ms: u128,
    pub(crate) ok: bool,
    /// TLS and HTTP completed but the body stopped arriving. That is the shape
    /// of throttling, not of a relay that refuses the name.
    pub(crate) throttled: bool,
    /// The client or server refused the pinned protocol version.
    pub(crate) unsupported: bool,
    pub(crate) refusal: Refusal,
    pub(crate) error: Option<String>,
}

/// How one probe ended, as shown in the matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Ok,
    Unsupported,
    Challenged,
    Throttled,
    Failed,
}

impl RelayCheck {
    /// True when the site answered with its captcha page.
    pub(crate) fn challenged(&self) -> bool {
        self.refusal == Refusal::Captcha
    }

    pub(crate) fn verdict(&self) -> Verdict {
        if self.ok {
            Verdict::Ok
        } else if self.unsupported {
            Verdict::Unsupported
        } else if self.challenged() {
            Verdict::Challenged
        } else if self.throttled {
            Verdict::Throttled
        } else {
            Verdict::Failed
        }
    }
}

#[cfg(unix)]
const DEV_NULL: &str = "/dev/null";
#[cfg(windows)]
const DEV_NULL: &str = "NUL";

/// Probes a relay with a real TLS request.
///
/// `curl` is asked to connect to the given address while keeping the real
/// hostname for SNI and certificate validation (`--resolve`). A relay that
/// serves the correct certificate for the host answers with any HTTP status.
pub(crate) fn probe(address: &str, host: &str, timeout_secs: u64) -> RelayCheck {
    probe_variant(address, host, timeout_secs, Variant::Default)
}

/// Probes a relay on a specific path, for example the OAuth userinfo endpoint.
pub(crate) fn probe_path(address: &str, host: &str, path: &str, timeout_secs: u64) -> RelayCheck {
    probe_request(address, host, path, timeout_secs, Variant::Default)
}

/// Probes a relay while pinning the protocol version.
pub(crate) fn probe_variant(
    address: &str,
    host: &str,
    timeout_secs: u64,
    variant: Variant,
) -> RelayCheck {
    probe_request(address, host, "/", timeout_secs, variant)
}

fn probe_request(
    address: &str,
    host: &str,
    path: &str,
    timeout_secs: u64,
    variant: Variant,
) -> RelayCheck {
    let resolve = format!("{host}:443:{address}");
    let url = format!("https://{host}{path}");
    let timeout = timeout_secs.to_string();
    let mut command = Command::new("curl");
    command.args([
        "-sS",
        "-o",
        DEV_NULL,
        "-w",
        "%{http_code} %{time_total} %{size_download} %{redirect_url}",
        "--max-time",
        timeout.as_str(),
        "--noproxy",
        "*",
        "--resolve",
        resolve.as_str(),
        url.as_str(),
    ]);
    command.args(variant.args());
    let output = command.output();

    match output {
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stdout);
            let (code, latency_ms, download) = parse_metrics(&text);
            let redirect = parse_redirect(&text);
            let stderr = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
            let refusal = if is_challenge_redirect(&redirect) {
                Refusal::Captcha
            } else if is_region_redirect(&redirect) {
                Refusal::Region
            } else {
                Refusal::None
            };
            let blocked = refusal != Refusal::None;
            let ok = output.status.success() && (100..600).contains(&code) && !blocked;
            // curl exits with 4 when the installed build lacks an option. A
            // TLS-version refusal only makes sense for a pinned variant; for a
            // default probe it is a real network error, not an unsupported flag.
            let unsupported = !ok
                && !blocked
                && (output.status.code() == Some(4)
                    || (variant != Variant::Default && looks_unsupported(&stderr)));
            let throttled = is_throttled(ok, code, latency_ms, timeout_secs);
            let error = if ok {
                None
            } else if refusal == Refusal::Captcha {
                Some("captcha redirect".to_owned())
            } else if refusal == Refusal::Region {
                Some("unsupported-location redirect".to_owned())
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                Some(if throttled {
                    format!("stopped after {download} bytes")
                } else if unsupported {
                    format!("{} refused", variant.label())
                } else if stderr.is_empty() {
                    format!("HTTP {code}")
                } else {
                    stderr
                })
            };
            RelayCheck {
                ip: address.to_owned(),
                code,
                latency_ms,
                ok,
                throttled,
                unsupported,
                refusal,
                error,
            }
        }
        Err(error) => RelayCheck {
            ip: address.to_owned(),
            code: 0,
            latency_ms: 0,
            ok: false,
            throttled: false,
            unsupported: false,
            refusal: Refusal::None,
            error: Some(format!("curl: {error}")),
        },
    }
}

/// Reads the redirect URL printed after the three metrics.
fn parse_redirect(text: &str) -> String {
    let mut parts = text.splitn(4, ' ');
    let _ = parts.next();
    let _ = parts.next();
    let _ = parts.next();
    parts.next().unwrap_or_default().trim().to_owned()
}

/// True when a redirect leads to Google's captcha page.
fn is_challenge_redirect(redirect: &str) -> bool {
    let low = redirect.to_ascii_lowercase();
    low.contains("/sorry/index") || low.contains("google.com/sorry")
}

/// True when a redirect says the region is unsupported.
pub(crate) fn is_region_redirect(redirect: &str) -> bool {
    let low = redirect.to_ascii_lowercase();
    low.contains("location=unsupported")
        || low.contains("location%3dunsupported")
        || low.contains("/unsupported-country")
        || low.contains("/unsupported_country")
}

/// Returns true when the transfer stalled at the timeout after a valid reply.
///
/// A refused SNI or an unreachable address produces no status line at all, so
/// this only fires when the server did answer and then went silent.
fn is_throttled(ok: bool, code: u16, latency_ms: u128, timeout_secs: u64) -> bool {
    !ok && code != 0 && latency_ms.saturating_add(500) >= u128::from(timeout_secs) * 1000
}

/// Returns true when the client or the server rejected the pinned protocol.
fn looks_unsupported(stderr: &str) -> bool {
    [
        "not supported",
        "unsupported",
        "does not support",
        "doesn't support",
        "not found built-in",
        "build-time decision",
        "unknown option",
        "unrecognized option",
        "schannel",
        "tlsv1",
    ]
    .iter()
    .any(|needle| stderr.contains(needle))
}

/// Returns true when the machine can resolve a name through a public resolver.
///
/// This answers "is the uplink alive at all", which is what separates a blocked
/// relay from a disconnected machine.
pub(crate) fn network_ok() -> bool {
    use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
    use std::time::Duration;

    let query = crate::dns::build_query_type(0x4349, "example.com", crate::dns::TYPE_A);
    let servers = [
        SocketAddr::from((Ipv4Addr::new(8, 8, 8, 8), 53)),
        SocketAddr::from((Ipv4Addr::new(1, 1, 1, 1), 53)),
    ];
    for server in servers {
        let Ok(socket) = UdpSocket::bind(("0.0.0.0", 0)) else {
            continue;
        };
        if socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .is_err()
        {
            continue;
        }
        if socket.send_to(&query, server).is_err() {
            continue;
        }
        let mut buffer = [0u8; 2048];
        if matches!(socket.recv_from(&mut buffer), Ok((length, _)) if length > 12) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_throttled_transfer_is_not_a_refusal() {
        // Answered, then stalled until the timeout.
        assert!(is_throttled(false, 200, 12_000, 12));
        // A refused SNI has no status at all.
        assert!(!is_throttled(false, 0, 12_000, 12));
        // A fast error is a real error.
        assert!(!is_throttled(false, 502, 300, 12));
        // Success is never throttling.
        assert!(!is_throttled(true, 200, 12_000, 12));
    }

    #[test]
    fn a_timeout_without_a_reply_is_not_throttling() {
        assert!(!is_throttled(false, 0, 15_000, 12));
    }

    #[test]
    fn curl_metrics_are_read_from_the_write_out_line() {
        assert_eq!(parse_metrics("200 0.412 1234"), (200, 412, 1234));
        assert_eq!(parse_metrics("400 0.050 45"), (400, 50, 45));
        assert_eq!(parse_metrics("000 0.000 0"), (0, 0, 0));
        assert_eq!(parse_metrics(""), (0, 0, 0));
        assert_eq!(parse_metrics("not a status"), (0, 0, 0));
    }

    #[test]
    fn captcha_and_region_redirects_are_not_healthy_answers() {
        assert_eq!(
            parse_redirect("302 0.1 0 https://www.google.com/sorry/index?continue=x"),
            "https://www.google.com/sorry/index?continue=x"
        );
        assert!(is_challenge_redirect(
            "https://www.google.com/sorry/index?continue=x"
        ));
        assert!(!is_region_redirect(
            "https://www.google.com/sorry/index?continue=x"
        ));
        assert!(is_region_redirect(
            "https://accounts.google.com/?location=unsupported"
        ));
        assert!(is_region_redirect(
            "https://flow.google.com/unsupported-country"
        ));
        assert!(!is_challenge_redirect(
            "https://accounts.google.com/?location=unsupported"
        ));
        assert!(!is_challenge_redirect(
            "https://flow.google.com/unsupported-country"
        ));
        assert!(!is_challenge_redirect("https://gemini.google.com/app"));
        assert!(!is_region_redirect("https://gemini.google.com/app"));
        assert_eq!(parse_redirect("200 0.1 100 "), "");
    }

    #[test]
    fn a_captcha_probe_is_a_challenge_and_not_a_relay_failure() {
        let check = |refusal: Refusal, ok: bool| RelayCheck {
            ip: "45.91.138.24".to_owned(),
            code: 302,
            latency_ms: 10,
            ok,
            throttled: false,
            unsupported: false,
            refusal,
            error: (!ok).then(|| "captcha redirect".to_owned()),
        };
        assert_eq!(
            check(Refusal::Captcha, false).verdict(),
            Verdict::Challenged
        );
        assert_eq!(check(Refusal::None, true).verdict(), Verdict::Ok);
    }

    #[test]
    fn an_http_error_is_still_an_answer() {
        let answered = UrlCheck {
            code: 400,
            latency_ms: 12,
            bytes: 64,
            error: None,
        };
        assert!(answered.answered());
        let silent = UrlCheck {
            code: 0,
            latency_ms: 0,
            bytes: 0,
            error: Some("Could not connect".to_owned()),
        };
        assert!(!silent.answered());
    }
}
