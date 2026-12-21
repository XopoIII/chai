//! Code signatures after a patch.
//!
//! macOS validates an app bundle against `Contents/_CodeSignature/CodeResources`,
//! which seals every resource by hash. Replacing the language server that sits in
//! `Contents/Resources/bin` therefore breaks the bundle's seal even when the
//! binary itself is signed again: Gatekeeper reports the app as damaged, which is
//! worse for the user than the gate the patch removes.
//!
//! The binary is signed ad hoc and the enclosing bundle is re-signed afterwards,
//! which rewrites the seal over the patched resource. The bundle keeps its
//! original signing flags and entitlements. When it requires Library Validation
//! without the exception, ad-hoc signing would drop the Team ID and may stop the
//! app from launching, so the patch refuses unless the user explicitly passes
//! `--macos-disable-library-validation`. `chai doctor` verifies the same seal,
//! so a broken one is reported instead of discovered later.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

mod profile;

/// Set once from the command line; macOS only.
static ALLOW_DISABLE_LIBRARY_VALIDATION: AtomicBool = AtomicBool::new(false);

/// Records `--macos-disable-library-validation` for this process.
pub(crate) fn set_allow_disable_library_validation(allow: bool) {
    ALLOW_DISABLE_LIBRARY_VALIDATION.store(allow, Ordering::Relaxed);
}

fn allow_disable_library_validation() -> bool {
    ALLOW_DISABLE_LIBRARY_VALIDATION.load(Ordering::Relaxed)
}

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

/// Checks the enclosing bundle before any byte is written.
///
/// Fails when the bundle requires Library Validation without the exception and
/// the user did not opt in, and also when the signature cannot be read.
pub(crate) fn preflight(target: &Path) -> Result<(), String> {
    let Some(bundle) = bundle_root(target) else {
        return Ok(());
    };
    let needs_exception = profile::requires_opt_in(&bundle)
        .map_err(|error| format!("{error}; the patch was not applied"))?;
    if needs_exception && !allow_disable_library_validation() {
        return Err(format!(
            "{} requires Library Validation; ad-hoc signing drops the Team ID and the app \
             may not launch. Re-run with --macos-disable-library-validation to add the \
             exception only to this app's main executable",
            bundle.display()
        ));
    }
    Ok(())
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
        if !sign_binary(path) {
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
    if sign_bundle(&bundle).is_ok() && verified(&bundle) {
        return Ok(());
    }
    let _ = std::fs::copy(backup, binary);
    let _ = sign_bundle(&bundle);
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
    if let Some(bundle) = bundle_root(binary) {
        if verified(&bundle) {
            return;
        }
        let _ = sign_binary(binary);
        let _ = sign_bundle(&bundle);
        return;
    }
    let _ = sign_binary(binary);
}

/// Re-signs the enclosing bundle after a resource (a script or an archive)
/// was put back, without trying to code-sign the resource file itself.
pub(crate) fn after_resource_restore(resource: &Path) {
    if let Some(bundle) = bundle_root(resource) {
        if verified(&bundle) {
            return;
        }
        let _ = sign_bundle(&bundle);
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

/// Signs one standalone path ad hoc, replacing whatever signature it had.
#[cfg(target_os = "macos")]
fn sign_binary(path: &Path) -> bool {
    clear_quarantine(path);
    std::process::Command::new(CODESIGN)
        .args(["--force", "--sign", "-"])
        .arg(path)
        .output()
        .is_ok_and(|output| output.status.success())
}

#[cfg(not(target_os = "macos"))]
fn sign_binary(_path: &Path) -> bool {
    true
}

/// Re-signs a bundle, keeping its flags and entitlements.
#[cfg(target_os = "macos")]
fn sign_bundle(bundle: &Path) -> Result<(), String> {
    clear_quarantine(bundle);
    let info = profile::read(bundle)?;
    let inject = profile::needs_exception(&info);
    if inject && !allow_disable_library_validation() {
        return Err(format!(
            "{} requires Library Validation; re-run with --macos-disable-library-validation",
            bundle.display()
        ));
    }
    profile::sign_bundle(bundle, &info, inject)?;
    if inject {
        let after = profile::read(bundle)?;
        if !profile::has_disable_library_validation(&after.entitlements) {
            return Err(format!(
                "codesign did not keep the library-validation exception in {}",
                bundle.display()
            ));
        }
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn sign_bundle(_bundle: &Path) -> Result<(), String> {
    Ok(())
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

    #[cfg(target_os = "macos")]
    #[test]
    fn a_library_validation_bundle_needs_opt_in_and_keeps_its_entitlements() {
        let root = std::env::temp_dir().join(format!(
            "chai-resign-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos())
        ));
        let app = root.join("Test.app");
        let macos = app.join("Contents/MacOS");
        std::fs::create_dir_all(&macos).expect("app dir");
        std::fs::copy("/bin/echo", macos.join("Test")).expect("copy executable");
        std::fs::write(
            app.join("Contents/Info.plist"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\"              \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n             <plist version=\"1.0\"><dict>\
             <key>CFBundleExecutable</key><string>Test</string>\
             <key>CFBundleIdentifier</key><string>com.example.test</string>\
             <key>CFBundlePackageType</key><string>APPL</string>\
             </dict></plist>",
        )
        .expect("info plist");
        let entitlements = root.join("ent.plist");
        std::fs::write(
            &entitlements,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\"              \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n             <plist version=\"1.0\"><dict>\
             <key>com.apple.security.cs.allow-jit</key><true/>\
             <key>com.example.keep</key><string>yes</string>\
             </dict></plist>",
        )
        .expect("entitlements");
        let status = std::process::Command::new(CODESIGN)
            .args(["--force", "--sign", "-", "--entitlements"])
            .arg(&entitlements)
            .args(["--options", "runtime,library-validation"])
            .arg(&app)
            .status()
            .expect("initial codesign");
        assert!(status.success());
        let binary = macos.join("Test");
        set_allow_disable_library_validation(false);
        let refused = preflight(&binary).expect_err("opt-in is required");
        assert!(
            refused.contains("--macos-disable-library-validation"),
            "{refused}"
        );
        set_allow_disable_library_validation(true);
        preflight(&binary).expect("opt-in allows the patch");
        sign_bundle(&app).expect("re-sign with exception");
        let info = profile::read(&app).expect("read back");
        assert!(info.flags.iter().any(|flag| flag == "runtime"));
        assert!(info.flags.iter().any(|flag| flag == "library-validation"));
        assert!(profile::has_disable_library_validation(&info.entitlements));
        assert!(
            info.entitlements
                .contains("com.apple.security.cs.allow-jit")
        );
        assert!(info.entitlements.contains("com.example.keep"));
        assert!(verified(&app));
        set_allow_disable_library_validation(false);
        let _ = std::fs::remove_dir_all(&root);
    }
}
