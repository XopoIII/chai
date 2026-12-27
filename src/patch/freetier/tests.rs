use super::*;
use crate::gopclntab::{Arch, FuncRange};

fn range(start: usize, end: usize) -> FuncRange {
    FuncRange {
        name: "google3/auth/authclient.checkFreeTierEligibility".to_owned(),
        start,
        end,
        arch: Arch::X64,
        slice: 0,
    }
}

#[test]
fn a_conditional_jump_to_an_early_nil_return_is_selected_tier_gate() {
    // 0x10: je 0x20 (0x0f 0x84 rel32); 0x20: xor eax, eax; ret.
    let mut data = vec![0u8; 0x30];
    data[0x10..0x12].copy_from_slice(&[0x0f, 0x84]);
    let rel = (0x20usize - 0x16) as i32;
    data[0x12..0x16].copy_from_slice(&rel.to_le_bytes());
    data[0x20..0x23].copy_from_slice(&[0x31, 0xc0, 0xc3]);
    let outcome = x64::analyze_selected_tier(&data, &range(0, 0x30));
    let Outcome::Stock {
        offset,
        patch,
        label,
    } = outcome
    else {
        panic!("expected a stock gate");
    };
    assert_eq!(offset, 0x10);
    assert_eq!(patch, vec![0x90, 0xe9, rel as u8, 0, 0, 0]);
    assert_eq!(label, "x86_64-selected-tier");

    data[0x10..0x16].copy_from_slice(&patch);
    let patched = x64::analyze_selected_tier(&data, &range(0, 0x30));
    assert!(matches!(patched, Outcome::Patched { offset } if offset == 0x10));
}

#[test]
fn a_short_conditional_jump_is_not_selected_tier_gate() {
    // Only the long `0f 84` form belongs to the selected-tier convergence gate.
    let mut data = vec![0u8; 0x30];
    data[0x10..0x12].copy_from_slice(&[0x74, 0x0e]);
    data[0x20..0x23].copy_from_slice(&[0x31, 0xc0, 0xc3]);
    let outcome = x64::analyze_selected_tier(&data, &range(0, 0x30));
    assert!(matches!(outcome, Outcome::Missing));
}

#[test]
fn two_selected_tier_candidates_are_ambiguous() {
    let mut data = vec![0u8; 0x50];
    data[0x10..0x12].copy_from_slice(&[0x0f, 0x84]);
    data[0x12..0x16].copy_from_slice(&0x0ai32.to_le_bytes());
    data[0x20..0x23].copy_from_slice(&[0x31, 0xc0, 0xc3]);
    data[0x30..0x32].copy_from_slice(&[0x0f, 0x84]);
    data[0x32..0x36].copy_from_slice(&0x0ai32.to_le_bytes());
    data[0x40..0x43].copy_from_slice(&[0x31, 0xc0, 0xc3]);
    let outcome = x64::analyze_selected_tier(&data, &range(0, 0x50));
    assert!(matches!(outcome, Outcome::Ambiguous));
}

#[test]
fn an_arm64_cbz_to_an_early_nil_return_is_selected_tier_gate() {
    // 0x10: cbz x0, 0x20; 0x20: mov x0, #0; ret.
    let mut data = vec![0u8; 0x30];
    let cbz: u32 = 0x3400_0000 | (4 << 5);
    data[0x10..0x14].copy_from_slice(&cbz.to_le_bytes());
    data[0x20..0x24].copy_from_slice(&0xd280_0000u32.to_le_bytes());
    data[0x24..0x28].copy_from_slice(&0xd65f_03c0u32.to_le_bytes());
    let mut func = range(0, 0x30);
    func.arch = Arch::Arm64;
    let outcome = arm64::analyze_selected_tier(&data, &func);
    let Outcome::Stock {
        offset,
        patch,
        label,
    } = outcome
    else {
        panic!("expected a stock gate");
    };
    assert_eq!(offset, 0x10);
    assert_eq!(patch, 0x1400_0004u32.to_le_bytes().to_vec());
    assert_eq!(label, "arm64-selected-tier");

    data[0x10..0x14].copy_from_slice(&patch);
    let patched = arm64::analyze_selected_tier(&data, &func);
    assert!(matches!(patched, Outcome::Patched { offset } if offset == 0x10));
}

