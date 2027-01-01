use super::*;

fn range(start: usize, end: usize, arch: Arch) -> FuncRange {
    FuncRange {
        name: "google3/third_party/jetski/cli/backend/\
               backend.(*ServerBackend).handleAuthResult.func1"
            .to_owned(),
        start,
        end,
        arch,
        slice: 0,
    }
}

/// x64 login gate: test rcx,rcx; je eligible; cmp [rcx+8],0; jne eligible;
/// mov rax,rcx; call callee.
fn x64_fixture() -> Vec<u8> {
    let mut data = vec![0u8; 0x90];
    data[0x00..0x03].copy_from_slice(&[0x48, 0x85, 0xC9]);
    data[0x03..0x05].copy_from_slice(&[0x0F, 0x84]);
    data[0x05..0x09].copy_from_slice(&0x27_i32.to_le_bytes());
    data[0x09..0x0D].copy_from_slice(&[0x80, 0x79, 0x08, 0x00]);
    data[0x0D..0x0F].copy_from_slice(&[0x0F, 0x85]);
    data[0x0F..0x13].copy_from_slice(&0x1d_i32.to_le_bytes());
    data[0x13..0x16].copy_from_slice(&[0x48, 0x89, 0xC8]);
    data[0x16] = 0xE8;
    data[0x17..0x1B].copy_from_slice(&0x65_i32.to_le_bytes());
    data[0x1B] = 0xC3;
    data[0x30] = 0xC3;
    data[0x80] = 0xC3;
    data
}

#[test]
fn the_x64_semantic_gate_is_found_and_patched() {
    let mut data = x64_fixture();
    let func = range(0, 0x40, Arch::X64);
    match analyze_x64(&data, &func, 0x80) {
        Outcome::Stock(finding) => {
            assert_eq!(finding.offset, 0x09);
            assert_eq!(finding.bytes, vec![0x90; 4]);
            assert_eq!(finding.label, "x86_64-region");
            data[0x09..0x0D].copy_from_slice(&finding.bytes);
        }
        _ => panic!("expected a stock x64 gate"),
    }
    assert!(matches!(
        analyze_x64(&data, &func, 0x80),
        Outcome::Patched(0x09)
    ));
}

/// x64 login gate with compiler NOP padding before both conditional jumps.
fn x64_padded_fixture(pad: &[u8]) -> Vec<u8> {
    let mut data = vec![0u8; 0xA0];
    data[0x00..0x03].copy_from_slice(&[0x48, 0x85, 0xC9]);
    let je_pos = 0x03 + pad.len();
    data[0x03..je_pos].copy_from_slice(pad);
    data[je_pos..je_pos + 2].copy_from_slice(&[0x0F, 0x84]);
    let flag_pos = je_pos + 6;
    let eligible = 0x40usize;
    let je_rel = (eligible - (je_pos + 6)) as i32;
    data[je_pos + 2..je_pos + 6].copy_from_slice(&je_rel.to_le_bytes());
    data[flag_pos..flag_pos + 4].copy_from_slice(&[0x80, 0x79, 0x08, 0x00]);
    let jne_pos = flag_pos + 4 + pad.len();
    data[flag_pos + 4..jne_pos].copy_from_slice(pad);
    data[jne_pos..jne_pos + 2].copy_from_slice(&[0x0F, 0x85]);
    let jne_rel = (eligible - (jne_pos + 6)) as i32;
    data[jne_pos + 2..jne_pos + 6].copy_from_slice(&jne_rel.to_le_bytes());
    let mov_pos = jne_pos + 6;
    data[mov_pos..mov_pos + 3].copy_from_slice(&[0x48, 0x89, 0xC8]);
    let call_pos = mov_pos + 3;
    let callee = 0x90usize;
    data[call_pos] = 0xE8;
    let call_rel = (callee - (call_pos + 5)) as i32;
    data[call_pos + 1..call_pos + 5].copy_from_slice(&call_rel.to_le_bytes());
    data[call_pos + 5] = 0xC3;
    data[eligible] = 0xC3;
    data[callee] = 0xC3;
    data
}

