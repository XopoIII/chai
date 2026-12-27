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

/// Builds a command for Windows PowerShell 5.1 with a clean module path.
///
/// A PowerShell 7 parent exports `PSModulePath` pointing at modules built for
/// .NET Core. Windows PowerShell 5.1 then tries to load that
/// `Microsoft.PowerShell.Security` and cannot run `Get-AuthenticodeSignature`.
/// Removing the variable lets 5.1 build its own module path.
#[cfg(windows)]
pub(crate) fn powershell_command() -> std::process::Command {
    let mut command = if let Some(root) = std::env::var_os("SystemRoot") {
        let candidate = std::path::PathBuf::from(root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if candidate.is_file() {
            std::process::Command::new(candidate)
        } else {
            crate::provider::system_command("powershell")
        }
    } else {
        crate::provider::system_command("powershell")
    };
    command.env_remove("PSModulePath");
    command
}

/// Runs a PowerShell command and returns its trimmed stdout.
#[cfg(windows)]
pub(crate) fn powershell(script: &str) -> Result<String, String> {
    let output = powershell_command()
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
        let _ = crate::provider::system_command("ipconfig")
            .arg("/flushdns")
            .status();
        notify::dnscache();
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    const CHILD: &str = "CHAI_TEST_PS_MODULE_PATH_CHILD";

    #[test]
    fn powershell_ignores_an_inherited_powershell_7_module_path() {
        if std::env::var_os(CHILD).is_some() {
            return;
        }
        let root = std::env::temp_dir().join(format!("chai-ps-poison-{}", std::process::id()));
        let module = root.join("Microsoft.PowerShell.Security");
        std::fs::create_dir_all(&module).unwrap();
        std::fs::write(
            module.join("Microsoft.PowerShell.Security.psd1"),
            "@{ ModuleVersion = '7.0.0.0'; CompatiblePSEditions = @('Core'); \
             CmdletsToExport = @('Get-AuthenticodeSignature'); NestedModules = 'Missing.dll' }",
        )
        .unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "resolver::tests::a_clean_powershell_reads_a_signature",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("PSModulePath", &root)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "child failed:\n{stdout}\n{stderr}"
        );
    }

    #[test]
    fn a_clean_powershell_reads_a_signature() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        let script = "$sig = Get-AuthenticodeSignature -LiteralPath \"$env:SystemRoot\\System32\\notepad.exe\"; \
                      if ($sig -and $sig.Status -eq 'Valid') { 'valid' } else { 'invalid' }";
        let output = powershell(script).expect("powershell must run");
        assert_eq!(output.trim(), "valid");
    }
}
