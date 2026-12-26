//! Shared session setup: relay selection, proxy startup and child environment.

use std::process::{Command as Process, ExitCode};

use crate::cli::Args;
use crate::config::Config;
use crate::provider;
use crate::proxy::Proxy;
use crate::route;
use crate::ui::Style;

/// Starts the loopback proxy unless it is disabled or no relay is healthy.
pub(crate) fn start_proxy(
    style: &Style,
    args: &Args,
    config: &Config,
    quiet: bool,
) -> Result<Option<Proxy>, ExitCode> {
    if args.no_proxy {
        if !quiet {
            style.info("proxy", "disabled by --no-proxy");
        }
        return Ok(None);
    }
    if !provider::has_cmd("curl") {
        if !quiet {
            style.err("curl", "required for relay checks but missing");
        }
        return Err(ExitCode::from(1));
    }

    let relays = match &args.relay {
        Some(relay) => vec![relay.clone()],
        None => crate::relaylist::live(config),
    };
    let host = config
        .hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".to_owned());
    let found = route::candidates(config, &host, &relays, args.relay.is_none());
    if !quiet {
        for check in &found.failed {
            style.warn("relay", &format!("{} · {}", check.ip, reason(check)));
        }
        for check in &found.healthy {
            let smart = if found.smart.as_deref() == Some(check.ip.as_str()) {
                " · smart dns"
            } else {
                ""
            };
            style.ok(
                "relay",
                &format!("{} · TLS ok{smart} · {} ms", check.ip, check.latency_ms),
            );
        }
    }

    let ordered = found.addresses();
    if ordered.is_empty() {
        if !quiet {
            style.err("relay", "no relay passed the check");
            if crate::relaylist::merged(config).len() > relays.len() {
                style.hint(
                    "every relay is set aside after a region rejection; \
                     run `chai relay list`, then `chai relay clear`",
                );
            }
            style.hint("pass a working address: chai --relay <ip>");
        }
        return Err(ExitCode::from(1));
    }

    let pin_names = route::pin_names(config);
    let oauth_ordered = route::oauth_addresses(config, &ordered, config.timeout);
    let pins = route::pins_with_oauth(config, &ordered, &oauth_ordered);

    match Proxy::start(pins) {
        Ok(started) => {
            started.set_fail_closed(config.fail_closed);
            let planned = crate::planner::rules::active_pins();
            if !planned.is_empty() {
                started.set_plan_pins(planned);
            }
            if !quiet {
                style.ok("proxy", &started.url());
                if args.verbose {
                    style.info("routes", &pin_names.join(", "));
                }
            }
            Ok(Some(started))
        }
        Err(error) => {
            if !quiet {
                style.err("proxy", &error.to_string());
            }
            Err(ExitCode::from(1))
        }
    }
}

/// Applies proxy and endpoint variables to a child process.
pub(crate) fn apply_environment(child: &mut Process, config: &Config, proxy: Option<&Proxy>) {
    if let Some(active) = proxy {
        let url = active.url();
        for key in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            child.env(key, &url);
        }
        for key in ["NO_PROXY", "no_proxy"] {
            child.env(key, "localhost,127.0.0.1,::1");
        }
    }
    if std::env::var_os("CLOUD_CODE_URL").is_none()
        && let Some(url) = &config.cloud_code_url
    {
        child.env("CLOUD_CODE_URL", url);
    }
    // Antigravity reads its own switch, and the standard OTel switch covers
    // an exporter that ignores it. Both stay scoped to chai's child process.
    child.env("ANTIGRAVITY_DISABLE_TELEMETRY", "1");
    child.env("OTEL_SDK_DISABLED", "true");
}

/// The reason a probe failed, as the CLI shows it.
fn reason(check: &crate::egress::RelayCheck) -> String {
    check
        .error
        .clone()
        .unwrap_or_else(|| format!("HTTP {}", check.code))
}
