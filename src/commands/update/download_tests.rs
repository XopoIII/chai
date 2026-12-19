use super::*;

#[test]
fn the_staging_directory_is_private_and_unique() {
    let first = temp_update_dir().expect("first staging directory");
    let second = temp_update_dir().expect("second staging directory");
    assert_ne!(first.path(), second.path());
    assert!(first.path().is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(first.path())
            .expect("staging metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
    }
    let owned = first.path().to_path_buf();
    drop(first);
    assert!(!owned.exists());
}

#[test]
fn verify_refuses_a_wrong_size_before_hashing() {
    let dir = temp_update_dir().expect("staging directory");
    let archive = dir.path().join("asset.tar.gz");
    assert!(std::fs::write(&archive, b"12345").is_ok());
    let error = verify(dir.path(), "asset.tar.gz", &archive, Some(4)).expect_err("size mismatch");
    assert!(error.contains("size mismatch"), "{error}");
}

#[test]
fn reads_checksum_lines_with_or_without_binary_star() {
    let text = "aaaa file.tar.gz\nbbbb *chai-linux-x86_64.tar.gz\n";
    assert_eq!(parse_checksum(text, "file.tar.gz").as_deref(), Some("aaaa"));
    assert_eq!(
        parse_checksum(text, "chai-linux-x86_64.tar.gz").as_deref(),
        Some("bbbb")
    );
    assert_eq!(parse_checksum(text, "missing"), None);
}
