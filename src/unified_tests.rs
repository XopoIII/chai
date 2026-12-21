use super::*;

#[test]
fn the_patch_bytes_force_a_false_return() {
    assert_eq!(patch_bytes(Arch::X64), Some(&X64_PATCH[..]));
    assert_eq!(patch_bytes(Arch::Arm64), Some(&ARM64_PATCH[..]));
    assert_eq!(patch_bytes(Arch::Unknown), None);
    assert_eq!(stock_bytes(Arch::X64), Some(&X64_STOCK[..]));
    assert_eq!(stock_bytes(Arch::Arm64), Some(&ARM64_STOCK[..]));
}

#[test]
fn symbol_names_match_exactly_or_after_a_slash() {
    assert!(name_matches("authclient.unifiedLoginEnabled", SYMBOL));
    assert!(name_matches(
        "google3/auth/authclient.unifiedLoginEnabled",
        SYMBOL
    ));
    assert!(!name_matches("authclient.unifiedLoginEnabledX", SYMBOL));
    assert!(!name_matches("xauthclient.unifiedLoginEnabled", SYMBOL));
}

#[test]
fn sign_extension_handles_signed_offsets() {
    assert_eq!(sign_extend(0x7FFFF, 19), -1);
    assert_eq!(sign_extend(1, 19), 1);
    assert_eq!(sign_extend(0x1FFFFF, 21), -1);
}

#[test]
fn an_empty_binary_has_no_unified_gate() {
    let finding = detect(b"not a go binary").expect("absent gate is not an error");
    assert_eq!(finding.state, State::Absent);
}

#[test]
fn the_stack_checks_are_validated() {
    let mut x64 = vec![0u8; 32];
    x64[..4].copy_from_slice(&X64_STOCK);
    x64[4] = 0x76;
    x64[5] = 0x10;
    assert_eq!(x64_stack_check(&x64).ok(), Some(0x16));
    x64[4] = 0x90;
    assert!(x64_stack_check(&x64).is_err());

    let mut arm = vec![0u8; 40];
    arm[..8].copy_from_slice(&ARM64_STOCK);
    let branch: u32 = 0x5400_0009 | (4 << 5);
    arm[8..12].copy_from_slice(&branch.to_le_bytes());
    assert_eq!(arm64_stack_check(&arm).ok(), Some(24));
    arm[8] = 0x00;
    assert!(arm64_stack_check(&arm).is_err());
}

