//! `chai probe`: one URL through the path chai would use.
//!
//! A probe answers one question: did the path carry a request, and what did the
//! server answer. It never treats an HTTP error as a broken path, and it never
//! prints the body, so a status can be shared without leaking the answer.

use std::fmt::Write as _;
use std::net::{SocketAddr, TcpStream};
use std::process::ExitCode;
use std::time::Duration;

use crate::checks::json_escape;
use crate::cli::Args;
use crate::config::Config;
use crate::egress;
use crate::service;
use crate::ui::Style;

/// How long the local proxy port gets to accept a connection.
const PORT_PROBE: Duration = Duration::from_millis(300);

/// Where a probe went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Relay,
    Direct,
}

impl Route {
    fn label(self) -> &'static str {
        match self {
            Self::Relay => "relay",
            Self::Direct => "direct",
        }
    }
}

/// A parsed URL. Only the host is needed for routing; the display form keeps
/// the path but drops the userinfo and the query.
struct Target {
    host: String,
    display: String,
    secure: bool,
}

/// The local path a probe can take.
struct LocalPath {
    proxy: Option<String>,
    /// Set when the probe does not go through the proxy, with the reason.
    note: Option<String>,
    /// True when the note is a problem, false when it is just a property.
    warning: bool,
}

pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    let Some(url) = args.probe_url.as_deref() else {
        style.err("probe", "a URL is required");
        style.hint("usage: chai probe https://example.com/");
        return ExitCode::from(2);
    };
    let target = match parse_url(url) {
        Ok(target) => target,
        Err(error) => {
            style.err("probe", &error);
            style.hint("usage: chai probe https://example.com/");
            return ExitCode::from(2);
        }
    };
    let config = active_config();
    let path = local_path(&target, &config, args.no_proxy);
    let route = route_of(&target.host, &config, &path);

    if args.json {
        let check = egress::check_url(url, path.proxy.as_deref(), config.timeout);
        print_json(
            &target.display,
            route,
            &check,
            path.note.as_deref(),
            path.warning,
        );
        return exit_code(&check);
    }
    if let Some(note) = &path.note {
        if path.warning {
            style.warn("probe", note);
            style.hint("run `chai service start`, or pass --no-proxy for a direct probe");
        } else {
            style.info("probe", note);
        }
    }
    let check = egress::check_url(url, path.proxy.as_deref(), config.timeout);
    report(style, &target.display, route, &check);
    exit_code(&check)
}

/// Runs the probe and returns success when the server answered, whatever it said.
fn exit_code(check: &egress::UrlCheck) -> ExitCode {
    if check.answered() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// Prints the human result: one line, a warning for a server error, no body.
fn report(style: &Style, display: &str, route: Route, check: &egress::UrlCheck) {
    if !check.answered() {
        let reason = check.error.as_deref().unwrap_or("no answer");
        style.err(
            "probe",
            &format!("{display} · {reason} · via {}", route.label()),
        );
        style.hint("nothing answered; check the host name, the port and the network");
        return;
    }
    let detail = format!(
        "{display} · HTTP {} · {} ms · {} · via {}",
        check.code,
        check.latency_ms,
        human_bytes(check.bytes),
        route.label()
    );
    if (400..600).contains(&check.code) {
        style.warn("probe", &detail);
        style.hint(status_hint(check.code));
    } else {
        style.ok("probe", &detail);
    }
}

/// What a server error status usually means for the path chai opened.
fn status_hint(code: u16) -> &'static str {
    match code {
        400 => {
            "the server answered 400; it can mean region, quota or message size - \
             `chai check` or `chai doctor` names the layer"
        }
        404 => {
            "404 from a Google API can be a transient shard or model miss; \
             retry or choose another model"
        }
        429 => "429 is a quota or rate limit answer; the relay path itself worked",
        _ => "the server answered; the status is its decision, not a failure of the path",
    }
}

