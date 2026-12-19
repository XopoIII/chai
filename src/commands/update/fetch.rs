//! Release metadata: GitHub API with `ETag`, the `/releases/latest` redirect and
//! the cached tag kept for when the network is away.

use std::path::PathBuf;
use std::process::Command;

use super::state::now;

/// GitHub API endpoint for the latest release.
pub(super) const API: &str = "https://api.github.com/repos/XopoIII/chai/releases/latest";
/// Direct asset download base on the release page.
pub(super) const DOWNLOADS: &str = "https://github.com/XopoIII/chai/releases/latest/download";
const WEB_LATEST: &str = "https://github.com/XopoIII/chai/releases/latest";
/// How long a checked tag stays usable without touching the network.
const CACHE_TTL_SECS: u64 = 6 * 60 * 60;
const STATUS_MARK: &str = "\n__CHAI_STATUS__";

/// What an update check learned about the latest release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LatestRelease {
    pub(super) tag: String,
    pub(super) asset_size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ApiReply {
    NotModified,
    Tag {
        tag: String,
        etag: Option<String>,
        size: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CachedRelease {
    tag: String,
    stamp: u64,
    etag: Option<String>,
    size: Option<u64>,
}

fn cache_file() -> PathBuf {
    crate::config::data_dir().join("latest-release.tsv")
}

fn clean_field(value: &str) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control() && *ch != '\t')
        .collect()
}

fn write_cache(tag: &str, etag: Option<&str>, size: Option<u64>) {
    let path = cache_file();
    if let Some(parent) = path.parent() {
        let _ = crate::config::private_dir(parent);
    }
    let etag = etag.map_or_else(String::new, clean_field);
    let size = size.map_or_else(String::new, |value| value.to_string());
    let line = format!("{}\t{}\t{}\t{}\n", clean_field(tag), now(), etag, size);
    let _ = std::fs::write(&path, line);
}

fn parse_cache(text: &str) -> Option<CachedRelease> {
    let line = text.lines().next()?;
    let mut parts = line.split('\t');
    let tag = parts.next()?.trim().to_owned();
    if tag.is_empty() {
        return None;
    }
    let stamp = parts.next()?.trim().parse::<u64>().ok()?;
    let etag = parts
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let size = parts
        .next()
        .and_then(|value| value.trim().parse::<u64>().ok());
    Some(CachedRelease {
        tag,
        stamp,
        etag,
        size,
    })
}

fn read_cached(path: &std::path::Path) -> Option<CachedRelease> {
    parse_cache(&std::fs::read_to_string(path).ok()?)
}

fn read_cache(path: &std::path::Path) -> Option<String> {
    let entry = read_cached(path)?;
    if now().saturating_sub(entry.stamp) > CACHE_TTL_SECS {
        return None;
    }
    Some(entry.tag)
}

/// A newer version found by a previous check, without using the network.
pub(crate) fn available() -> Option<String> {
    for path in [
        crate::config::system_data_dir().join("latest-release.tsv"),
        cache_file(),
    ] {
        if let Some(tag) = read_cache(&path) {
            let version = tag.trim_start_matches(['v', 'V']).to_owned();
            if super::is_newer(&version, env!("CARGO_PKG_VERSION")) {
                return Some(version);
            }
        }
    }
    None
}

/// Refreshes the cached release when it is stale; used by the service.
pub(crate) fn refresh_if_due() -> Option<String> {
    if let Some(tag) = read_cache(&cache_file())
        .or_else(|| read_cache(&crate::config::system_data_dir().join("latest-release.tsv")))
    {
        return Some(tag);
    }
    latest_release().ok().map(|release| release.tag)
}

/// Latest release with the size of this platform's asset when the API knows it.
pub(super) fn latest_release() -> Result<LatestRelease, String> {
    let cached = read_cached(&cache_file());
    let etag = cached.as_ref().and_then(|entry| entry.etag.as_deref());
    match fetch_api(etag) {
        Ok(ApiReply::Tag { tag, etag, size }) => {
            write_cache(&tag, etag.as_deref(), size);
            Ok(LatestRelease {
                tag,
                asset_size: size,
            })
        }
        Ok(ApiReply::NotModified) => {
            if let Some(entry) = cached {
                write_cache(&entry.tag, entry.etag.as_deref(), entry.size);
                return Ok(LatestRelease {
                    tag: entry.tag,
                    asset_size: entry.size,
                });
            }
            match fetch_api(None) {
                Ok(ApiReply::Tag { tag, etag, size }) => {
                    write_cache(&tag, etag.as_deref(), size);
                    Ok(LatestRelease {
                        tag,
                        asset_size: size,
                    })
                }
                _ => Err("GitHub API returned 304 without a cached release".to_owned()),
            }
        }
        Err(api_error) => match fetch_web_tag() {
            Ok(tag) => {
                write_cache(&tag, None, None);
                Ok(LatestRelease {
                    tag,
                    asset_size: None,
                })
            }
            Err(web_error) => cached
                .map(|entry| LatestRelease {
                    tag: entry.tag,
                    asset_size: entry.size,
                })
                .ok_or_else(|| format!("{api_error}; {web_error}")),
        },
    }
}