/// Minimal x86-64 ELF with `.text`, `.rodata` and a Go pcHeader.
fn x64_go_fixture() -> Vec<u8> {
    let mut data = vec![0u8; 0x6000];
    // ELF64 little-endian header.
    data[..4].copy_from_slice(b"\x7fELF");
    data[4] = 2;
    data[5] = 1;
    data[0x12..0x14].copy_from_slice(&0x3eu16.to_le_bytes());
    data[0x28..0x30].copy_from_slice(&0x4000u64.to_le_bytes());
    data[0x3a..0x3c].copy_from_slice(&64u16.to_le_bytes());
    data[0x3c..0x3e].copy_from_slice(&5u16.to_le_bytes());
    data[0x3e..0x40].copy_from_slice(&4u16.to_le_bytes());
    // Section names.
    let names = b"\0.text\0.rodata\0.gopclntab\0.shstrtab\0";
    data[0x5000..0x5000 + names.len()].copy_from_slice(names);
    let mut section = |index: usize, name: u32, va: u64, offset: u64, size: u64| {
        let at = 0x4000 + index * 64;
        data[at..at + 4].copy_from_slice(&name.to_le_bytes());
        data[at + 4..at + 8].copy_from_slice(&1u32.to_le_bytes());
        data[at + 16..at + 24].copy_from_slice(&va.to_le_bytes());
        data[at + 24..at + 32].copy_from_slice(&offset.to_le_bytes());
        data[at + 32..at + 40].copy_from_slice(&size.to_le_bytes());
    };
    section(1, 1, 0x401000, 0x1000, 0x200);
    section(2, 7, 0x402000, 0x2000, 0x100);
    section(3, 15, 0x403000, 0x3000, 0x800);
    section(4, 26, 0, 0x5000, names.len() as u64);
    // Environment literal in .rodata.
    data[0x2000..0x2000 + ENV_LITERAL.len()].copy_from_slice(ENV_LITERAL);
    // The function body.
    let base = 0x1000usize;
    data[base..base + 4].copy_from_slice(&X64_STOCK);
    data[base + 4] = 0x76;
    data[base + 5] = 0x1A; // jump to +0x20
    data[base + 0x20..base + 0x23].copy_from_slice(&[0x48, 0x8D, 0x15]);
    let disp = 0x402000i64 - 0x401027i64;
    data[base + 0x23..base + 0x27].copy_from_slice(&(disp as i32).to_le_bytes());
    for (pos, destination) in [(0x30usize, 0x401080i64), (0x38, 0x4010A0), (0x40, 0x4010C0)] {
        data[base + pos] = 0xE8;
        let next = 0x401000i64 + pos as i64 + 5;
        data[base + pos + 1..base + pos + 5]
            .copy_from_slice(&((destination - next) as i32).to_le_bytes());
    }
    // pcHeader at .gopclntab (file offset 0x3000).
    let blob = 0x3000usize;
    data[blob..blob + 4].copy_from_slice(&0xffff_fff1u32.to_le_bytes());
    data[blob + 6] = 1;
    data[blob + 7] = 8;
    data[blob + 8..blob + 16].copy_from_slice(&4u64.to_le_bytes());
    data[blob + 24..blob + 32].copy_from_slice(&0x401000u64.to_le_bytes());
    let funcname = 0x50usize;
    let pcln = 0x200usize;
    data[blob + 32..blob + 40].copy_from_slice(&(funcname as u64).to_le_bytes());
    data[blob + 64..blob + 72].copy_from_slice(&(pcln as u64).to_le_bytes());
    let names: [&[u8]; 4] = [
        b"google3/auth/authclient.unifiedLoginEnabled\0",
        b"os.Getenv\0",
        b"strings.TrimSpace\0",
        b"strings.ToLower\0",
    ];
    let mut cursor = funcname;
    let mut offsets = Vec::new();
    for name in names {
        offsets.push(cursor);
        data[blob + cursor..blob + cursor + name.len()].copy_from_slice(name);
        cursor += name.len();
    }
    let entries = [0x00u32, 0x80, 0xA0, 0xC0];
    for (index, entry) in entries.iter().enumerate() {
        let func_off = 0x100 + index as u32 * 0x20;
        let at = blob + pcln + index * 8;
        data[at..at + 4].copy_from_slice(&entry.to_le_bytes());
        data[at + 4..at + 8].copy_from_slice(&func_off.to_le_bytes());
        let name_off = (offsets[index] - funcname) as i32;
        let func_at = blob + pcln + func_off as usize;
        data[func_at + 4..func_at + 8].copy_from_slice(&name_off.to_le_bytes());
    }
    data
}

#[test]
fn locates_and_patches_the_unified_gate_in_a_go_binary() {
    let mut data = x64_go_fixture();
    let stock = detect(&data).expect("stock gate");
    assert_eq!(stock.state, State::Stock);
    assert_eq!(stock.offset, 0x1000);
    assert_eq!(stock.arch, Arch::X64);

    let patch = patch_bytes(stock.arch).expect("x64 patch");
    data[stock.offset..stock.offset + patch.len()].copy_from_slice(patch);
    let patched = detect(&data).expect("patched gate");
    assert_eq!(patched.state, State::Patched);
    assert_eq!(patched.offset, 0x1000);

    let restore = stock_bytes(stock.arch).expect("x64 stock");
    data[stock.offset..stock.offset + restore.len()].copy_from_slice(restore);
    assert_eq!(detect(&data).expect("restored").state, State::Stock);
}

#[test]
fn a_wrong_call_chain_is_refused() {
    let mut data = x64_go_fixture();
    // Replace the TrimSpace call target with a no-op destination.
    data[0x1039..0x103D].copy_from_slice(&0i32.to_le_bytes());
    assert!(detect(&data).is_err());
}