/// Chooses between the installed proxy and a direct request.
fn local_path(target: &Target, config: &Config, no_proxy: bool) -> LocalPath {
    if !target.secure {
        return LocalPath {
            proxy: None,
            note: Some("chai tunnels HTTPS only; probed http:// directly".to_owned()),
            warning: false,
        };
    }
    if no_proxy {
        return LocalPath {
            proxy: None,
            note: None,
            warning: false,
        };
    }
    let address = SocketAddr::from(([127, 0, 0, 1], config.proxy_port));
    if TcpStream::connect_timeout(&address, PORT_PROBE).is_ok() {
        return LocalPath {
            proxy: Some(format!("http://127.0.0.1:{}", config.proxy_port)),
            note: None,
            warning: false,
        };
    }
    LocalPath {
        proxy: None,
        note: Some(format!("not listening on 127.0.0.1:{}", config.proxy_port)),
        warning: true,
    }
}

/// True when the running proxy would send this host to a relay.
fn pinned(host: &str, config: &Config) -> bool {
    config
        .hosts
        .iter()
        .any(|name| name.eq_ignore_ascii_case(host))
        || crate::planner::rules::active_routes_host(host)
}

fn route_of(host: &str, config: &Config, path: &LocalPath) -> Route {
    if path.proxy.is_some() && pinned(host, config) {
        Route::Relay
    } else {
        Route::Direct
    }
}

/// The configuration the service reads, or the user copy before installation.
fn active_config() -> Config {
    let user = Config::load();
    if !service::status().installed {
        return user;
    }
    std::fs::read_to_string(crate::config::system_config_path())
        .ok()
        .map(|text| Config::parse(&text))
        .unwrap_or(user)
}

/// Splits an absolute HTTP(S) URL into the host used for routing and a display
/// form with the userinfo and the query removed.
fn parse_url(url: &str) -> Result<Target, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("the URL is empty".to_owned());
    }
    if url
        .chars()
        .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err("the URL contains whitespace or control characters".to_owned());
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return Err("the URL needs http:// or https://".to_owned());
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(format!("{scheme} is not http or https"));
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() {
        return Err("the URL has no host".to_owned());
    }
    let without_user = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = if let Some(inner) = without_user.strip_prefix('[') {
        inner.split_once(']').map_or("", |(host, _)| host)
    } else {
        without_user
            .split_once(':')
            .map_or(without_user, |(host, _)| host)
    };
    if host.is_empty() {
        return Err("the URL has no host".to_owned());
    }
    let path = &rest[end..];
    let path_end = path.find(['?', '#']).unwrap_or(path.len());
    let display = format!(
        "{}://{without_user}{}",
        scheme.to_ascii_lowercase(),
        &path[..path_end]
    );
    Ok(Target {
        host: host.to_ascii_lowercase(),
        display,
        secure: scheme.eq_ignore_ascii_case("https"),
    })
}

/// Formats a byte count with one decimal, without floating point.
fn human_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    if bytes >= MIB {
        return format!("{}.{} MiB", bytes / MIB, (bytes % MIB) * 10 / MIB);
    }
    if bytes >= KIB {
        return format!("{}.{} KiB", bytes / KIB, (bytes % KIB) * 10 / KIB);
    }
    format!("{bytes} B")
}

