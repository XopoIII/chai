use super::*;

#[test]
fn the_binary_about_to_be_replaced_is_kept_next_to_it() {
    let dir = std::env::temp_dir().join(format!("chai-previous-{}", std::process::id()));
    assert!(std::fs::create_dir_all(&dir).is_ok());
    let target = dir.join("chai-test");
    assert!(std::fs::write(&target, b"old").is_ok());
    assert!(keep_previous(&target).is_ok());
    let previous = dir.join("chai-test.previous");
    assert_eq!(std::fs::read(&previous).ok(), Some(b"old".to_vec()));
    let _ = std::fs::remove_file(&target);
    let _ = std::fs::remove_file(&previous);
    let _ = std::fs::remove_dir(&dir);
}
