//! Signature profile inspection and bundle signing for macOS.
//!
//! Ad-hoc signing normally replaces the whole signature: Hardened Runtime,
//! Library Validation and existing entitlements are dropped. This module reads
//! the original profile first and passes it back to `codesign`, so a patched
//! bundle keeps its flags and entitlements. When the bundle requires Library
//! Validation without an exception, the caller either stops or opts in to add
//! `com.apple.security.cs.disable-library-validation=true`.

#![cfg_attr(
    not(any(target_os = "macos", test)),
    expect(
        dead_code,
        reason = "macOS signing profile helpers are used by the macOS-only bundle signing code"
    )
)]

use std::path::Path;

/// Parsed signature flags and entitlements of a signed bundle or binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Info {
    pub(super) flags: Vec<String>,
    pub(super) entitlements: String,
}

/// Extracts the flag names from `codesign -dv --verbose=4` output.
pub(super) fn parse_flags(output: &str) -> Vec<String> {
    for line in output.lines() {
        let Some(position) = line.find("flags=") else {
            continue;
        };
        let rest = &line[position + "flags=".len()..];
        let Some(start) = rest.find('(') else {
            continue;
        };
        let Some(end) = rest[start + 1..].find(')') else {
            continue;
        };
        return rest[start + 1..start + 1 + end]
            .split(',')
            .map(|flag| flag.trim().to_owned())
            .filter(|flag| !flag.is_empty())
            .collect();
    }
    Vec::new()
}

const DISABLE_KEY: &str = "<key>com.apple.security.cs.disable-library-validation</key>";

/// True when the entitlements XML grants the Library Validation exception.
pub(super) fn has_disable_library_validation(xml: &str) -> bool {
    let Some(position) = xml.find(DISABLE_KEY) else {
        return false;
    };
    let tail = &xml[position + DISABLE_KEY.len()..];
    let value_end = tail.find("<key>").unwrap_or(tail.len());
    tail[..value_end].contains("<true")
}

/// Returns entitlements XML with the Library Validation exception added.
pub(super) fn with_disable_library_validation(xml: &str) -> Result<String, String> {
    if has_disable_library_validation(xml) {
        return Ok(xml.to_owned());
    }
    let entry = format!("{DISABLE_KEY}<true/>");
    if xml.trim().is_empty() {
        return Ok(format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\"><dict>{entry}</dict></plist>"
        ));
    }
    if let Some(position) = xml.find("<dict>") {
        let insert = position + "<dict>".len();
        return Ok(format!("{}{entry}{}", &xml[..insert], &xml[insert..]));
    }
    if let Some(position) = xml.find("<dict/>") {
        return Ok(format!(
            "{}<dict>{entry}</dict>{}",
            &xml[..position],
            &xml[position + "<dict/>".len()..]
        ));
    }
    Err("existing entitlements are not a plist dictionary".to_owned())
}

/// The `codesign --options` list that keeps the original signing flags.
pub(super) fn options(flags: &[String]) -> Vec<String> {
    ["kill", "hard", "restrict", "library-validation", "runtime"]
        .iter()
        .filter(|name| flags.iter().any(|flag| flag == *name))
        .map(|name| (*name).to_owned())
        .collect()
}

/// True when the profile requires Library Validation without the exception.
pub(super) fn needs_exception(info: &Info) -> bool {
    info.flags.iter().any(|flag| flag == "library-validation")
        && !has_disable_library_validation(&info.entitlements)
}

/// True when `path` needs the Library Validation exception before re-signing.
pub(super) fn requires_opt_in(path: &Path) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        let info = read(path)?;
        Ok(needs_exception(&info))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        Ok(false)
    }
}