/// Prints the machine-readable answer. The URL is the redacted display form.
fn print_json(
    display: &str,
    route: Route,
    check: &egress::UrlCheck,
    note: Option<&str>,
    warning: bool,
) {
    let mut out = String::from("{\"schema\":1,\"url\":\"");
    out.push_str(&json_escape(display));
    let _ = write!(
        out,
        "\",\"via\":\"{}\",\"http\":{},\"milliseconds\":{},\"bytes\":{},\"ok\":{}",
        route.label(),
        check.code,
        check.latency_ms,
        check.bytes,
        check.answered()
    );
    match check.error.as_deref() {
        Some(error) => {
            let _ = write!(out, ",\"error\":\"{}\"", json_escape(error));
        }
        None => out.push_str(",\"error\":null"),
    }
    match note {
        Some(note) => {
            let _ = write!(
                out,
                ",\"note\":\"{}\",\"note_level\":\"{}\"",
                json_escape(note),
                if warning { "warn" } else { "info" }
            );
        }
        None => out.push_str(",\"note\":null,\"note_level\":null"),
    }
    out.push('}');
    println!("{out}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_yields_a_host_and_a_clean_display_form() {
        let target = parse_url("https://Example.COM:443/a/b?token=x#frag").expect("a valid URL");
        assert_eq!(target.host, "example.com");
        assert_eq!(target.display, "https://Example.COM:443/a/b");
        assert!(target.secure);
    }

    #[test]
    fn userinfo_and_the_query_stay_out_of_the_display_form() {
        let target =
            parse_url("https://user:secret@example.com/v1/models?key=abc").expect("a valid URL");
        assert_eq!(target.host, "example.com");
        assert_eq!(target.display, "https://example.com/v1/models");
    }

    #[test]
    fn an_ipv6_literal_keeps_its_brackets_in_the_display_form() {
        let target = parse_url("http://[::1]:8899/v1").expect("a valid URL");
        assert_eq!(target.host, "::1");
        assert_eq!(target.display, "http://[::1]:8899/v1");
        assert!(!target.secure);
    }

    #[test]
    fn only_absolute_http_urls_are_accepted() {
        assert!(parse_url("example.com").is_err());
        assert!(parse_url("ftp://example.com").is_err());
        assert!(parse_url("https://").is_err());
        assert!(parse_url("https:///path").is_err());
        assert!(parse_url("https://example.com/a b").is_err());
    }

    #[test]
    fn plain_http_never_goes_through_the_https_tunnel() {
        let target = parse_url("http://example.com/x").expect("a valid URL");
        let config = Config::default();
        let path = local_path(&target, &config, false);
        assert!(path.proxy.is_none());
        assert!(!path.warning);
    }

    #[test]
    fn a_down_proxy_falls_back_to_direct_with_a_warning() {
        let target = parse_url("https://example.com/").expect("a valid URL");
        let config = Config {
            proxy_port: 1,
            ..Config::default()
        };
        let path = local_path(&target, &config, false);
        assert!(path.proxy.is_none());
        assert!(path.warning);
        assert!(path.note.is_some());
    }

    #[test]
    fn a_pinned_host_is_a_relay_target_only_when_a_proxy_is_used() {
        let config = Config {
            hosts: vec!["daily-cloudcode-pa.googleapis.com".to_owned()],
            ..Config::default()
        };
        let through = LocalPath {
            proxy: Some("http://127.0.0.1:8899".to_owned()),
            note: None,
            warning: false,
        };
        let direct = LocalPath {
            proxy: None,
            note: None,
            warning: false,
        };
        assert!(pinned("DAILY-CloudCode-PA.googleapis.com", &config));
        assert_eq!(
            route_of("daily-cloudcode-pa.googleapis.com", &config, &through),
            Route::Relay
        );
        assert_eq!(
            route_of("daily-cloudcode-pa.googleapis.com", &config, &direct),
            Route::Direct
        );
        assert_eq!(
            route_of("agentrouter.org", &config, &through),
            Route::Direct
        );
    }

    #[test]
    fn status_hints_name_the_common_answers() {
        assert!(status_hint(400).contains("message size"));
        assert!(status_hint(404).contains("transient"));
        assert!(status_hint(429).contains("quota"));
        assert!(status_hint(503).contains("server answered"));
    }

    #[test]
    fn sizes_are_rounded_to_one_decimal() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1023), "1023 B");
        assert_eq!(human_bytes(1024), "1.0 KiB");
        assert_eq!(human_bytes(1536), "1.5 KiB");
        assert_eq!(human_bytes(1024 * 1024), "1.0 MiB");
    }
}
