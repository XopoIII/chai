use super::*;

#[test]
fn an_install_root_owns_only_paths_inside_it() {
    let roots = vec![
        PathBuf::from("/opt/Antigravity"),
        PathBuf::from("/opt/Antigravity IDE"),
    ];
    assert_eq!(
        discover::root_of(Path::new("/opt/Antigravity/resources/app.asar"), &roots),
        Some(PathBuf::from("/opt/Antigravity"))
    );
    assert_eq!(
        discover::root_of(Path::new("/opt/Antigravity IDE/out/main.js"), &roots),
        Some(PathBuf::from("/opt/Antigravity IDE"))
    );
    assert_eq!(
        discover::root_of(Path::new("/opt/Other/resources/app.asar"), &roots),
        None
    );
}

#[test]
#[cfg(unix)]
fn a_failed_ide_apply_leaves_the_copy_stock() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("chai-idepatch-fail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("main.js");
    let original = b"const ok = resetIsTierGCPTos() , this.isGoogleInternal;";
    std::fs::write(&path, original).expect("fixture");
    let target = Target {
        path: path.clone(),
        version: "2.10.0".to_owned(),
        size: original.len() as u64,
    };
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).expect("read-only");
    if std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(dir.join("probe"))
        .is_ok()
    {
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755));
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let error = apply(&target).expect_err("read-only directory must fail");
    assert!(!error.is_empty(), "{error}");
    assert_eq!(state(&path).expect("state"), State::Stock);
    assert_eq!(std::fs::read(&path).expect("copy"), original);
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755));
    let _ = std::fs::remove_dir_all(&dir);
}

fn fixture_asar() -> Vec<u8> {
    let js = b"x(); resetIsTierGCPTos(), this.isGoogleInternal; y()";
    let node = format!("{{\"size\":{},\"offset\":\"0\"}}", js.len());
    let header = "{\"files\":{\"out\":{\"files\":{\"main.js\":NODE}}}}".replace("NODE", &node);
    let padded = header.len().div_ceil(4) * 4;
    let header_size = 8 + padded;
    let mut data = Vec::new();
    for value in [
        4_u32,
        header_size as u32,
        (header_size - 4) as u32,
        header.len() as u32,
    ] {
        data.extend_from_slice(&value.to_le_bytes());
    }
    data.extend_from_slice(header.as_bytes());
    data.resize(8 + header_size, 0);
    data.extend_from_slice(js);
    data
}

#[test]
fn a_loose_script_patches_without_changing_length_and_is_idempotent() {
    let path = Path::new("/tmp/main.js");
    let original = b"const ok = resetIsTierGCPTos() , this.isGoogleInternal;";
    let scan = scan_bytes(path, original).expect("scan");
    assert_eq!(classify(&scan), State::Stock);
    let patched = apply_spans(original.to_vec(), &scan.spans).expect("apply");
    assert_eq!(patched.len(), original.len());
    assert_eq!(
        &patched[..],
        b"const ok = resetIsTierGCPTos() , true                 ;"
    );
    let again = scan_bytes(path, &patched).expect("rescan");
    assert_eq!(again.spans.len(), 0);
    assert_eq!(again.existing, 1);
    assert_eq!(classify(&again), State::Patched);
}

#[test]
fn an_archive_entry_patches_in_place() {
    let path = Path::new("/tmp/app.asar");
    let mut data = fixture_asar();
    let scan = scan_bytes(path, &data).expect("scan");
    assert_eq!(classify(&scan), State::Stock);
    let original_len = data.len();
    for span in &scan.spans {
        let slot = data.get_mut(span.clone()).expect("span");
        slot.fill(b' ');
        slot[..4].copy_from_slice(b"true");
    }
    assert_eq!(data.len(), original_len);
    let again = scan_bytes(path, &data).expect("rescan");
    assert_eq!(classify(&again), State::Patched);
}

#[test]
fn a_partial_copy_reports_partial() {
    let path = Path::new("/tmp/main.js");
    let data =
        b"resetIsTierGCPTos(), true                   ; resetIsTierGCPTos(), this.isGoogleInternal";
    let scan = scan_bytes(path, data).expect("scan");
    assert_eq!(classify(&scan), State::Partial);
    assert_eq!(scan.spans.len(), 1);
    assert_eq!(scan.existing, 1);
}

#[test]
fn an_unrelated_script_is_unsupported() {
    let path = Path::new("/tmp/main.js");
    let scan = scan_bytes(path, b"console.log('nothing here')").expect("scan");
    assert_eq!(classify(&scan), State::Unsupported);
}