#[test]
fn the_x64_semantic_gate_skips_branch_alignment_nops() {
    let pads: [&[u8]; 2] = [&[0x66, 0x90], &[0x0F, 0x1F, 0x44, 0x00, 0x00]];
    for pad in pads {
        let mut data = x64_padded_fixture(pad);
        let func = range(0, 0x60, Arch::X64);
        let flag_pos = 0x03 + pad.len() + 6;
        match analyze_x64(&data, &func, 0x90) {
            Outcome::Stock(finding) => {
                assert_eq!(finding.offset, flag_pos);
                assert_eq!(finding.bytes, vec![0x90; 4]);
                data[flag_pos..flag_pos + 4].copy_from_slice(&finding.bytes);
            }
            _ => panic!("expected a stock x64 gate with alignment NOPs"),
        }
        assert!(matches!(
            analyze_x64(&data, &func, 0x90),
            Outcome::Patched(offset) if offset == flag_pos
        ));
    }
}

#[test]
fn the_x64_semantic_gate_accepts_an_extended_register() {
    let mut data = vec![0u8; 0x90];
    data[0x00..0x03].copy_from_slice(&[0x4D, 0x85, 0xC0]);
    data[0x03..0x05].copy_from_slice(&[0x0F, 0x84]);
    data[0x05..0x09].copy_from_slice(&0x27_i32.to_le_bytes());
    data[0x09..0x0E].copy_from_slice(&[0x41, 0x80, 0x78, 0x08, 0x00]);
    data[0x0E..0x10].copy_from_slice(&[0x0F, 0x85]);
    data[0x10..0x14].copy_from_slice(&0x1c_i32.to_le_bytes());
    data[0x14..0x17].copy_from_slice(&[0x4C, 0x89, 0xC0]);
    data[0x17] = 0xE8;
    data[0x18..0x1C].copy_from_slice(&0x64_i32.to_le_bytes());
    data[0x30] = 0xC3;
    data[0x80] = 0xC3;
    match analyze_x64(&data, &range(0, 0x40, Arch::X64), 0x80) {
        Outcome::Stock(finding) => {
            assert_eq!(finding.offset, 0x09);
            assert_eq!(finding.bytes, vec![0x90; 5]);
        }
        _ => panic!("expected a stock x64 gate for r8"),
    }
}

#[test]
fn a_different_branch_target_or_call_target_is_not_the_gate() {
    let mut wrong_branch = x64_fixture();
    wrong_branch[0x05..0x09].copy_from_slice(&0x2b_i32.to_le_bytes());
    assert!(matches!(
        analyze_x64(&wrong_branch, &range(0, 0x40, Arch::X64), 0x80),
        Outcome::Missing
    ));
    let mut wrong_call = x64_fixture();
    wrong_call[0x17..0x1B].copy_from_slice(&0x64_i32.to_le_bytes());
    assert!(matches!(
        analyze_x64(&wrong_call, &range(0, 0x40, Arch::X64), 0x80),
        Outcome::Missing
    ));
}

#[test]
fn two_matching_x64_gates_are_ambiguous() {
    let mut data = vec![0u8; 0x120];
    let first = x64_fixture();
    data[..first.len()].copy_from_slice(&first);
    let mut second = x64_fixture();
    second[0x17..0x1B].copy_from_slice(&(-0x2b_i32).to_le_bytes());
    data[0x90..0x90 + second.len()].copy_from_slice(&second);
    let outcome = analyze_x64(&data, &range(0, 0x120, Arch::X64), 0x80);
    assert!(matches!(outcome, Outcome::Ambiguous));
}

/// arm64 login gate: cbz x0,eligible; ldrb w2,[x0,#8];
/// tbnz w2,#0,eligible; bl callee.
fn arm64_fixture() -> Vec<u8> {
    let mut data = vec![0u8; 0x90];
    data[0x04..0x08].copy_from_slice(&0xB400_00E0_u32.to_le_bytes());
    data[0x08..0x0C].copy_from_slice(&0x3940_2002_u32.to_le_bytes());
    data[0x0C..0x10].copy_from_slice(&0x3700_00A2_u32.to_le_bytes());
    data[0x10..0x14].copy_from_slice(&0x9400_001C_u32.to_le_bytes());
    data[0x14..0x18].copy_from_slice(&0xD65F_03C0_u32.to_le_bytes());
    data[0x20..0x24].copy_from_slice(&0xD65F_03C0_u32.to_le_bytes());
    data[0x80..0x84].copy_from_slice(&0xD65F_03C0_u32.to_le_bytes());
    data
}

