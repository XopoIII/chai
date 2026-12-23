use super::*;

/// The login gate of Antigravity CLI 1.5.30 on Apple Silicon: CBNZ X1 (error),
/// CBZ X0 (nil result), LDRB W2,[X0,#8], TBZ W2,#0 (eligible), BL.
const ARM64_LOGIN: [u8; 20] = [
    0x41, 0x18, 0x00, 0xB5, 0xA0, 0x0B, 0x00, 0xB4, 0x02, 0x20, 0x40, 0x39, 0x62, 0x0B, 0x00, 0x37,
    0x38, 0xCC, 0xFE, 0x97,
];

#[test]
fn the_arm64_login_gate_is_found() {
    let mut data = vec![0u8; 8];
    data.extend_from_slice(&ARM64_LOGIN);
    assert_eq!(stock_gates(&data), vec![Gate::Arm64(16)]);
}

/// The shared error/nil/flag prefix of the x64 backend gates, followed by
/// `tail` where the two gates differ.
fn x64_backend(tail: &[u8]) -> Vec<u8> {
    let mut data = vec![
        0x48, 0x85, 0xC0, 0x0F, 0x85, 0x00, 0x00, 0x00, 0x00, 0x48, 0x85, 0xC9, 0x0F, 0x84, 0x00,
        0x00, 0x00, 0x00, 0x80, 0x79, 0x08, 0x00, 0x0F, 0x85, 0x00, 0x00, 0x00, 0x00,
    ];
    data.extend_from_slice(tail);
    data
}

#[test]
fn both_x64_login_and_plan_gates_are_found() {
    let mut data = x64_backend(&[0x48, 0x8B, 0x94, 0x24]);
    let start = data.len();
    data.extend_from_slice(&x64_backend(&[0x48, 0x89, 0xC8, 0xE8]));
    let gates = stock_gates(&data);
    assert_eq!(
        gates,
        vec![Gate::X64Backend(18), Gate::X64Backend(start + 18)]
    );
    assert_eq!(gates[0].name(&data), "x86_64-plan");
    assert_eq!(gates[1].name(&data), "x86_64-backend");
}

#[test]
fn a_plan_only_backend_gate_is_found() {
    let data = x64_backend(&[0x48, 0x8B, 0x94, 0x24]);
    assert_eq!(stock_gates(&data), vec![Gate::X64Backend(18)]);
}

#[test]
fn a_patched_x64_login_gate_is_recognized() {
    let mut data = x64_backend(&[]);
    data[18..22].copy_from_slice(&[0x90, 0x90, 0x90, 0x90]);
    data.extend_from_slice(&[0x48, 0x89, 0xC8]);
    assert_eq!(patched_gates(&data), vec![Gate::X64Backend(18)]);
}

#[test]
fn a_patched_plan_gate_is_recognized_too() {
    let mut data = x64_backend(&[0x48, 0x8B, 0x94, 0x24]);
    data[18..22].copy_from_slice(&[0x90, 0x90, 0x90, 0x90]);
    assert_eq!(patched_gates(&data), vec![Gate::X64Backend(18)]);
}

#[test]
fn an_adaptive_gate_is_applied_with_its_own_bytes() {
    let data = vec![0x75, 0x20, 0x00, 0x00];
    let gate = Gate::Adaptive(BranchPatch {
        offset: 0,
        len: 2,
        bytes: [0xeb, 0x20, 0, 0, 0, 0],
        label: "x86_64-free-tier",
    });
    let patched = apply_gates(&data, &[gate]).expect("apply");
    assert_eq!(patched, vec![0xeb, 0x20, 0x00, 0x00]);
    assert_eq!(gate.name(&data), "x86_64-free-tier");
}

