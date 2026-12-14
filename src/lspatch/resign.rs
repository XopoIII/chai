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

/// Signs the binary and, when it lives in a bundle, the bundle itself.
///
/// A failed bundle signature puts the original bytes back: they still carry the
/// signature Google shipped, so the untouched seal inside the bundle is valid
/// again and the app starts as it did before.
pub(crate) fn after_patch(binary: &Path, backup: &Path) -> Result<(), String> {
    if !sign(binary) {
        let _ = std::fs::copy(backup, binary);
        return Err("codesign failed; the original binary was restored".to_owned());
    }
    let Some(bundle) = bundle_root(binary) else {
        return Ok(());
    };
    if sign(&bundle) {
        return Ok(());
    }
    let _ = std::fs::copy(backup, binary);
    Err(format!(
        "cannot re-sign {}; the original binary was restored",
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

/// True when macOS accepts the signature of this bundle.
pub(crate) fn verified(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new(CODESIGN)
            .args(["--verify", "--deep"])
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

#[cfg(target_os = "macos")]
const CODESIGN: &str = "/usr/bin/codesign";

/// Signs one path ad hoc, replacing whatever signature it had.
fn sign(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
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
