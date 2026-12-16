use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::term::keys::Key;

use super::*;

fn manager() -> Manager {
    Manager {
        path: PathBuf::from("config.conf"),
        relays: vec!["1.1.1.1".to_owned(), "2.2.2.2".to_owned()],
        extras: Vec::new(),
        selected: 0,
        mode: Mode::View,
        message: None,
        probe: None,
        stats: BTreeMap::new(),
        aside: BTreeMap::new(),
        smart_dns: true,
        installed: false,
        active: false,
        timeout: 8,
    }
}

#[test]
fn selecting_and_moving_wraps() {
    let mut manager = manager();
    assert_eq!(manager.handle(Key::Down), Action::None);
    assert_eq!(manager.selected, 1);
    manager.handle(Key::Down);
    assert_eq!(manager.selected, 0);
    manager.handle(Key::Up);
    assert_eq!(manager.selected, 1);
}

#[test]
fn edit_replaces_the_selected_address() {
    let mut manager = manager();
    assert_eq!(manager.handle(Key::Char('e')), Action::None);
    for _ in 0..7 {
        manager.handle(Key::Backspace);
    }
    for character in "3.4.5.6".chars() {
        assert_eq!(manager.handle(Key::Char(character)), Action::None);
    }
    assert_eq!(
        manager.handle(Key::Enter),
        Action::Apply(Change::Replace {
            old: "1.1.1.1".to_owned(),
            new: "3.4.5.6".to_owned(),
        })
    );
}

#[test]
fn input_navigation_edits_in_the_middle() {
    let mut manager = manager();
    manager.handle(Key::Char('a'));
    for character in "3.4.5.6".chars() {
        manager.handle(Key::Char(character));
    }
    manager.handle(Key::Home);
    manager.handle(Key::Right);
    manager.handle(Key::Right);
    manager.handle(Key::Char('9'));
    manager.handle(Key::Delete);
    manager.handle(Key::End);
    manager.handle(Key::Char('7'));
    assert_eq!(
        manager.handle(Key::Enter),
        Action::Apply(Change::Add("3.9.5.67".to_owned()))
    );
}

#[test]
fn invalid_and_duplicate_input_stays_in_the_form() {
    let mut manager = manager();
    manager.handle(Key::Char('a'));
    for character in "1.1.1.1".chars() {
        manager.handle(Key::Char(character));
    }
    assert_eq!(manager.handle(Key::Enter), Action::None);
    assert!(matches!(
        &manager.mode,
        Mode::Input {
            error: Some(error),
            ..
        } if error.contains("already")
    ));
    manager.handle(Key::Home);
    for _ in 0..7 {
        manager.handle(Key::Delete);
    }
    for character in "9.9.9.9".chars() {
        manager.handle(Key::Char(character));
    }
    assert_eq!(
        manager.handle(Key::Enter),
        Action::Apply(Change::Add("9.9.9.9".to_owned()))
    );
}

#[test]
fn delete_requires_confirmation() {
    let mut manager = manager();
    assert_eq!(manager.handle(Key::Char('d')), Action::None);
    assert_eq!(manager.handle(Key::Char('n')), Action::None);
    assert!(matches!(manager.mode, Mode::View));
    manager.handle(Key::Char('d'));
    assert_eq!(
        manager.handle(Key::Char('y')),
        Action::Apply(Change::Remove("1.1.1.1".to_owned()))
    );
}

#[test]
fn escape_cancels_a_form_and_quits_from_the_list() {
    let mut manager = manager();
    manager.handle(Key::Char('a'));
    assert_eq!(manager.handle(Key::Escape), Action::None);
    assert!(matches!(manager.mode, Mode::View));
    assert_eq!(manager.handle(Key::Char('q')), Action::Quit);
    assert_eq!(manager.handle(Key::Left), Action::Quit);
}
