use super::*;

#[test]
fn the_server_install_layout_covers_the_insiders_and_hub_flavours() {
    let bins = installed_server_bins(Path::new("/home/user"));
    assert_eq!(bins.len(), 3);
    assert!(bins[0].ends_with(".antigravity-server/bin"));
    assert!(bins[1].ends_with(".antigravity-server-insiders/bin"));
    assert!(bins[2].ends_with(".antigravity-hub-server/bin"));
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn linux_paths_include_the_snap_mounts() {
    let paths = linux_paths();
    assert!(paths.contains(&PathBuf::from(
        "/snap/antigravity/current/resources/bin/language_server"
    )));
    assert!(paths.contains(&PathBuf::from(
        "/var/lib/snapd/snap/antigravity/current/resources/bin/language_server"
    )));
}

#[test]
fn a_version_directory_names_the_version() {
    let path = Path::new("/home/user/.antigravity-server/bin/2.39.0/language_server");
    assert_eq!(version_of(path), "2.39.0");
    assert_eq!(
        version_of(Path::new("/opt/Antigravity/resources/bin")),
        "unknown"
    );
}

#[test]
fn the_extension_hub_backend_is_a_candidate() {
    let home = Path::new("/home/user");
    let paths = extension_hub_paths(home);
    assert!(paths.contains(&home.join(".gemini/bin/agy")));
    #[cfg(windows)]
    assert!(paths.contains(&home.join(".gemini/bin/agy.exe")));
}

#[test]
fn wsl_home_and_root_candidates_cover_remote_components() {
    let root = std::env::temp_dir().join(format!("chai-wsl-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let user = root.join("home/alice");
    let server_dir = user.join(".antigravity-server/bin/2.43.1");
    let extension_dir = user.join(".vscode-server/extensions/google.google-antigravity-1.20.0/bin");
    let hub_dir = user.join(".gemini/bin");
    for dir in [&server_dir, &extension_dir, &hub_dir] {
        std::fs::create_dir_all(dir).expect("temp dir");
    }
    std::fs::write(server_dir.join("language_server"), b"x").expect("server");
    std::fs::write(extension_dir.join("language_server_linux_x64"), b"x").expect("ext");
    std::fs::write(hub_dir.join("agy"), b"x").expect("hub");

    let found = wsl_root_candidates(&root);
    assert!(
        found.contains(&server_dir.join("language_server")),
        "{found:?}"
    );
    assert!(
        found.contains(&extension_dir.join("language_server_linux_x64")),
        "{found:?}"
    );
    assert!(found.contains(&hub_dir.join("agy")), "{found:?}");
    assert!(
        found.contains(&root.join("opt/antigravity/resources/bin/language_server")),
        "{found:?}"
    );
    assert!(
        found.contains(&root.join("snap/antigravity/current/resources/bin/language_server")),
        "{found:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn extension_and_remote_server_layouts_are_discovered() {
    let home = std::env::temp_dir().join(format!("chai-lspatch-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let local = home.join(".vscode-server/extensions/google.google-antigravity-1.14.0/bin");
    let remote = home.join(".vscode-server/bin/abc123/extensions/antigravity/bin");
    let unrelated = home.join(".vscode/extensions/ms-python.python-2025.0.0/bin");
    for dir in [&local, &remote, &unrelated] {
        std::fs::create_dir_all(dir).expect("temp dir");
    }
    let local_bin = local.join("language_server_linux_x64");
    let remote_bin = remote.join("language_server_linux_arm64");
    std::fs::write(&local_bin, b"x").expect("binary");
    std::fs::write(&remote_bin, b"x").expect("binary");
    std::fs::write(unrelated.join("language_server_linux_x64"), b"x").expect("binary");
    let found = extension_paths(&home);
    assert!(found.contains(&local_bin), "{found:?}");
    assert!(found.contains(&remote_bin), "{found:?}");
    assert!(
        !found.iter().any(|path| path.starts_with(&unrelated)),
        "{found:?}"
    );
    let _ = std::fs::remove_dir_all(&home);
}
