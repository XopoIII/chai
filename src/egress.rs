//! Relay health checks performed through `curl`.

use std::process::Command;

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
    pub(crate) error: Option<String>,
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
    let resolve = format!("{host}:443:{address}");
    let url = format!("https://{host}/");
    let timeout = timeout_secs.to_string();
    let output = Command::new("curl")
        .args([
            "-sS",
            "-o",
            DEV_NULL,
            "-w",
            "%{http_code} %{time_total} %{size_download}",
            "--max-time",
            timeout.as_str(),
            "--noproxy",
            "*",
            "--resolve",
            resolve.as_str(),
            url.as_str(),
        ])
        .output();

    match output {
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stdout).to_string();
            let mut parts = text.split_whitespace();
            let code = parts
                .next()
                .and_then(|value| value.parse::<u16>().ok())
                .unwrap_or(0);
            let seconds = parts
                .next()
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(0.0);
            let download = parts
                .next()
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0);
            let latency_ms = (seconds * 1000.0).round() as u128;
            let ok = output.status.success() && (100..600).contains(&code);
            let throttled = is_throttled(ok, code, latency_ms, timeout_secs);
            let error = if ok {
                None
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                Some(if throttled {
                    format!("stopped after {download} bytes")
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
                error,
            }
        }
        Err(error) => RelayCheck {
            ip: address.to_owned(),
            code: 0,
            latency_ms: 0,
            ok: false,
            throttled: false,
            error: Some(format!("curl: {error}")),
        },
    }
}

/// Returns true when the transfer stalled at the timeout after a valid reply.
///
/// A refused SNI or an unreachable address produces no status line at all, so
/// this only fires when the server did answer and then went silent.
fn is_throttled(ok: bool, code: u16, latency_ms: u128, timeout_secs: u64) -> bool {
    !ok && code != 0 && latency_ms.saturating_add(500) >= u128::from(timeout_secs) * 1000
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
}