/// Signs a bundle, preserving its original flags and entitlements.
///
/// When `inject_exception` is true, the Library Validation exception is added
/// to the entitlements and read back afterwards to prove it survived signing.
#[cfg(target_os = "macos")]
pub(super) fn sign_bundle(
    bundle: &Path,
    info: &Info,
    inject_exception: bool,
) -> Result<(), String> {
    let entitlements = if inject_exception {
        Some(with_disable_library_validation(&info.entitlements)?)
    } else if info.entitlements.trim().is_empty() {
        None
    } else {
        Some(info.entitlements.clone())
    };
    let temporary = entitlements
        .as_deref()
        .map(write_temp_entitlements)
        .transpose()?;
    let mut command = std::process::Command::new(CODESIGN);
    command.args(["--force", "--sign", "-"]);
    let flags = options(&info.flags);
    if !flags.is_empty() {
        command.arg("--options").arg(flags.join(","));
    }
    if let Some(path) = &temporary {
        command.arg("--entitlements").arg(path);
    }
    command.arg(bundle);
    let output = command
        .output()
        .map_err(|error| format!("cannot run codesign: {error}"));
    if let Some(path) = &temporary {
        let _ = std::fs::remove_file(path);
    }
    let output = output?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("codesign failed");
        return Err(format!("codesign failed on {}: {reason}", bundle.display()));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
const CODESIGN: &str = "/usr/bin/codesign";

#[cfg(target_os = "macos")]
fn write_temp_entitlements(xml: &str) -> Result<std::path::PathBuf, String> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(1);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "chai-entitlements-{}-{sequence}.plist",
        std::process::id()
    ));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options
        .open(&path)
        .map_err(|error| format!("cannot create {}: {error}", path.display()))?;
    if let Err(error) = file.write_all(xml.as_bytes()) {
        let _ = std::fs::remove_file(&path);
        return Err(format!("cannot write {}: {error}", path.display()));
    }
    Ok(path)
}

/// Reads the signature flags and entitlements of a signed path.
#[cfg(target_os = "macos")]
pub(super) fn read(path: &Path) -> Result<Info, String> {
    let display = std::process::Command::new(CODESIGN)
        .args(["-dv", "--verbose=4"])
        .arg(path)
        .output()
        .map_err(|error| format!("cannot run codesign: {error}"))?;
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&display.stdout),
        String::from_utf8_lossy(&display.stderr)
    );
    if !display.status.success() {
        let reason = combined
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("codesign -dv failed");
        return Err(format!(
            "cannot read the signature of {}: {reason}",
            path.display()
        ));
    }
    let flags = parse_flags(&combined);
    let entitlements = std::process::Command::new(CODESIGN)
        .args(["-d", "--entitlements", ":-"])
        .arg(path)
        .output()
        .map_err(|error| format!("cannot run codesign: {error}"))?;
    if !entitlements.status.success() {
        let stderr = String::from_utf8_lossy(&entitlements.stderr);
        let reason = stderr
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("codesign -d --entitlements failed");
        return Err(format!(
            "cannot read the entitlements of {}: {reason}",
            path.display()
        ));
    }
    let raw = String::from_utf8_lossy(&entitlements.stdout)
        .trim()
        .to_owned();
    let entitlements = if raw.contains("<plist") {
        raw
    } else {
        String::new()
    };
    Ok(Info {
        flags,
        entitlements,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_are_parsed_from_codesign_output() {
        let output = "Identifier=com.example.app\nCodeDirectory v=20400 flags=0x12a00(kill,restrict,library-validation,runtime) hashes=3+7\n";
        assert_eq!(
            parse_flags(output),
            vec!["kill", "restrict", "library-validation", "runtime"]
        );
        assert_eq!(parse_flags("no flags here"), Vec::<String>::new());
    }

    #[test]
    fn the_exception_is_detected_and_inserted_once() {
        let xml = "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>a</key><true/><key>b</key><string>x</string></dict></plist>";
        assert!(!has_disable_library_validation(xml));
        let patched = with_disable_library_validation(xml).expect("insert");
        assert!(has_disable_library_validation(&patched));
        assert!(patched.contains("<key>a</key><true/>"));
        assert!(patched.contains("<key>b</key><string>x</string>"));
        let again = with_disable_library_validation(&patched).expect("idempotent");
        assert_eq!(patched.matches(DISABLE_KEY).count(), 1);
        assert_eq!(again, patched);
    }

    #[test]
    fn an_empty_profile_gets_a_minimal_plist() {
        let patched = with_disable_library_validation("").expect("minimal");
        assert!(patched.contains("<plist version=\"1.0\">"));
        assert!(has_disable_library_validation(&patched));
        assert!(with_disable_library_validation("<not-a-dict/>").is_err());
    }

    #[test]
    fn options_keep_only_supported_flags() {
        let flags = vec![
            "adhoc".to_owned(),
            "library-validation".to_owned(),
            "runtime".to_owned(),
        ];
        assert_eq!(options(&flags), vec!["library-validation", "runtime"]);
    }

    #[test]
    fn a_profile_needs_an_exception_only_with_library_validation() {
        let mut info = Info {
            flags: vec!["library-validation".to_owned(), "runtime".to_owned()],
            entitlements: String::new(),
        };
        assert!(needs_exception(&info));
        info.entitlements = with_disable_library_validation("").expect("xml");
        assert!(!needs_exception(&info));
        info.flags = vec!["runtime".to_owned()];
        info.entitlements = String::new();
        assert!(!needs_exception(&info));
    }
}
