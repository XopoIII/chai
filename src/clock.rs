//! Local UTC offset used by the service-log timestamps.
//!
//! The output layer prefixes every service row with the local time. Reading the
//! offset from the platform keeps the rest of the code free of date libraries.

/// Local UTC offset in seconds for the log timestamps.
#[cfg(not(windows))]
pub(crate) fn local_offset_seconds() -> i64 {
    let Ok(output) = std::process::Command::new("date").arg("+%z").output() else {
        return 0;
    };
    parse_offset(&String::from_utf8_lossy(&output.stdout))
}

/// Windows has no `date +%z`; PowerShell reports the same offset.
#[cfg(windows)]
pub(crate) fn local_offset_seconds() -> i64 {
    let output = crate::provider::system_command("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-Date).ToString('zzz')",
        ])
        .output();
    let Ok(output) = output else {
        return 0;
    };
    if !output.status.success() {
        return 0;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_offset(&text.trim().replace(':', ""))
}

/// Parses a `date +%z` offset such as `+1000` or `-0530`.
fn parse_offset(text: &str) -> i64 {
    let text = text.trim();
    let (sign, digits) = match text.as_bytes().first() {
        Some(b'-') => (-1, &text[1..]),
        Some(b'+') => (1, &text[1..]),
        _ => return 0,
    };
    let hours: i64 = digits
        .get(..2)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let minutes: i64 = digits
        .get(2..4)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    sign * (hours * 3_600 + minutes * 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_utc_offset() {
        assert_eq!(parse_offset("+1000\n"), 36_000);
        assert_eq!(parse_offset("-0530"), -19_800);
        assert_eq!(parse_offset("+0000"), 0);
        assert_eq!(parse_offset(""), 0);
        assert_eq!(parse_offset("junk"), 0);
    }

    #[cfg(windows)]
    #[test]
    fn reads_the_windows_utc_offset() {
        let offset = local_offset_seconds();
        assert!((-12 * 3_600..=14 * 3_600).contains(&offset));
    }
}