#[test]
fn the_arm64_semantic_gate_is_found_and_patched() {
    let mut data = arm64_fixture();
    let func = range(0, 0x40, Arch::Arm64);
    match analyze_arm64(&data, &func, 0x80) {
        Outcome::Stock(finding) => {
            assert_eq!(finding.offset, 0x08);
            assert_eq!(finding.bytes, 0x5280_0022_u32.to_le_bytes().to_vec());
            assert_eq!(finding.label, "arm64-region");
            data[0x08..0x0C].copy_from_slice(&finding.bytes);
        }
        _ => panic!("expected a stock arm64 gate"),
    }
    assert!(matches!(
        analyze_arm64(&data, &func, 0x80),
        Outcome::Patched(0x08)
    ));
}

#[test]
fn the_arm64_semantic_gate_allows_mov_x0_and_other_registers() {
    let mut data = vec![0u8; 0x90];
    data[0x04..0x08].copy_from_slice(&0xB400_00E3_u32.to_le_bytes());
    data[0x08..0x0C].copy_from_slice(&0x3940_2065_u32.to_le_bytes());
    data[0x0C..0x10].copy_from_slice(&0x3700_00A5_u32.to_le_bytes());
    data[0x10..0x14].copy_from_slice(&0xAA03_03E0_u32.to_le_bytes());
    data[0x14..0x18].copy_from_slice(&0x9400_001B_u32.to_le_bytes());
    match analyze_arm64(&data, &range(0, 0x40, Arch::Arm64), 0x80) {
        Outcome::Stock(finding) => {
            assert_eq!(finding.offset, 0x08);
            assert_eq!(finding.bytes, 0x5280_0025_u32.to_le_bytes().to_vec());
        }
        _ => panic!("expected a stock arm64 gate for x3/w5"),
    }
}

#[test]
fn an_arm64_gate_with_mismatched_branch_or_call_is_refused() {
    let mut wrong_branch = arm64_fixture();
    wrong_branch[0x0C..0x10].copy_from_slice(&0x3700_00A6_u32.to_le_bytes());
    assert!(matches!(
        analyze_arm64(&wrong_branch, &range(0, 0x40, Arch::Arm64), 0x80),
        Outcome::Missing
    ));
    let mut wrong_call = arm64_fixture();
    wrong_call[0x10..0x14].copy_from_slice(&0x9400_001B_u32.to_le_bytes());
    assert!(matches!(
        analyze_arm64(&wrong_call, &range(0, 0x40, Arch::Arm64), 0x80),
        Outcome::Missing
    ));
}

/// arm64 consumer-plan gate (CLI 1.6.2): flag check, callback and a second
/// flag check, then `bl IneligibilityFromResult` later in the window.
fn arm64_consumer_fixture() -> Vec<u8> {
    let mut data = vec![0u8; 0x90];
    data[0x04..0x08].copy_from_slice(&0xB400_00E0_u32.to_le_bytes());
    data[0x08..0x0C].copy_from_slice(&0x3940_2003_u32.to_le_bytes());
    data[0x0C..0x10].copy_from_slice(&0x3700_00A3_u32.to_le_bytes());
    // Callback: ldr x0,[x26]; blr x0; tbnz w0,#0,other; ldr x0,[sp]; bl callee.
    data[0x10..0x14].copy_from_slice(&0xF940_0340_u32.to_le_bytes());
    data[0x14..0x18].copy_from_slice(&0xD63F_0000_u32.to_le_bytes());
    data[0x18..0x1C].copy_from_slice(&0x3700_0200_u32.to_le_bytes());
    data[0x1C..0x20].copy_from_slice(&0xF940_8FE0_u32.to_le_bytes());
    data[0x20..0x24].copy_from_slice(&0x9400_0018_u32.to_le_bytes());
    data[0x24..0x28].copy_from_slice(&0xD65F_03C0_u32.to_le_bytes());
    data[0x30..0x34].copy_from_slice(&0xD65F_03C0_u32.to_le_bytes());
    data[0x80..0x84].copy_from_slice(&0xD65F_03C0_u32.to_le_bytes());
    data
}

