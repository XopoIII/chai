//! Code signatures after a patch.
//!
//! macOS validates an app bundle against `Contents/_CodeSignature/CodeResources`,
//! which seals every resource by hash. Replacing the language server that sits in
//! `Contents/Resources/bin` therefore breaks the bundle's seal even when the
//! binary itself is signed again: Gatekeeper reports the app as damaged, which is
//! worse for the user than the gate the patch removes.
//!
//! The binary is signed ad hoc and the enclosing bundle is re-signed afterwards,
//! which rewrites the seal over the patched resource. `chai doctor` verifies the
//! same seal, so a broken one is reported instead of discovered later.

use std::path::{Path, PathBuf};

/// The `.app` a binary belongs to, when there is one.
pub(crate) fn bundle_root(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|ancestor| {
            ancestor
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(".app"))
        })
        .map(Path::to_path_buf)
}

/// Signs and verifies the staged temporary file before it replaces the target.
///
/// macOS can kill a process that keeps an old signature (or a stale cdhash
/// after an in-place rename), so the new bytes must carry a valid signature
/// while they are still only a temporary file. If signing fails the caller
/// deletes the temporary file and the original binary is untouched.
pub(crate) fn sign_staged(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        clear_quarantine(path);
        if !sign(path) {
            return Err(
                "codesign failed on the staged binary; the original was left untouched".to_owned(),
            );
        }
        if !verify_strict(path) {
            return Err(
                "codesign --verify --strict failed on the staged binary; the original was left \
                 untouched"
                    .to_owned(),
            );
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        Ok(())
    }
}

/// Signs the enclosing `.app` bundle after the binary was replaced.
///
/// The binary was already signed as a staged file. The bundle is verified with
/// `--deep --strict` after signing: a successful `codesign` exit status alone
/// does not prove that the seal covers every changed resource. If signing or
/// verification fails the original binary is put back and the bundle is signed
/// over the restored resource.
pub(crate) fn after_patch(binary: &Path, backup: &Path) -> Result<(), String> {
    let Some(bundle) = bundle_root(binary) else {
        return Ok(());
    };
    if sign(&bundle) && verified(&bundle) {
        return Ok(());
    }
    let _ = std::fs::copy(backup, binary);
    let _ = sign(&bundle);
    Err(format!(
        "cannot re-sign or verify {}; the original binary was restored",
        bundle.display()
    ))
}

/// Signs a binary whose bytes were put back in place.
///
/// Best effort: the restore already worked, and a missing signature is reported
/// by `chai doctor` rather than turned into a second failure here.
pub(crate) fn after_restore(binary: &Path) {
    if !sign(binary) {
        return;
    }
    if let Some(bundle) = bundle_root(binary) {
        let _ = sign(&bundle);
    }
}

/// Re-signs the enclosing bundle after a resource (a script or an archive)
/// was put back, without trying to code-sign the resource file itself.
pub(crate) fn after_resource_restore(resource: &Path) {
    if let Some(bundle) = bundle_root(resource) {
        let _ = sign(&bundle);
    }
}

/// True when macOS accepts the signature of this bundle.
#[cfg(target_os = "macos")]
pub(crate) fn verified(path: &Path) -> bool {
    verification(path).is_ok()
}

/// Other platforms do not seal app bundles; nothing to verify.
#[cfg(not(target_os = "macos"))]
pub(crate) fn verified(_path: &Path) -> bool {
    true
}

/// Checks the bundle seal and names the first reason `codesign` reports.
///
/// `--deep --strict` is what Gatekeeper and the launch services use: it
/// catches a modified `Info.plist` or a sealed resource changed after the
/// bundle was signed, not only a missing signature.
#[cfg(target_os = "macos")]
pub(crate) fn verification(path: &Path) -> Result<(), String> {
    let output = std::process::Command::new(CODESIGN)
        .args(["--verify", "--deep", "--strict"])
        .arg(path)
        .output()
        .map_err(|error| format!("cannot run codesign: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let reason = stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("codesign --verify --deep --strict failed");
    Err(reason.to_owned())
}

#[cfg(target_os = "macos")]
const CODESIGN: &str = "/usr/bin/codesign";
#[cfg(target_os = "macos")]
const XATTR: &str = "/usr/bin/xattr";

#[cfg(target_os = "macos")]
fn clear_quarantine(path: &Path) {
    let _ = std::process::Command::new(XATTR)
        .args(["-dr", "com.apple.quarantine"])
        .arg(path)
        .output();
}

#[cfg(target_os = "macos")]
fn verify_strict(path: &Path) -> bool {
    std::process::Command::new(CODESIGN)
        .args(["--verify", "--strict"])
        .arg(path)
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Signs one path ad hoc, replacing whatever signature it had.
///
/// Never passes `--deep` or `--options runtime` to an outer `.app` bundle:
/// both break bundles that were not signed by the original team.
fn sign(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        clear_quarantine(path);
        std::process::Command::new(CODESIGN)
            .args(["--force", "--sign", "-"])
            .arg(path)
            .output()
            .is_ok_and(|output| output.status.success())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_bundle_around_a_language_server() {
        let path =
            Path::new("/Applications/Antigravity.app/Contents/Resources/bin/language_server");
        assert_eq!(
            bundle_root(path).as_deref(),
            Some(Path::new("/Applications/Antigravity.app"))
        );
    }

    #[test]
    fn a_loose_binary_has_no_bundle() {
        let path = Path::new("/Users/me/.antigravity-server/bin/2.35.0/language_server");
        assert_eq!(bundle_root(path), None);
    }
}
