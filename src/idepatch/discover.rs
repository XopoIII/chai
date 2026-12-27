//! Discovery of the IDE main-process scripts and ASAR archives.

use std::path::{Path, PathBuf};

use super::Target;

const ASAR_CANDIDATES: [&str; 6] = [
    "resources/app.asar",
    "resources/app1.asar",
    "app.asar",
    "app1.asar",
    "Contents/Resources/app.asar",
    "Contents/Resources/app1.asar",
];

const SCRIPT_CANDIDATES: [&str; 9] = [
    "resources/app/out/vs/code/electron-main/main.js",
    "resources/app/out/main.js",
    "Contents/Resources/app/out/vs/code/electron-main/main.js",
    "Contents/Resources/app/out/main.js",
    "out/vs/code/electron-main/main.js",
    "out/main.js",
    "dist/extension.js",
    "out/extension.js",
    "extension.js",
];

/// The install root `path` belongs to, when it is one of the app roots.
pub(super) fn install_root_of(path: &Path) -> Option<PathBuf> {
    let roots = install_roots();
    root_of(path, &roots)
}

/// The first root that contains `path`, comparing resolved forms as well.
pub(super) fn root_of(path: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    roots
        .iter()
        .find(|root| {
            path.starts_with(root)
                || crate::path_resolve::canonicalize(path)
                    .ok()
                    .zip(crate::path_resolve::canonicalize(root).ok())
                    .is_some_and(|(path, root)| path.starts_with(root))
        })
        .cloned()
}

/// Every IDE script or archive chai can find in the install roots.
pub(crate) fn targets() -> Vec<Target> {
    let mut roots = install_roots();
    roots.extend(extension_roots());
    roots.sort();
    roots.dedup();
    let mut seen = std::collections::BTreeSet::new();
    let mut found = Vec::new();
    for root in roots {
        for path in candidates_in(&root) {
            let Ok(metadata) = std::fs::metadata(&path) else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            let resolved =
                crate::path_resolve::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if !seen.insert(resolved.clone()) {
                continue;
            }
            let version = version_of(&resolved);
            found.push(Target {
                path: resolved,
                version,
                size: metadata.len(),
            });
        }
    }
    found
}

/// One install root: its archive (when it is an IDE archive) and loose scripts.
fn candidates_in(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if let Some(asar) = ASAR_CANDIDATES
        .iter()
        .map(|relative| root.join(relative))
        .find(|path| path.is_file())
        && crate::asar::has_ide_entry(&asar) != Some(false)
    {
        found.push(asar);
    }
    for relative in SCRIPT_CANDIDATES {
        let path = root.join(relative);
        if path.is_file() {
            found.push(path);
        }
    }
    for base in ["", "resources/app", "Contents/Resources/app"] {
        let directory = if base.is_empty() {
            root.to_path_buf()
        } else {
            root.join(base)
        };
        let package = directory.join("package.json");
        if !package.is_file() {
            continue;
        }
        for candidate in crate::asar::package_main_candidates(&package) {
            let path = directory.join(candidate);
            if path.is_file() && !found.contains(&path) {
                found.push(path);
            }
        }
    }
    found
}

