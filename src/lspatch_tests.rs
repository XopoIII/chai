use std::time::SystemTime;

use super::store::{Backup, select_stock};
use super::*;
use crate::sha256;

#[test]
fn the_rename_keeps_every_offset_and_reverses_exactly() {
    let sample = b"xxineligiblexxineligibleTiersxxineligible_tiersxx".to_vec();
    let patched = replace_all(&sample);
    assert_eq!(patched.len(), sample.len());
    assert!(!patched.windows(STOCK.len()).any(|w| w == STOCK));
    assert!(patched.windows(PATCHED.len()).any(|w| w == PATCHED));
    assert_eq!(unreplace_all(&patched), sample);
}

#[test]
fn every_gate_literal_is_renamed_without_changing_length() {
    for pair in PAIRS {
        assert_eq!(pair.from.len(), pair.to.len());
        assert_ne!(pair.from, pair.to);
    }
}

#[test]
fn the_license_gate_is_renamed_with_the_same_length() {
    let sample = b"failure_kind=license_required licenseRequired".to_vec();
    let patched = replace_all(&sample);
    assert_eq!(patched.len(), sample.len());
    assert_eq!(
        patched,
        b"failure_kind=licenxe_required licenxeRequired".to_vec()
    );
    assert_eq!(unreplace_all(&patched), sample);
}

#[test]
fn a_build_with_both_literals_is_stock_until_both_are_renamed() {
    let sample = b"ineligible license_required licenseRequired".to_vec();
    let patched = replace_all(&sample);
    assert!(
        !patched
            .windows(LICENSE_STOCK.len())
            .any(|w| w == LICENSE_STOCK)
    );
    assert!(!patched.windows(STOCK.len()).any(|w| w == STOCK));
    assert!(
        patched
            .windows(LICENSE_PATCHED.len())
            .any(|w| w == LICENSE_PATCHED)
    );
}

#[test]
fn a_field_name_is_renamed_with_the_same_length() {
    assert_eq!(STOCK.len(), PATCHED.len());
    let sample = b"{\"ineligibleTiers\":[]}".to_vec();
    let patched = replace_all(&sample);
    assert_eq!(patched, b"{\"inexigibleTiers\":[]}".to_vec());
}

#[test]
fn an_unrelated_binary_is_unsupported() {
    let dir = std::env::temp_dir().join(format!("chai-ide-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("language_server");
    std::fs::write(&path, b"no gate here").expect("fixture");
    assert_eq!(state(&path).expect("state"), State::Unsupported);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_patched_fixture_is_recognised_and_reversed() {
    let dir = std::env::temp_dir().join(format!("chai-ide2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("language_server");
    std::fs::write(&path, b"--ineligibleTiers--").expect("fixture");
    assert_eq!(state(&path).expect("state"), State::Stock);
    assert_eq!(replace_all(b"--ineligibleTiers--"), b"--inexigibleTiers--");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_single_license_spelling_classifies_as_patched() {
    for sample in [
        &b"xx license_required yy"[..],
        &b"xx licenseRequired yy"[..],
    ] {
        let patched = replace_all(sample);
        let stock: usize = PAIRS.iter().map(|pair| count_in(&patched, pair.from)).sum();
        let renamed: usize = PAIRS.iter().map(|pair| count_in(&patched, pair.to)).sum();
        assert_eq!(classify(stock, renamed), State::Patched);
        assert_eq!(unreplace_all(&patched), sample);
    }
}

#[test]
#[ignore = "official fixture; run scripts/verify-upstream-artifacts.py"]
fn official_language_server_fixture_patches_cleanly() {
    let Some(path) = std::env::var_os("CHAI_LANGUAGE_SERVER_FIXTURE") else {
        assert!(
            std::env::var_os("CHAI_REQUIRE_FIXTURES").is_none(),
            "CHAI_LANGUAGE_SERVER_FIXTURE is missing"
        );
        return;
    };
    let path = PathBuf::from(path);
    let data = std::fs::read(&path).expect("official language server fixture");
    crate::vendor::verify(&path, &data).expect("official language server vendor check");
    let stock: usize = PAIRS.iter().map(|pair| count_in(&data, pair.from)).sum();
    let renamed: usize = PAIRS.iter().map(|pair| count_in(&data, pair.to)).sum();
    assert!(stock > 0, "official language server has no stock literal");
    assert_eq!(classify(stock, renamed), State::Stock);
    let patched = replace_all(&data);
    assert_eq!(patched.len(), data.len());
    let stock_after: usize = PAIRS.iter().map(|pair| count_in(&patched, pair.from)).sum();
    let renamed_after: usize = PAIRS.iter().map(|pair| count_in(&patched, pair.to)).sum();
    assert_eq!(stock_after, 0);
    assert!(renamed_after >= stock);
    assert_eq!(unreplace_all(&patched), data);
    let unified = crate::unified::detect(&data).expect("official unified gate is recognized");
    if unified.state == crate::unified::State::Stock {
        let mut with_unified = patched.clone();
        let bytes = crate::unified::patch_bytes(unified.arch).expect("known architecture");
        with_unified[unified.offset..unified.offset + bytes.len()].copy_from_slice(bytes);
        let after = crate::unified::detect(&with_unified).expect("patched unified gate");
        assert_eq!(after.state, crate::unified::State::Patched);
    }
}

#[test]
fn a_backup_with_renamed_literals_is_refused_by_restore() {
    let dir = std::env::temp_dir().join(format!("chai-ide3-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let target = dir.join("language_server");
    let backup_path = dir.join("patched.bak");
    let patched = b"--inexigibleTiers--";
    std::fs::write(&target, patched).expect("target");
    std::fs::write(&backup_path, patched).expect("backup");
    let hash = sha256::file_hex(&backup_path).expect("hash");
    let backup = Backup {
        path: backup_path,
        source: target.clone(),
        version: "2.40.0".to_owned(),
        hash,
    };
    let error = restore(&backup).expect_err("patched backup must be refused");
    assert!(error.contains("not a stock original"), "{error}");
    assert_eq!(std::fs::read(&target).expect("target"), patched);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stock_backups_skip_patched_copies_and_keep_the_newest_per_source() {
    let dir = std::env::temp_dir().join(format!("chai-ide4-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let now = SystemTime::now();
    let write_backup = |name: &str, bytes: &[u8], age_secs: u64| -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, bytes).expect("backup");
        let age = std::time::Duration::from_secs(age_secs);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open");
        file.set_times(std::fs::FileTimes::new().set_modified(now - age))
            .expect("mtime");
        path
    };
    let source = dir.join("language_server");
    let old = write_backup("a-old.bak", b"--ineligibleTiers--", 100);
    let new = write_backup("a-new.bak", b"--license_required--", 10);
    let patched = write_backup("a-patched.bak", b"--inexigibleTiers--", 0);
    let make = |path: PathBuf, source: PathBuf| Backup {
        path,
        source,
        version: "2.40.0".to_owned(),
        hash: String::new(),
    };
    let selected = select_stock(vec![
        make(old, source.clone()),
        make(new.clone(), source.clone()),
        make(patched, source),
    ]);
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].path, new);
    let _ = std::fs::remove_dir_all(&dir);
}
