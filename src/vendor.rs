//! Vendor signature checks before a stock binary is modified.
//!
//! A patched copy can match the gate literals by name, but only an official
//! build should be rewritten. macOS checks Google's team identifier, Windows
//! asks Authenticode for a valid signer subject, and Linux requires an ELF Go
//! binary carrying the Go build-info marker. Unsupported platforms fail closed.

use std::path::Path;

#[cfg(any(target_os = "macos", test))]
const GOOGLE_TEAM_ID: &str = "TeamIdentifier=EQHXZ8M8AV";

/// Verifies that `path`/`data` look like an official stock binary.
///
/// The container decides the check first, because a Windows host also patches
/// ELF language servers inside WSL and a macOS host only sees Mach-O images.
pub(crate) fn verify(path: &Path, data: &[u8]) -> Result<(), String> {
    if data.starts_with(b"\x7fELF") {
        return if is_verified_go_elf(data) {
            Ok(())
        } else {
            Err(format!(
                "{} is not a Go ELF binary; it was left untouched",
                path.display()
            ))
        };
    }
    let _ = crate::inspect::cached("vendor", path, || {
        verify_native(path)?;
        Ok("ok".to_owned())
    })?;
    Ok(())
}

fn verify_native(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        verify_macos(path)
    }
    #[cfg(windows)]
    {
        verify_windows(path)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Err(format!(
            "{} is not an ELF binary; it was left untouched",
            path.display()
        ))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err("vendor signature verification is not supported on this platform".to_owned())
    }
}

#[cfg(target_os = "macos")]
fn verify_macos(path: &Path) -> Result<(), String> {
    let verify = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict", "--"])
        .arg(path)
        .output()
        .map_err(|error| format!("cannot run codesign: {error}"))?;
    if !verify.status.success() {
        return Err(format!(
            "{} does not carry a valid code signature; left untouched",
            path.display()
        ));
    }
    let details = std::process::Command::new("/usr/bin/codesign")
        .args(["-dv", "--verbose=2", "--"])
        .arg(path)
        .output()
        .map_err(|error| format!("cannot run codesign: {error}"))?;
    if !details.status.success() {
        return Err(format!(
            "{} signature details are unavailable; left untouched",
            path.display()
        ));
    }
    let stderr = String::from_utf8_lossy(&details.stderr);
    let stdout = String::from_utf8_lossy(&details.stdout);
    if codesign_output_has_google_team_id(&stderr, &stdout) {
        Ok(())
    } else {
        Err(format!(
            "{} is not signed by Google; left untouched",
            path.display()
        ))
    }
}

#[cfg(any(target_os = "macos", test))]
fn codesign_output_has_google_team_id(stderr: &str, stdout: &str) -> bool {
    stderr
        .lines()
        .chain(stdout.lines())
        .any(|line| line.trim() == GOOGLE_TEAM_ID)
}

#[cfg(windows)]
fn verify_windows(path: &Path) -> Result<(), String> {
    let Some(path_str) = path.to_str() else {
        return Err("binary path is not valid UTF-8".to_owned());
    };
    if path_str.chars().any(|ch| matches!(ch, '\0' | '\r' | '\n')) {
        return Err("binary path contains an unsafe character".to_owned());
    }
    let escaped = path_str.replace('\'', "''");
    let script = format!(
        "$sig = Get-AuthenticodeSignature -LiteralPath '{escaped}'; \
         if ($sig -and $sig.Status -eq 'Valid' -and $sig.SignerCertificate) {{ \
             Write-Output $sig.SignerCertificate.Subject \
         }}"
    );
    let output = crate::resolver::powershell(&script)
        .map_err(|error| format!("cannot verify the Windows signature: {error}"))?;
    if output
        .lines()
        .any(|line| subject_has_google_llc_cn(line.trim()))
    {
        Ok(())
    } else {
        Err(format!(
            "{} does not carry a valid Google Authenticode signature; left untouched",
            path.display()
        ))
    }
}

#[cfg(any(windows, test))]
fn subject_has_google_llc_cn(subject: &str) -> bool {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut escaped = false;
    for ch in subject.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => parts.push(std::mem::take(&mut current)),
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts.into_iter().any(|rdn| {
        rdn.trim().split_once('=').is_some_and(|(key, value)| {
            key.trim().eq_ignore_ascii_case("CN") && value.trim() == "Google LLC"
        })
    })
}

fn is_verified_go_elf(data: &[u8]) -> bool {
    const MARKER: &[u8] = b"\xff Go buildinf:";
    data.starts_with(b"\x7fELF") && data.windows(MARKER.len()).any(|window| window == MARKER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_google_signer_subjects_with_quotes_and_commas() {
        assert!(subject_has_google_llc_cn(
            "CN=Google LLC, O=Google LLC, L=Mountain View, S=California, C=US"
        ));
        assert!(subject_has_google_llc_cn(
            "O=\"Example, Inc.\", CN=\"Google LLC\""
        ));
        assert!(!subject_has_google_llc_cn("CN=Not Google LLC, O=Example"));
        assert!(!subject_has_google_llc_cn(""));
    }

    #[test]
    fn recognizes_the_google_team_identifier_only_as_a_whole_line() {
        assert!(codesign_output_has_google_team_id(
            "TeamIdentifier=EQHXZ8M8AV\n",
            ""
        ));
        assert!(!codesign_output_has_google_team_id(
            "TeamIdentifier=OTHER\n",
            "TeamIdentifier=EQHXZ8M8AV-x"
        ));
    }

    #[test]
    fn an_elf_without_go_build_info_is_not_a_vendor_build() {
        let mut data = b"\x7fELF".to_vec();
        data.extend_from_slice(b"\xff Go buildinf:");
        assert!(is_verified_go_elf(&data));
        assert!(!is_verified_go_elf(b"\x7fELFplain"));
        assert!(!is_verified_go_elf(b"MZ\xff Go buildinf:"));
    }
}
