use std::process::Command;

pub struct RelayCheck {
    pub ip: String,
    pub code: u16,
    pub latency_ms: u128,
    pub ok: bool,
    pub error: Option<String>,
}

#[cfg(unix)]
const DEVNULL: &str = "/dev/null";
#[cfg(windows)]
const DEVNULL: &str = "NUL";

/// Проверяет релей живым TLS-запросом через curl.
/// Мы просим curl установить TLS именно к указанному IP, сохраняя SNI и
/// проверку сертификата для настоящего hostname (`--resolve`).
pub fn probe(ip: &str, host: &str, timeout_secs: u64) -> RelayCheck {
    let resolve = format!("{}:443:{}", host, ip);
    let url = format!("https://{}/", host);
    let timeout = timeout_secs.to_string();
    let output = Command::new("curl")
        .args([
            "-sS",
            "-o",
            DEVNULL,
            "-w",
            "%{http_code} %{time_total}",
            "--max-time",
            timeout.as_str(),
            "--resolve",
            resolve.as_str(),
            url.as_str(),
        ])
        .output();

    match output {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            let mut parts = text.split_whitespace();
            let code = parts
                .next()
                .and_then(|c| c.parse::<u16>().ok())
                .unwrap_or(0);
            let secs = parts
                .next()
                .and_then(|t| t.parse::<f64>().ok())
                .unwrap_or(0.0);
            let latency_ms = (secs * 1000.0).round() as u128;
            let ok = out.status.success() && (100..600).contains(&code);
            let error = if ok {
                None
            } else {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                Some(if stderr.is_empty() {
                    format!("HTTP {}", code)
                } else {
                    stderr
                })
            };
            RelayCheck {
                ip: ip.to_string(),
                code,
                latency_ms,
                ok,
                error,
            }
        }
        Err(e) => RelayCheck {
            ip: ip.to_string(),
            code: 0,
            latency_ms: 0,
            ok: false,
            error: Some(format!("curl: {}", e)),
        },
    }
}
