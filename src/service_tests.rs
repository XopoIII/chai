use super::*;

#[test]
fn unit_text_names_the_binary() {
    let text = unit_text(Path::new("/opt/chai"));
    assert!(text.contains("/opt/chai"));
    assert!(text.contains("service"));
}