fn fetch_api(etag: Option<&str>) -> Result<ApiReply, String> {
    let mut command = Command::new("curl");
    command.args([
        "-sS",
        "-i",
        "--max-time",
        "20",
        "-H",
        "Accept: application/vnd.github+json",
    ]);
    if let Some(etag) = etag {
        command
            .arg("-H")
            .arg(format!("If-None-Match: {}", clean_field(etag)));
    }
    command.args(["-w", &format!("{STATUS_MARK}%{{http_code}}"), API]);
    let output = command
        .output()
        .map_err(|error| format!("cannot run curl: {error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if detail.is_empty() {
            format!("GitHub API request failed ({})", output.status)
        } else {
            format!("GitHub API request failed: {detail}")
        });
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let asset = super::asset_name().ok();
    parse_api_output(&text, asset)
}

fn fetch_web_tag() -> Result<String, String> {
    let output = Command::new("curl")
        .args(["-sS", "-I", "--max-time", "20", WEB_LATEST])
        .output()
        .map_err(|error| format!("cannot run curl: {error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if detail.is_empty() {
            format!("GitHub release redirect failed ({})", output.status)
        } else {
            format!("GitHub release redirect failed: {detail}")
        });
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_location_tag(&text)
        .ok_or_else(|| "GitHub release redirect has no tag location".to_owned())
}

fn parse_api_output(output: &str, asset: Option<&str>) -> Result<ApiReply, String> {
    let (payload, status) = output
        .rsplit_once(STATUS_MARK)
        .ok_or_else(|| "GitHub API response has no status".to_owned())?;
    let status: u16 = status
        .trim()
        .parse()
        .map_err(|_| "GitHub API returned an unreadable status".to_owned())?;
    let (headers, body) = split_headers(payload);
    let etag = header_value(headers, "etag");
    match status {
        200 => {
            let tag =
                extract_tag(body).ok_or_else(|| "the release response has no tag".to_owned())?;
            let size = asset.and_then(|name| asset_size(body, name));
            Ok(ApiReply::Tag { tag, etag, size })
        }
        304 => Ok(ApiReply::NotModified),
        _ => Err(format!("GitHub API returned HTTP {status}")),
    }
}

/// Splits HTTP headers from the body, skipping a proxy's
/// `200 Connection established` block and any interim responses.
fn split_headers(payload: &str) -> (&str, &str) {
    let mut headers = "";
    let mut rest = payload;
    while rest.starts_with("HTTP/") {
        let Some((block, tail)) = split_once_blank_line(rest) else {
            break;
        };
        headers = block;
        rest = tail;
    }
    if headers.is_empty() {
        ("", payload)
    } else {
        (headers, rest)
    }
}

fn split_once_blank_line(text: &str) -> Option<(&str, &str)> {
    if let Some((block, tail)) = text.split_once("\r\n\r\n") {
        return Some((block, tail));
    }
    text.split_once("\n\n")
}

fn header_value(headers: &str, name: &str) -> Option<String> {
    headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.trim().eq_ignore_ascii_case(name) {
            let value = value.trim();
            (!value.is_empty()).then(|| value.to_owned())
        } else {
            None
        }
    })
}

fn extract_tag(text: &str) -> Option<String> {
    let start = text.find("\"tag_name\"")?;
    let rest = &text[start..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

fn asset_size(body: &str, asset: &str) -> Option<u64> {
    let needle = format!("\"{asset}\"");
    let start = body.find(&needle)?;
    let tail = &body[start..];
    let size_at = tail.find("\"size\"")?;
    let after = tail.get(size_at + 6..)?.trim_start().strip_prefix(':')?;
    let digits: String = after
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse::<u64>().ok()
}

fn parse_location_tag(headers: &str) -> Option<String> {
    let location = headers.lines().rev().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case("location")
            .then(|| value.trim().to_owned())
    })?;
    let rest = location.split_once("/tag/")?.1;
    let tag: String = rest
        .chars()
        .take_while(|ch| !matches!(ch, '/' | '?' | '#' | ' ' | '\t' | '\r' | '\n'))
        .collect();
    if tag.is_empty()
        || !tag
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | '+'))
    {
        return None;
    }
    Some(tag)
}

#[cfg(test)]
#[path = "fetch_tests.rs"]
mod tests;
