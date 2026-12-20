use super::*;

fn fixture(js: &[u8], integrity: bool, package: &str) -> Vec<u8> {
    let mut script = format!("{{\"size\":{},\"offset\":\"0\"", js.len());
    if integrity {
        script.push_str(",\"integrity\":{\"hash\":\"example\"}");
    }
    script.push('}');
    let package_size = package.len();
    let offset = js.len();
    let package_node = format!("{{\"size\":{package_size},\"offset\":\"{offset}\"}}");
    let header = format!(
        "{{\"files\":{{\"package.json\":{package_node},\"out\":{{\"files\":{{\"main.js\":{script}}}}}}}}}"
    );
    let header_bytes = header.as_bytes();
    let padded = header_bytes.len().div_ceil(4) * 4;
    let header_size = 8 + padded;
    let mut data = Vec::new();
    for value in [
        4_u32,
        header_size as u32,
        (header_size - 4) as u32,
        header_bytes.len() as u32,
    ] {
        data.extend_from_slice(&value.to_le_bytes());
    }
    data.extend_from_slice(header_bytes);
    data.resize(8 + header_size, 0);
    data.extend_from_slice(js);
    data.extend_from_slice(package.as_bytes());
    data
}

#[test]
fn reads_the_package_version_from_the_header() {
    let dir = std::env::temp_dir().join(format!("chai-asar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("app.asar");
    let data = fixture(b"// main", false, "{\"version\":\"2.41.0\"}");
    std::fs::write(&path, data).expect("fixture");
    assert_eq!(package_version(&path).as_deref(), Some("2.41.0"));
    assert_eq!(has_ide_entry(&path), Some(true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ide_scripts_report_ranges_and_integrity() {
    let data = fixture(
        b"resetIsTierGCPTos(), this.isGoogleInternal",
        true,
        "{\"version\":\"2.41.0\"}",
    );
    let scripts = ide_scripts(&data).expect("scripts");
    assert_eq!(scripts.len(), 1);
    assert_eq!(scripts[0].name, "out/main.js");
    assert!(scripts[0].integrity);
    assert_eq!(
        &data[scripts[0].range.clone()],
        b"resetIsTierGCPTos(), this.isGoogleInternal"
    );
}

#[test]
fn a_package_main_entry_is_discovered_and_takes_precedence() {
    let js = b"resetIsTierGCPTos(), this.isGoogleInternal";
    let package = "{\"version\":\"2.42.0\",\"main\":\"dist/main.js\"}";
    let node = format!("{{\"size\":{},\"offset\":\"0\"}}", js.len());
    let package_node = format!("{{\"size\":{},\"offset\":\"{}\"}}", package.len(), js.len());
    let header = format!(
        "{{\"files\":{{\"package.json\":{package_node},\"dist\":{{\"files\":{{\"main.js\":{node}}}}}}}}}"
    );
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
    data.extend_from_slice(package.as_bytes());
    let scripts = ide_scripts(&data).expect("scripts");
    assert_eq!(scripts.len(), 1);
    assert_eq!(scripts[0].name, "dist/main.js");
    assert_eq!(&data[scripts[0].range.clone()], js);
    let dir = std::env::temp_dir().join(format!("chai-asar-main-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("app.asar");
    std::fs::write(&path, &data).expect("fixture");
    assert_eq!(has_ide_entry(&path), Some(true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_dynamic_main_without_the_gate_stays_a_non_ide_archive() {
    let js = b"console.log('separate app')";
    let package = "{\"version\":\"2.42.0\",\"main\":\"dist/main.js\"}";
    let node = format!("{{\"size\":{},\"offset\":\"0\"}}", js.len());
    let package_node = format!("{{\"size\":{},\"offset\":\"{}\"}}", package.len(), js.len());
    let header = format!(
        "{{\"files\":{{\"package.json\":{package_node},\"dist\":{{\"files\":{{\"main.js\":{node}}}}}}}}}"
    );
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
    data.extend_from_slice(package.as_bytes());
    let dir = std::env::temp_dir().join(format!("chai-asar-app-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("app.asar");
    std::fs::write(&path, &data).expect("fixture");
    assert_eq!(has_ide_entry(&path), Some(false));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_traversal_or_empty_main_is_ignored() {
    assert_eq!(
        normalize_main("./dist/main.js").as_deref(),
        Some("dist/main.js")
    );
    assert_eq!(normalize_main("../evil.js"), None);
    assert_eq!(normalize_main(""), None);
}

#[test]
#[ignore = "official fixture; run scripts/verify-upstream-artifacts.py"]
fn official_app_archive_matches_its_pinned_version() {
    let Some(path) = std::env::var_os("CHAI_APP_ASAR_FIXTURE") else {
        assert!(
            std::env::var_os("CHAI_REQUIRE_FIXTURES").is_none(),
            "CHAI_APP_ASAR_FIXTURE is missing"
        );
        return;
    };
    let path = Path::new(&path);
    assert_eq!(has_ide_entry(path), Some(false));
    let expected = std::env::var("CHAI_APP_VERSION").expect("CHAI_APP_VERSION");
    assert_eq!(package_version(path).as_deref(), Some(expected.as_str()));
}

#[test]
fn invalid_archives_are_rejected() {
    assert!(ide_scripts(b"too short").is_err());
    assert!(has_ide_entry(Path::new("/does/not/exist")).is_none());
    assert!(json::parse(b"{\"a\":}").is_err());
}