/// Minimal free-tier loop shape accepted by the x86-64 analyzer.
fn x64_free_tier_fixture() -> Vec<u8> {
    let mut data = vec![0u8; 0x80];
    // 0x00: je 0x40 (conditional exit from the tier loop).
    data[0x00..0x06].copy_from_slice(&[0x0f, 0x84, 0x3a, 0x00, 0x00, 0x00]);
    // 0x10: cmp ..., #9; jne 0x00 (the ineligible branch).
    data[0x10..0x13].copy_from_slice(&[0x83, 0xf8, 0x09]);
    data[0x13..0x15].copy_from_slice(&[0x75, 0xeb]);
    // 0x15: the free-tier literal, then tail cmp and loop-back branch.
    data[0x15..0x1d].copy_from_slice(b"free-tie");
    data[0x20..0x24].copy_from_slice(&[0x80, 0x78, 0x08, 0x72]);
    data[0x24..0x26].copy_from_slice(&[0x75, 0xda]);
    data[0x26] = 0xc3;
    // 0x40 is the match-body exit destination.
    data[0x40] = 0xc3;
    data
}

#[test]
fn the_adaptive_x64_free_tier_gate_is_found_and_recognized_once_patched() {
    let mut data = x64_free_tier_fixture();
    let outcome = x64::analyze_free_tier(&data, &range(0, 0x80));
    let Outcome::Stock {
        offset,
        patch,
        label,
    } = outcome
    else {
        panic!("expected a stock free-tier gate");
    };
    assert_eq!(offset, 0x13);
    assert_eq!(patch, vec![0xeb, 0xeb]);
    assert_eq!(label, "x86_64-free-tier");

    data[offset..offset + patch.len()].copy_from_slice(&patch);
    let patched = x64::analyze_free_tier(&data, &range(0, 0x80));
    assert!(matches!(patched, Outcome::Patched { offset: 0x13 }));
}

#[test]
fn a_branch_into_an_early_nil_return_is_not_mistaken_for_a_gate() {
    let data = vec![0u8; 0x30];
    assert!(matches!(
        x64::analyze_selected_tier(&data, &range(0, 0x30)),
        Outcome::Missing
    ));
}

/// Forward-skip free-tier shape where the selected-tier gate sits after the
/// loop exit, the layout newer builds use instead of a backward loop.
fn x64_forward_loop_fixture() -> Vec<u8> {
    let mut data = vec![0u8; 0x100];
    // 0x02: je 0x50 (conditional exit from the loop body).
    data[0x02..0x04].copy_from_slice(&[0x0f, 0x84]);
    data[0x04..0x08].copy_from_slice(&0x48i32.to_le_bytes());
    // 0x10: cmp eax, #9; 0x13: jne 0x40 (forward skip past the loop).
    data[0x10..0x13].copy_from_slice(&[0x83, 0xf8, 0x09]);
    data[0x13..0x15].copy_from_slice(&[0x0f, 0x85]);
    data[0x15..0x19].copy_from_slice(&0x27i32.to_le_bytes());
    // 0x19: the free-tier literal.
    data[0x19..0x21].copy_from_slice(b"free-tie");
    // 0x28: tail compare; 0x2c: je back to the loop top 0x02.
    data[0x28..0x2c].copy_from_slice(&[0x80, 0x78, 0x08, 0x72]);
    data[0x2c..0x2e].copy_from_slice(&[0x0f, 0x84]);
    data[0x2e..0x32].copy_from_slice(&(-0x30i32).to_le_bytes());
    // 0x40: the far side jumps back to 0x02, closing the loop.
    data[0x40] = 0xe9;
    data[0x41..0x45].copy_from_slice(&(-0x43i32).to_le_bytes());
    // 0x60: selected-tier gate inside the scoped window after exit 0x50.
    data[0x60..0x62].copy_from_slice(&[0x0f, 0x84]);
    data[0x62..0x66].copy_from_slice(&0x0ai32.to_le_bytes());
    // 0x70: xor eax, eax; ret (early nil return).
    data[0x70..0x73].copy_from_slice(&[0x31, 0xc0, 0xc3]);
    data
}

#[test]
fn a_forward_loop_shape_finds_the_selected_tier_gate_after_the_loop_exit() {
    let mut data = x64_forward_loop_fixture();
    let outcome = x64::analyze_free_tier(&data, &range(0, 0x100));
    let Outcome::Stock {
        offset,
        patch,
        label,
    } = outcome
    else {
        panic!("expected a stock selected-tier gate");
    };
    assert_eq!(offset, 0x60);
    assert_eq!(patch, vec![0x90, 0xe9, 0x0a, 0, 0, 0]);
    assert_eq!(label, "x86_64-selected-tier");

    data[offset..offset + patch.len()].copy_from_slice(&patch);
    let patched = x64::analyze_free_tier(&data, &range(0, 0x100));
    assert!(matches!(patched, Outcome::Patched { offset } if offset == 0x60));
}

#[test]
fn a_forward_loop_outside_check_free_tier_is_not_used() {
    let data = x64_forward_loop_fixture();
    let mut func = range(0, 0x100);
    func.name = "google3/auth/authclient.ValidateAndOnboardAccount".to_owned();
    assert!(matches!(
        x64::analyze_free_tier(&data, &func),
        Outcome::Missing
    ));
}
