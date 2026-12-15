//! System DNS rules for routed domains: macOS resolver files, Windows NRPT,
//! and Linux split DNS through systemd-resolved.
//!
//! Everything written here is either journaled (macOS, Linux) or tagged with a
//! fixed comment (Windows), so `chai revert` and `chai uninstall` remove it.

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
use std::collections::BTreeSet;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod notify;

#[cfg(target_os = "linux")]
pub(crate) use linux::{
    applied_count, apply, apply_lenient, clear_state, is_root, registered, revert,
};
#[cfg(target_os = "macos")]
pub(crate) use macos::{
    applied_count, apply, apply_lenient, clear_state, is_root, registered, revert,
};

/// Outcome of writing resolver rules.
#[derive(Debug, Default)]
pub(crate) struct Report {
    pub(crate) written: usize,
    pub(crate) skipped: Vec<String>,
}

/// Number of NRPT rules currently managed by chai.
#[cfg(windows)]
pub(crate) fn applied_count() -> usize {
    let script = "@(Get-DnsClientNrptRule | Where-Object { $_.Comment -eq 'chai' }).Count";
    powershell(script)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

/// Number of resolver files currently managed by chai.
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub(crate) fn applied_count() -> usize {
    0
}

#[cfg(windows)]
pub(crate) fn is_root() -> bool {
    crate::service::is_root()
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub(crate) fn is_root() -> bool {
    false
}

#[cfg(windows)]
pub(crate) fn apply(domains: &BTreeSet<String>, _force: bool) -> Result<usize, String> {
    apply_lenient(domains).map(|report| report.written)
}

/// Adds one NRPT rule per domain, replacing any rule chai added before.
#[cfg(windows)]
pub(crate) fn apply_lenient(domains: &BTreeSet<String>) -> Result<Report, String> {
    if domains.is_empty() {
        return Ok(Report::default());
    }
    let list = domains
        .iter()
        .map(|domain| format!("'{domain}'"))
        .collect::<Vec<_>>()
        .join(",");
    let script = format!(
        "$ErrorActionPreference='Stop'; \
Get-DnsClientNrptRule | Where-Object {{ $_.Comment -eq 'chai' }} | Remove-DnsClientNrptRule -Force; \
foreach ($n in @({list})) {{ Add-DnsClientNrptRule -Namespace \".$n\" -NameServers '127.0.0.1' -Comment 'chai' }}"
    );
    powershell(&script)?;
    flush_cache();
    Ok(Report {
        written: domains.len(),
        skipped: Vec::new(),
    })
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub(crate) fn apply(_domains: &BTreeSet<String>, _force: bool) -> Result<usize, String> {
    Err("browser rules need macOS, Windows or systemd-resolved on Linux".to_owned())
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub(crate) fn apply_lenient(_domains: &BTreeSet<String>) -> Result<Report, String> {
    Err("browser rules need macOS, Windows or systemd-resolved on Linux".to_owned())
}

#[cfg(windows)]
pub(crate) fn revert() -> Result<Vec<String>, String> {
    let script = "$r = @(Get-DnsClientNrptRule | Where-Object { $_.Comment -eq 'chai' }); \
$r | Remove-DnsClientNrptRule -Force; \
$r | ForEach-Object { $_.Namespace }";
    let names = powershell(script)?;
    flush_cache();
    Ok(names
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub(crate) fn revert() -> Result<Vec<String>, String> {
    Err("browser rules need macOS, Windows or systemd-resolved on Linux".to_owned())
}

/// Removes the resolver journal directory after a full uninstall.
#[cfg(windows)]
pub(crate) fn clear_state() {}

/// Runs a PowerShell command and returns its trimmed stdout.
#[cfg(windows)]
pub(crate) fn powershell(script: &str) -> Result<String, String> {
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .map_err(|error| format!("cannot run powershell: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(if error.is_empty() {
            "powershell returned an error".to_owned()
        } else {
            error
        })
    }
}

/// Removes the resolver journal directory after a full uninstall.
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub(crate) fn clear_state() {}

/// Returns true when an NRPT rule tagged `chai` covers the domain.
#[cfg(windows)]
pub(crate) fn registered(domain: &str) -> bool {
    let script = format!(
        "$r = @(Get-DnsClientNrptRule | Where-Object {{ $_.Comment -eq 'chai' -and $_.Namespace -eq '.{domain}' }}); \
         if ($r.Count -gt 0) {{ 'yes' }}"
    );
    powershell(&script).is_ok_and(|text| text.trim() == "yes")
}

/// Resolver registration is macOS, Linux or Windows.
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub(crate) fn registered(_domain: &str) -> bool {
    false
}

/// Flushes the system DNS cache where a command exists for it.
pub(crate) fn flush_cache() {
    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        let _ = Command::new("dscacheutil").arg("-flushcache").status();
        let _ = Command::new("killall")
            .args(["-HUP", "mDNSResponder"])
            .status();
    }
    #[cfg(target_os = "linux")]
    {
        use std::process::Command;
        let _ = Command::new("resolvectl").arg("flush-caches").status();
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("ipconfig")
            .arg("/flushdns")
            .status();
        notify::dnscache();
    }
}
