//! Telemetry switches managed by chai for the tools it patches.
//!
//! Codex CLI enforces region on the server, so the only client-side switches
//! worth owning are its analytics, feedback and OTLP exporters. They live in
//! `config.toml` and are turned off by default on install/update; chai records
//! the original file before the first edit so `chai telemetry restore` puts it
//! back byte for byte. Antigravity's CLI and backend read
//! `ANTIGRAVITY_DISABLE_TELEMETRY`, exported by default in chai's managed
//! shell block, WSL block and every child process, together with the standard
//! opt-out variables other CLIs honour.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::sha256::Sha256;

pub(crate) mod toml;

use toml::Setting;

/// Environment switches exported by default to every shell and child process.
pub(crate) const ENV_VARS: &[(&str, &str)] = &[
    ("DO_NOT_TRACK", "1"),
    ("DISABLE_TELEMETRY", "1"),
    ("DISABLE_ERROR_REPORTING", "1"),
    ("OTEL_SDK_DISABLED", "true"),
    ("ANTIGRAVITY_DISABLE_TELEMETRY", "1"),
];

const STANDARD: [Setting; 5] = [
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

/// Disables Statsig feature gates as well; gated features may stop listing.
const STRICT: Setting = Setting {
    table: "features",
    key: "statsig_gates",
    value: "false",
};

/// One row of the Codex telemetry status.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub(crate) label: String,
    pub(crate) actual: Option<String>,
    pub(crate) desired: &'static str,
    pub(crate) ok: bool,
}

/// The telemetry state of the Codex CLI config file.
#[derive(Debug, Clone)]
pub(crate) struct CodexStatus {
    pub(crate) path: PathBuf,
    pub(crate) exists: bool,
    pub(crate) entries: Vec<Entry>,
    pub(crate) standard_off: bool,
    pub(crate) strict_off: bool,
}

#[derive(Debug, Clone)]
struct Record {
    path: PathBuf,
    existed: bool,
    applied: String,
}

fn state_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("telemetry")
}

fn record_path(data_dir: &Path) -> PathBuf {
    state_dir(data_dir).join("codex.record")
}

fn backup_path(data_dir: &Path) -> PathBuf {
    state_dir(data_dir).join("codex-config.toml.bak")
}

fn opt_out_path(data_dir: &Path) -> PathBuf {
    state_dir(data_dir).join("user-opted-out")
}

/// True when the user explicitly restored telemetry and chai should not
/// re-apply its default on the next install, update or repair.
pub(crate) fn opted_out() -> bool {
    opt_out_path(&crate::config::data_dir()).exists()
}

fn mark_opt_out(data_dir: &Path) -> Result<(), String> {
    let marker = opt_out_path(data_dir);
    ensure_parent(&marker)?;
    crate::atomic::write_atomic(&marker, b"1\n")
        .map_err(|error| format!("cannot write {}: {error}", marker.display()))
}

fn hash_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    crate::sha256::hex(&hasher.finalize())
}

fn hash_file(path: &Path) -> Result<String, String> {
    crate::sha256::file_hex(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))
}

/// Codex home: `CODEX_HOME` when set, otherwise `~/.codex`.
pub(crate) fn codex_home() -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .filter(|value| !value.is_empty())
        .map_or_else(|| crate::config::home().join(".codex"), PathBuf::from)
}

pub(crate) fn codex_config_path() -> PathBuf {
    codex_home().join("config.toml")
}

fn required(strict: bool) -> Vec<Setting> {
    let mut settings = STANDARD.to_vec();
    if strict {
        settings.push(STRICT);
    }
    settings
}

fn status_at(config: &Path) -> CodexStatus {
    let (exists, text) = match std::fs::read_to_string(config) {
        Ok(text) => (true, text),
        Err(_) => (false, String::new()),
    };
    let mut entries = Vec::new();
    let mut standard_off = true;
    for setting in required(true) {
        let actual = toml::read(&text, setting.table, setting.key);
        let ok = actual
            .as_ref()
            .is_some_and(|scalar| scalar.label() == toml::parse_scalar(setting.value).label());
        if setting.table != STRICT.table || setting.key != STRICT.key {
            standard_off &= ok;
        }
        entries.push(Entry {
            label: format!("{}.{}", setting.table, setting.key),
            actual: actual.map(|scalar| scalar.label()),
            desired: setting.value,
            ok,
        });
    }
    let strict_off = entries.iter().all(|entry| entry.ok);
    CodexStatus {
        path: config.to_path_buf(),
        exists,
        entries,
        standard_off,
        strict_off,
    }
}