#[test]
fn a_partially_patched_cli_copy_is_partial_and_finishes_as_patched() {
    let mut data = vec![0u8; 8];
    data.extend_from_slice(&[
        0x48, 0x85, 0xC0, 0x0F, 0x84, 0, 0, 0, 0, 0x80, 0x78, 0x08, 0x00, 0x0F, 0x85, 0, 0, 0, 0,
    ]);
    let mut backend = x64_backend(&[0x48, 0x89, 0xC8]);
    backend[18..22].copy_from_slice(&[0x90, 0x90, 0x90, 0x90]);
    data.extend_from_slice(&backend);
    assert_eq!(classify_state(&data), State::Partial);
    let set = collect_gates(&data);
    assert_eq!(set.stock.len(), 1);
    let finished = apply_gates(&data, &set.stock).expect("finish the stock gate");
    assert_eq!(classify_state(&finished), State::Patched);
}

#[test]
fn an_adaptive_gate_outside_the_file_is_refused() {
    let data = vec![0x75, 0x20];
    let gate = Gate::Adaptive(BranchPatch {
        offset: 1,
        len: 2,
        bytes: [0xeb, 0x20, 0, 0, 0, 0],
        label: "x86_64-free-tier",
    });
    assert!(apply_gates(&data, &[gate]).is_err());
}

#[test]
#[ignore = "official fixture; run scripts/verify-upstream-artifacts.py"]
fn official_cli_fixture_patches_cleanly() {
    let Some(path) = std::env::var_os("CHAI_AGY_FIXTURE") else {
        assert!(
            std::env::var_os("CHAI_REQUIRE_FIXTURES").is_none(),
            "CHAI_AGY_FIXTURE is missing"
        );
        return;
    };
    let path = PathBuf::from(path);
    let data = std::fs::read(&path).expect("official CLI fixture");
    crate::vendor::verify(&path, &data).expect("official CLI vendor check");
    let set = collect_gates(&data);
    assert!(!set.blocked, "official CLI gate shape is ambiguous");
    assert!(
        !set.stock.is_empty(),
        "official CLI fixture has no stock gate"
    );
    let unified_before =
        crate::unified::detect(&data).expect("official CLI unified gate is recognized");
    let cli_env_before =
        crate::unified_cli::analyze(&data).expect("official CLI env gate is recognized");
    let patched = apply_gates(&data, &set.stock).expect("apply official gates");
    assert_eq!(classify_state(&patched), State::Patched);
    let unified_after =
        crate::unified::detect(&patched).expect("patched CLI unified gate is recognized");
    assert!(matches!(
        unified_after.state,
        crate::unified::State::Absent | crate::unified::State::Patched
    ));
    if unified_before.state == crate::unified::State::Stock {
        assert_eq!(unified_after.state, crate::unified::State::Patched);
    }
    let cli_env_after =
        crate::unified_cli::analyze(&patched).expect("patched CLI env gate is recognized");
    assert_eq!(cli_env_after.stock, Vec::new());
    if !cli_env_before.stock.is_empty() {
        assert_eq!(cli_env_after.patched.len(), cli_env_before.stock.len());
    }
}

#[test]
fn restore_refuses_a_backup_that_carries_a_patched_gate() {
    let dir = std::env::temp_dir().join(format!("chai-patch-restore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let target = dir.join("agy");
    let backup_path = dir.join("patched.bak");
    let mut patched = x64_backend(&[0x48, 0x89, 0xC8]);
    patched[18..22].copy_from_slice(&[0x90, 0x90, 0x90, 0x90]);
    std::fs::write(&target, &patched).expect("target");
    std::fs::write(&backup_path, &patched).expect("backup");
    let hash = sha256::file_hex(&backup_path).expect("hash");
    let backup = Backup {
        path: backup_path,
        source: target.clone(),
        version: "1.5.30".to_owned(),
        hash,
    };
    let error = restore(&backup).expect_err("patched backup must be refused");
    assert!(error.contains("not a stock original"), "{error}");
    assert_eq!(std::fs::read(&target).expect("target"), patched);
    let _ = std::fs::remove_dir_all(&dir);
}
