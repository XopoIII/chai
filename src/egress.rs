//! Relay health checks performed through `curl`.

use std::process::Command;

/// The result of probing one relay address.
#[derive(Debug)]
pub(crate) struct RelayCheck {
    pub(crate) ip: String,
    pub(crate) code: u16,
    pub(crate) latency_ms: u128,
    pub(crate) ok: bool,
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
            "%{http_code} %{time_total}",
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
            let latency_ms = (seconds * 1000.0).round() as u128;
            let ok = output.status.success() && (100..600).contains(&code);
            let error = if ok {
                None
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                Some(if stderr.is_empty() {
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
                error,
            }
        }
        Err(error) => RelayCheck {
            ip: address.to_owned(),
            code: 0,
            latency_ms: 0,
            ok: false,
            error: Some(format!("curl: {error}")),
        },
    }
}