/// Application roots for the IDE and the app bundle.
fn install_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(windows)]
    {
        for local in crate::users::local_app_data_dirs() {
            let programs = local.join("Programs");
            let Ok(entries) = std::fs::read_dir(&programs) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name.contains("antigravity") {
                    roots.push(entry.path());
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        for base in [PathBuf::from("/Applications")] {
            for name in [
                "Antigravity.app",
                "Antigravity IDE.app",
                "Google Antigravity.app",
            ] {
                let path = base.join(name);
                if path.is_dir() {
                    roots.push(path);
                }
            }
        }
        for home in crate::users::homes() {
            for name in [
                "Antigravity.app",
                "Antigravity IDE.app",
                "Google Antigravity.app",
            ] {
                let path = home.join("Applications").join(name);
                if path.is_dir() {
                    roots.push(path);
                }
            }
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for path in [
            "/opt/antigravity",
            "/opt/Antigravity",
            "/opt/antigravity-ide",
            "/opt/Antigravity IDE",
            "/usr/share/antigravity",
            "/usr/lib/antigravity",
            "/snap/antigravity/current",
            "/snap/antigravity/current/usr/share/antigravity",
            "/var/lib/snapd/snap/antigravity/current",
            "/var/lib/snapd/snap/antigravity/current/usr/share/antigravity",
        ] {
            let path = PathBuf::from(path);
            if path.is_dir() {
                roots.push(path);
            }
        }
        for home in crate::users::homes() {
            for relative in [".local/share/antigravity", ".config/Antigravity"] {
                let path = home.join(relative);
                if path.is_dir() {
                    roots.push(path);
                }
            }
            for name in ["Antigravity", "antigravity", "Antigravity-x64"] {
                let path = home.join("Applications").join(name);
                if path.is_dir() {
                    roots.push(path);
                }
            }
        }
        for root in path_app_roots() {
            if root.is_dir() {
                roots.push(root);
            }
        }
    }
    roots
}

/// Install roots of Antigravity launchers found in `PATH` on Linux.
#[cfg(all(unix, not(target_os = "macos")))]
fn path_app_roots() -> Vec<PathBuf> {
    let Some(path) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    let mut roots = Vec::new();
    for directory in std::env::split_paths(&path) {
        for name in ["antigravity-app", "antigravity", "antigravity-ide"] {
            let candidate = directory.join(name);
            if !candidate.is_file() {
                continue;
            }
            let resolved = crate::path_resolve::canonicalize(&candidate).unwrap_or(candidate);
            if let Some(root) = resolved.parent() {
                roots.push(root.to_path_buf());
            }
        }
    }
    roots
}

/// Antigravity extension folders for VS Code-family editors and remote servers.
fn extension_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for home in crate::users::homes() {
        for editor in [
            ".vscode/extensions",
            ".vscode-insiders/extensions",
            ".vscode-server/extensions",
            ".vscode-server-insiders/extensions",
            ".cursor/extensions",
            ".windsurf/extensions",
            ".vscodium/extensions",
        ] {
            collect_editor_extensions(&home.join(editor), &mut roots);
        }
        for server in [".vscode-server", ".vscode-server-insiders"] {
            let bin = home.join(server).join("bin");
            let Ok(entries) = std::fs::read_dir(bin) else {
                continue;
            };
            for entry in entries.flatten() {
                collect_editor_extensions(&entry.path().join("extensions"), &mut roots);
            }
        }
    }
    roots
}

fn collect_editor_extensions(root: &Path, output: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.contains("antigravity") || name.starts_with("google.antigravity") {
            output.push(entry.path());
        }
    }
}

/// The archive's package version, or `unknown` for loose JavaScript.
fn version_of(path: &Path) -> String {
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("asar"))
    {
        return crate::asar::package_version(path).unwrap_or_else(|| "unknown".to_owned());
    }
    path.parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| {
            let mut parts = name.split('.');
            let major = parts.next();
            let minor = parts.next();
            let patch = parts.next();
            [major, minor, patch].iter().all(|part| {
                part.is_some_and(|value| {
                    !value.is_empty() && value.chars().all(|ch| ch.is_ascii_digit())
                })
            })
        })
        .unwrap_or_else(|| "unknown".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn skips_a_non_ide_app_archive_and_finds_ide_scripts() {
        let root =
            std::env::temp_dir().join(format!("chai-idepatch-discover-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let app_asar = root.join("resources/app.asar");
        fs::create_dir_all(app_asar.parent().expect("parent")).expect("dir");
        let script = root.join("resources/app/out/main.js");
        fs::create_dir_all(script.parent().expect("parent")).expect("dir");
        fs::write(&script, b"resetIsTierGCPTos(), this.isGoogleInternal").expect("script");
        // Minimal ASAR with no IDE entry: header size only and empty files.
        let header = b"{\"files\":{}}";
        let padded = header.len().div_ceil(4) * 4;
        let size = (8 + padded) as u32;
        let mut data = Vec::new();
        for value in [4_u32, size, size - 4, header.len() as u32] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(header);
        data.resize(8 + size as usize, 0);
        fs::write(&app_asar, data).expect("asar");
        let found = candidates_in(&root);
        assert!(found.contains(&script), "{found:?}");
        assert!(!found.contains(&app_asar), "{found:?}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn extension_roots_only_match_antigravity() {
        let home = std::env::temp_dir().join(format!("chai-idepatch-ext-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let wanted = home.join(".vscode/extensions/google.google-antigravity-1.14.0");
        let other = home.join(".vscode/extensions/ms-python.python-2025.0.0");
        fs::create_dir_all(&wanted).expect("dir");
        fs::create_dir_all(&other).expect("dir");
        let mut roots = Vec::new();
        collect_editor_extensions(&home.join(".vscode/extensions"), &mut roots);
        assert_eq!(roots, vec![wanted]);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn finds_a_loose_script_named_by_package_json_main() {
        let root = std::env::temp_dir().join(format!("chai-idepatch-main-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let app = root.join("resources/app");
        fs::create_dir_all(app.join("dist")).expect("dir");
        fs::write(
            app.join("package.json"),
            b"{\"version\":\"2.10.0\",\"main\":\"dist/entry.js\"}",
        )
        .expect("package");
        let script = app.join("dist/entry.js");
        fs::write(&script, b"console.log('entry')").expect("script");
        let found = candidates_in(&root);
        assert!(found.contains(&script), "{found:?}");
        let _ = fs::remove_dir_all(&root);
    }
}
