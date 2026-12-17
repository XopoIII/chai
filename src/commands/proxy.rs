//! `chai proxy`: run only the loopback proxy, for debugging.

use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

use crate::cli::Args;
use crate::config::Config;
use crate::proxy::Proxy;
use crate::route;
use crate::ui::Style;

/// Starts the proxy and blocks until the process is killed.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    let config = Config::load();
    Config::write_default_if_missing();

    let relays = match &args.relay {
        Some(relay) => vec![relay.clone()],
        None => crate::relaylist::live(&config),
    };
    let host = config
        .hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".to_owned());

    let found = route::candidates(&config, &host, &relays, args.relay.is_none());
    for check in &found.failed {
        style.warn(
            "relay",
            &format!(
                "{} · {}",
                check.ip,
                check
                    .error
                    .clone()
                    .unwrap_or_else(|| format!("HTTP {}", check.code))
            ),
        );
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

    let ordered = found.addresses();
    if ordered.is_empty() {
        style.err("relay", "no relay passed the check");
        return ExitCode::from(1);
    }

    let oauth_ordered = route::oauth_addresses(&config, &ordered, config.timeout);
    let pins = route::pins_with_oauth(&config, &ordered, &oauth_ordered);

    let started = match Proxy::start(pins) {
        Ok(started) => {
            started.set_fail_closed(config.fail_closed);
            started
        }
        Err(error) => {
            style.err("proxy", &error.to_string());
            return ExitCode::from(1);
        }
    };
    println!("{}", started.url());
    loop {
        sleep(Duration::from_secs(3600));
    }
}
