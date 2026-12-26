use super::*;

const CODEX: &[Setting] = &[
    Setting {
        table: "analytics",
        key: "enabled",
        value: "false",
    },
    Setting {
        table: "otel",
        key: "exporter",
        value: "\"none\"",
    },
    Setting {
        table: "otel",
        key: "trace_exporter",
        value: "\"none\"",
    },
    Setting {
        table: "otel",
        key: "metrics_exporter",
        value: "\"none\"",
    },
    Setting {
        table: "feedback",
        key: "enabled",
        value: "false",
    },
];

#[test]
fn empty_config_gets_the_tables() {
    let edited = apply("", CODEX).expect("edit");
    assert!(edited.contains("[analytics]\nenabled = false\n"));
    assert!(edited.contains("[otel]\nexporter = \"none\"\n"));
    assert!(edited.contains("metrics_exporter = \"none\"\n"));
    assert_eq!(
        read(&edited, "analytics", "enabled"),
        Some(Scalar::Bool(false))
    );
    assert_eq!(
        read(&edited, "otel", "exporter"),
        Some(Scalar::Str("none".into()))
    );
}

#[test]
fn existing_sections_and_comments_are_preserved() {
    let source = "# user config\nmodel = \"gpt-5\"\n\n[analytics]\n# keep this\nenabled = true\n";
    let edited = apply(source, CODEX).expect("edit");
    assert!(edited.contains("# user config\nmodel = \"gpt-5\""));
    assert!(edited.contains("# keep this\nenabled = false\n"));
    assert!(!edited.contains("enabled = true"));
    assert!(edited.contains("[feedback]\nenabled = false\n"));
}

#[test]
fn already_disabled_values_are_not_rewritten() {
    let source = "[analytics]\nenabled = false # default\n[feedback]\nenabled = false\n[otel]\nexporter = 'none'\ntrace_exporter = \"none\"\nmetrics_exporter = \"none\"\n";
    let edited = apply(source, CODEX).expect("edit");
    assert_eq!(edited, source);
}

#[test]
fn dotted_root_keys_are_updated_in_place() {
    let source = "analytics.enabled = true\nfeedback.enabled = true\n";
    let edited = apply(source, CODEX).expect("edit");
    assert!(edited.starts_with("analytics.enabled = false\nfeedback.enabled = false\n"));
    assert!(edited.contains("[otel]\nexporter = \"none\""));
    assert!(edited.contains("trace_exporter = \"none\""));
    assert!(!edited.contains("[analytics]"));
    assert!(!edited.contains("otel.exporter"));
    assert_eq!(
        read(&edited, "feedback", "enabled"),
        Some(Scalar::Bool(false))
    );
}

#[test]
fn inline_tables_are_refused() {
    let error = apply("analytics = { enabled = true }\n", CODEX).expect_err("refuse");
    assert!(error.contains("inline table"), "{error}");
}

#[test]
fn duplicate_tables_are_refused() {
    let error = apply(
        "[otel]\nexporter = \"none\"\n[otel]\ntrace_exporter = \"none\"\n",
        CODEX,
    )
    .expect_err("refuse");
    assert!(error.contains("more than once"), "{error}");
}

#[test]
fn crlf_line_endings_are_kept() {
    let source = "[analytics]\r\nenabled = true\r\n";
    let edited = apply(source, CODEX).expect("edit");
    assert!(edited.starts_with("[analytics]\r\nenabled = false\r\n"));
    assert!(edited.contains("[feedback]\r\nenabled = false\r\n"));
}
