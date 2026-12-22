use super::*;

#[test]
fn an_existing_update_choice_is_kept_without_a_prompt() {
    let args = Args {
        yes: true,
        ..Args::default()
    };
    assert_eq!(decide_auto_update(&args, true), None);
}

#[test]
fn explicit_update_flags_override_an_existing_choice() {
    let on = Args {
        auto_update: Some(true),
        ..Args::default()
    };
    assert_eq!(decide_auto_update(&on, true), Some(true));
    let off = Args {
        auto_update: Some(false),
        yes: true,
        ..Args::default()
    };
    assert_eq!(decide_auto_update(&off, true), Some(false));
}

#[test]
fn the_elevated_copy_keeps_the_existing_update_setting() {
    let args = Args {
        keep_auto_update: true,
        ..Args::default()
    };
    assert_eq!(decide_auto_update(&args, false), None);
}

#[test]
fn a_fresh_install_with_yes_enables_daily_updates() {
    let args = Args {
        yes: true,
        ..Args::default()
    };
    assert_eq!(decide_auto_update(&args, false), Some(true));
}
