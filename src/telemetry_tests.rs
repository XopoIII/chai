use super::*;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "chai-telemetry-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

#[test]
fn off_then_restore_round_trips_the_original_file() {
    let root = scratch("round-trip");
    let config = root.join(".codex").join("config.toml");
    let data = root.join("data");
    std::fs::create_dir_all(config.parent().expect("parent")).expect("codex dir");
    let original = "# keep me\nmodel = \"gpt-5\"\n[analytics]\nenabled = true\n";
    std::fs::write(&config, original).expect("write config");

    let message = off_at(&config, &data, false).expect("off");
    assert!(message.contains("telemetry disabled"), "{message}");
    let edited = std::fs::read_to_string(&config).expect("read edited");
    assert!(edited.contains("[analytics]\nenabled = false"));
    assert!(edited.contains("[otel]\nexporter = \"none\""));
    assert!(edited.contains("model = \"gpt-5\""));
    assert!(backup_path(&data).exists());

    let status = status_at(&config);
    assert!(status.standard_off);
    assert!(!status.strict_off);

    let restored = restore_at(&config, &data).expect("restore");
    assert!(restored.contains("restored"), "{restored}");
    assert_eq!(
        std::fs::read_to_string(&config).expect("read restored"),
        original
    );
    assert!(!record_path(&data).exists());
    assert!(!backup_path(&data).exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn strict_adds_statsig_gates_and_keeps_the_first_backup() {
    let root = scratch("strict");
    let config = root.join("config.toml");
    let data = root.join("data");
    let original = "model = \"gpt-5\"\n";
    std::fs::write(&config, original).expect("write config");

    off_at(&config, &data, false).expect("off");
    let first = std::fs::read_to_string(&config).expect("first edit");
    let strict = off_at(&config, &data, true).expect("strict");
    assert!(strict.contains("strict"), "{strict}");
    let second = std::fs::read_to_string(&config).expect("second edit");
    assert!(second.contains("[features]\nstatsig_gates = false\n"));
    assert!(second.starts_with(&first));
    assert_eq!(
        std::fs::read_to_string(backup_path(&data)).expect("backup"),
        original
    );

    restore_at(&config, &data).expect("restore");
    assert_eq!(
        std::fs::read_to_string(&config).expect("restored"),
        original
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn off_is_idempotent() {
    let root = scratch("idempotent");
    let config = root.join("config.toml");
    let data = root.join("data");
    off_at(&config, &data, false).expect("first off");
    let after_first = std::fs::read_to_string(&config).expect("read");
    let message = off_at(&config, &data, false).expect("second off");
    assert!(message.contains("already"), "{message}");
    assert_eq!(
        std::fs::read_to_string(&config).expect("read again"),
        after_first
    );
    restore_at(&config, &data).expect("restore");
    assert!(!config.exists());
    assert!(!record_path(&data).exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn external_edits_block_off_and_restore() {
    let root = scratch("external");
    let config = root.join("config.toml");
    let data = root.join("data");
    std::fs::write(&config, "model = \"a\"\n").expect("config");
    off_at(&config, &data, false).expect("off");
    let mut edited = std::fs::read_to_string(&config).expect("read");
    edited.push_str("# user edit\n");
    std::fs::write(&config, &edited).expect("user edit");

    let error = off_at(&config, &data, true).expect_err("refuse off");
    assert!(
        error.contains("changed since chai disabled telemetry"),
        "{error}"
    );
    let error = restore_at(&config, &data).expect_err("refuse restore");
    assert!(error.contains("changed since chai edited it"), "{error}");
    assert!(backup_path(&data).exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn status_reports_partial_and_missing_config() {
    let root = scratch("status");
    let config = root.join("config.toml");
    let status = status_at(&config);
    assert!(!status.exists);
    assert!(!status.standard_off);
    assert!(!status.strict_off);

    std::fs::write(&config, "[analytics]\nenabled = false\n").expect("config");
    let status = status_at(&config);
    assert!(status.exists);
    assert!(!status.standard_off);
    let analytics = status
        .entries
        .iter()
        .find(|entry| entry.label == "analytics.enabled")
        .expect("analytics row");
    assert!(analytics.ok);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn restore_for_home_reads_the_user_data_directory() {
    let root = scratch("home");
    let config = root.join(".codex").join("config.toml");
    let data = user_data_dir(&root);
    std::fs::create_dir_all(config.parent().expect("parent")).expect("dir");
    std::fs::write(&config, "x = 1\n").expect("config");
    off_at(&config, &data, false).expect("off");
    mark_opt_out(&data).expect("marker");
    assert!(opt_out_path(&data).exists());
    let message = restore_for_home(&root).expect("restore");
    assert!(message.contains("restored"), "{message}");
    assert_eq!(
        std::fs::read_to_string(&config).expect("restored"),
        "x = 1\n"
    );
    assert!(!opt_out_path(&data).exists());
    let _ = std::fs::remove_dir_all(&root);
}