#[test]
fn the_arm64_consumer_plan_gate_is_found_and_patched() {
    let mut data = arm64_consumer_fixture();
    let mut func = range(0, 0x40, Arch::Arm64);
    func.name = "google3/third_party/jetski/cli/backend/\
         backend.(*ServerBackend).checkConsumerPlanEligibility"
        .to_owned();
    match analyze_arm64(&data, &func, 0x80) {
        Outcome::Stock(finding) => {
            assert_eq!(finding.offset, 0x08);
            assert_eq!(finding.bytes, 0x5280_0023_u32.to_le_bytes().to_vec());
            assert_eq!(finding.label, "arm64-consumer-plan");
            data[0x08..0x0C].copy_from_slice(&finding.bytes);
        }
        _ => panic!("expected a stock arm64 consumer-plan gate"),
    }
    assert!(matches!(
        analyze_arm64(&data, &func, 0x80),
        Outcome::Patched(0x08)
    ));
}

#[test]
fn the_arm64_consumer_gate_without_the_later_call_is_refused() {
    let mut data = arm64_consumer_fixture();
    data[0x20..0x24].copy_from_slice(&0xD65F_03C0_u32.to_le_bytes());
    assert!(matches!(
        analyze_arm64(&data, &range(0, 0x40, Arch::Arm64), 0x80),
        Outcome::Missing
    ));
}

/// x64 consumer-plan gate (CLI 1.6.2): the builder call follows the flag
/// branch by a few instructions instead of the immediate `mov rax,reg; call`.
fn x64_consumer_fixture() -> Vec<u8> {
    let mut data = vec![0x90u8; 0x90];
    data[0x00..0x03].copy_from_slice(&[0x48, 0x85, 0xC9]);
    data[0x03..0x05].copy_from_slice(&[0x0F, 0x84]);
    data[0x05..0x09].copy_from_slice(&0x47_i32.to_le_bytes());
    data[0x09..0x0D].copy_from_slice(&[0x80, 0x79, 0x08, 0x00]);
    data[0x0D..0x0F].copy_from_slice(&[0x0F, 0x85]);
    data[0x0F..0x13].copy_from_slice(&0x3D_i32.to_le_bytes());
    data[0x30] = 0xE8;
    data[0x31..0x35].copy_from_slice(&0x4B_i32.to_le_bytes());
    data[0x35] = 0xC3;
    data[0x50] = 0xC3;
    data[0x80] = 0xC3;
    data
}

#[test]
fn the_x64_consumer_plan_gate_is_found_and_patched() {
    let mut data = x64_consumer_fixture();
    let mut func = range(0, 0x60, Arch::X64);
    func.name = "google3/third_party/jetski/cli/backend/\
         backend.(*ServerBackend).checkConsumerPlanEligibility"
        .to_owned();
    match analyze_x64(&data, &func, 0x80) {
        Outcome::Stock(finding) => {
            assert_eq!(finding.offset, 0x09);
            assert_eq!(finding.bytes, vec![0x90; 4]);
            assert_eq!(finding.label, "x86_64-consumer-plan");
            data[0x09..0x0D].copy_from_slice(&finding.bytes);
        }
        _ => panic!("expected a stock x64 consumer-plan gate"),
    }
    assert!(matches!(
        analyze_x64(&data, &func, 0x80),
        Outcome::Patched(0x09)
    ));
}

#[test]
#[ignore = "official fixture; run scripts/verify-upstream-artifacts.py"]
fn official_cli_fixture_carries_a_semantic_region_gate() {
    let Some(path) = std::env::var_os("CHAI_AGY_FIXTURE") else {
        assert!(
            std::env::var_os("CHAI_REQUIRE_FIXTURES").is_none(),
            "CHAI_AGY_FIXTURE is missing"
        );
        return;
    };
    let data = std::fs::read(path).expect("official CLI fixture");
    let analysis = analyze(&data);
    assert!(!analysis.blocked, "semantic CLI gate shape is ambiguous");
    assert!(
        !analysis.stock.is_empty() || !analysis.patched.is_empty(),
        "no semantic CLI gate found"
    );
}
