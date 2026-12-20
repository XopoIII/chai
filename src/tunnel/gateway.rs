//! The 502 answer and its one-line reason for the service log.

use super::Target;

/// Builds the HTTP 502 body with the host and the best known failure.
///
/// A bare `502 Bad Gateway` is what makes a support thread start from scratch:
/// the client shows nothing, and the user cannot tell a dead uplink from a
/// relay that was set aside. The body names the condition and the command
/// that helps.
pub(super) fn timeout_body(targets: &[Target], host: &str, last_error: Option<&str>) -> String {
    let reason = reason(targets, host, last_error);
    let body = format!("chai: {reason}; `chai check` shows which one answers\n");
    format!(
        "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
}

/// The concise condition shared by the response body and the service event.
pub(super) fn reason(targets: &[Target], host: &str, last_error: Option<&str>) -> String {
    let relays = targets
        .iter()
        .filter(|target| matches!(target, Target::Relay(_)))
        .count();
    if relays == 0 {
        return format!("no relay is configured for {host}");
    }
    match last_error {
        Some(error) => {
            format!("every relay stayed silent for {host} ({relays} tried; last: {error})")
        }
        None => format!("every relay stayed silent for {host} ({relays} tried)"),
    }
}

/// The plain event line body used by [`crate::events::Events::gateway_502`].
pub(super) fn event_reason(targets: &[Target], host: &str, last_error: Option<&str>) -> String {
    reason(targets, host, last_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dead_path_names_the_host_and_the_last_error() {
        let targets = vec![Target::Relay("45.91.138.24".to_owned())];
        let body = timeout_body(&targets, "example.com", Some("connection refused"));
        assert!(body.starts_with("HTTP/1.1 502 Bad Gateway"));
        assert!(body.contains("example.com"));
        assert!(body.contains("last: connection refused"));
        assert!(body.contains("`chai check`"));
    }

    #[test]
    fn a_direct_only_path_names_the_missing_relay() {
        let body = timeout_body(&[Target::Direct], "example.com", None);
        assert!(body.contains("no relay is configured for example.com"));
    }
}