/// Inspects the Codex CLI config without changing it.
pub(crate) fn status() -> CodexStatus {
    status_at(&codex_config_path())
}

fn read_record(path: &Path) -> Result<Record, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let mut target = None;
    let mut existed = None;
    let mut applied = None;
    for line in text.lines() {
        let mut parts = line.split('\t');
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some("path"), Some(value), None, None) => target = Some(PathBuf::from(value)),
            (Some("existed"), Some(value), None, None) => existed = Some(value == "1"),
            (Some("applied"), Some(value), None, None) => applied = Some(value.to_owned()),
            _ => {}
        }
    }
    match (target, existed, applied) {
        (Some(path), Some(existed), Some(applied)) => Ok(Record {
            path,
            existed,
            applied,
        }),
        _ => Err(format!(
            "{} is not a complete telemetry record",
            path.display()
        )),
    }
}

fn write_record(path: &Path, record: &Record) -> Result<(), String> {
    let text = format!(
        "path\t{}\nexisted\t{}\napplied\t{}\n",
        record.path.display(),
        u8::from(record.existed),
        record.applied
    );
    crate::atomic::write_atomic(path, text.as_bytes())
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn ensure_parent(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        crate::config::private_dir(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    Ok(())
}

fn write_config(config: &Path, bytes: &[u8]) -> Result<(), String> {
    ensure_parent(config)?;
    crate::atomic::write_atomic(config, bytes)
        .map_err(|error| format!("cannot write {}: {error}", config.display()))
}

/// Applies the telemetry switches to one Codex config file.
pub(crate) fn off_at(config: &Path, data_dir: &Path, strict: bool) -> Result<String, String> {
    let desired = required(strict);
    let original = match std::fs::read_to_string(config) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(format!("cannot read {}: {error}", config.display())),
    };
    let current = original.clone().unwrap_or_default();
    let already = desired.iter().all(|setting| {
        toml::read(&current, setting.table, setting.key)
            .is_some_and(|scalar| scalar.label() == toml::parse_scalar(setting.value).label())
    });
    if already {
        return Ok(format!(
            "{} already has telemetry disabled{}",
            config.display(),
            if strict { " (strict)" } else { "" }
        ));
    }

    let meta = record_path(data_dir);
    let backup_file = backup_path(data_dir);
    let had_record = meta.exists();
    let record = if had_record {
        let record = read_record(&meta)?;
        if record.path != config {
            return Err(format!(
                "chai's recorded Codex change belongs to {}, not {}",
                record.path.display(),
                config.display()
            ));
        }
        let actual = hash_file(config)?;
        if actual != record.applied {
            return Err(format!(
                "{} changed since chai disabled telemetry; run `chai telemetry restore` \
                 and apply it again",
                config.display()
            ));
        }
        if record.existed && !backup_file.exists() {
            return Err(format!(
                "the original backup {} is missing; refusing to continue",
                backup_file.display()
            ));
        }
        record
    } else {
        if let Some(text) = &original {
            ensure_parent(&backup_file)?;
            crate::atomic::write_atomic(&backup_file, text.as_bytes())
                .map_err(|error| format!("cannot write {}: {error}", backup_file.display()))?;
        } else if backup_file.exists() {
            let _ = std::fs::remove_file(&backup_file);
        }
        Record {
            path: config.to_path_buf(),
            existed: original.is_some(),
            applied: String::new(),
        }
    };

    let updated = toml::apply(&current, &desired)?;
    write_config(config, updated.as_bytes())?;
    let record = Record {
        applied: hash_bytes(updated.as_bytes()),
        ..record
    };
    ensure_parent(&meta)?;
    write_record(&meta, &record)?;
    let backup_note = if record.existed {
        format!(" · backup {}", backup_file.display())
    } else {
        String::new()
    };
    Ok(format!(
        "{} telemetry disabled{}{backup_note}",
        config.display(),
        if strict {
            " (strict · Statsig gates off)"
        } else {
            ""
        }
    ))
}

/// Applies the switches when Codex CLI is present.
///
/// Explicit `chai telemetry off`: clears an earlier opt-out marker and applies
/// the switches even if the user restored telemetry before.
pub(crate) fn off(strict: bool) -> Result<String, String> {
    let config = codex_config_path();
    let home = codex_home();
    if !config.exists() && !home.exists() && crate::provider::which("codex").is_none() {
        return Ok("no Codex CLI installation found; nothing to change".to_owned());
    }
    let data_dir = crate::config::data_dir();
    let marker = opt_out_path(&data_dir);
    if marker.exists() {
        let _ = std::fs::remove_file(&marker);
    }
    off_at(&config, &data_dir, strict)
}

/// Applies the default telemetry-off state unless the user opted back in.
///
/// Called by install, update, patch apply and doctor --fix. The marker is
/// written only by `chai telemetry restore`; `chai uninstall` removes it.
pub(crate) fn ensure_default() -> Result<String, String> {
    if opted_out() {
        return Ok("left enabled by `chai telemetry restore`; run `chai telemetry off` to disable it again".to_owned());
    }
    let config = codex_config_path();
    let home = codex_home();
    if !config.exists() && !home.exists() && crate::provider::which("codex").is_none() {
        return Ok("no Codex CLI installation found; nothing to change".to_owned());
    }
    off_at(&config, &crate::config::data_dir(), false)
}

/// Restores the original Codex config for one config file.
pub(crate) fn restore_at(config: &Path, data_dir: &Path) -> Result<String, String> {
    let meta = record_path(data_dir);
    if !meta.exists() {
        return Ok("no recorded Codex telemetry change; nothing to restore".to_owned());
    }
    let record = read_record(&meta)?;
    if record.path != config {
        return Err(format!(
            "chai's recorded Codex change belongs to {}, not {}",
            record.path.display(),
            config.display()
        ));
    }
    if config.exists() {
        let actual = hash_file(config)?;
        if actual != record.applied {
            return Err(format!(
                "{} changed since chai edited it; the original stays at {}",
                config.display(),
                backup_path(data_dir).display()
            ));
        }
    }
    if record.existed {
        let backup = std::fs::read(backup_path(data_dir)).map_err(|error| {
            format!(
                "cannot read backup {}: {error}",
                backup_path(data_dir).display()
            )
        })?;
        write_config(config, &backup)?;
    } else if config.exists() {
        std::fs::remove_file(config)
            .map_err(|error| format!("cannot remove {}: {error}", config.display()))?;
    }
    let _ = std::fs::remove_file(&meta);
    let _ = std::fs::remove_file(backup_path(data_dir));
    Ok(format!(
        "{} restored to its state before chai disabled telemetry",
        config.display()
    ))
}

/// Restores the Codex config recorded for the current user and remembers the
/// explicit opt-in so later installs and updates keep telemetry on.
pub(crate) fn restore() -> Result<String, String> {
    let data_dir = crate::config::data_dir();
    let message = restore_at(&codex_config_path(), &data_dir)?;
    if message.contains("restored") {
        mark_opt_out(&data_dir)?;
    }
    Ok(message)
}

/// Restores the Codex config recorded for a specific user home during uninstall.
pub(crate) fn restore_for_home(home: &Path) -> Result<String, String> {
    let config = std::env::var_os("CODEX_HOME")
        .filter(|value| !value.is_empty())
        .map_or_else(
            || home.join(".codex").join("config.toml"),
            |value| PathBuf::from(value).join("config.toml"),
        );
    let data_dir = user_data_dir(home);
    let message = restore_at(&config, &data_dir)?;
    let _ = std::fs::remove_file(opt_out_path(&data_dir));
    Ok(message)
}

#[cfg(not(windows))]
fn user_data_dir(home: &Path) -> PathBuf {
    home.join(".local").join("share").join("chai")
}

#[cfg(windows)]
fn user_data_dir(home: &Path) -> PathBuf {
    home.join("AppData").join("Local").join("chai")
}

#[cfg(test)]
#[path = "telemetry_tests.rs"]
mod tests;
