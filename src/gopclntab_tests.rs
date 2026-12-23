use super::*;

/// Builds a minimal Go 1.20 pcHeader with two functions.
fn sample_pclntab() -> Vec<u8> {
    // Header: 72 bytes, then names, then _func + functab.
    let mut blob = vec![0u8; 0x400];
    blob[0..4].copy_from_slice(&0xffff_fff1u32.to_le_bytes());
    blob[6] = 1;
    blob[7] = 8; // ptrSize
    let funcname_offset = 0x50usize;
    let pcln_offset = 0x200usize;
    let text_start = 0x1000u64;
    blob[8..16].copy_from_slice(&2u64.to_le_bytes()); // nfunc
    blob[16..24].copy_from_slice(&0u64.to_le_bytes()); // nfiles
    blob[24..32].copy_from_slice(&text_start.to_le_bytes());
    blob[32..40].copy_from_slice(&(funcname_offset as u64).to_le_bytes());
    blob[64..72].copy_from_slice(&(pcln_offset as u64).to_le_bytes());

    let first_name = b"google3/auth/authclient.checkFreeTierEligibility\0";
    let second_name = b"google3/auth/authclient.other\0";
    blob[funcname_offset..funcname_offset + first_name.len()].copy_from_slice(first_name);
    let second_start = funcname_offset + first_name.len();
    blob[second_start..second_start + second_name.len()].copy_from_slice(second_name);

    // _func entries: offsets are relative to the functab at `pcln_offset`,
    // and nameOff is at +4.
    let func1 = 0x100u32;
    let func2 = 0x120u32;
    let func1_at = pcln_offset + func1 as usize;
    blob[func1_at + 4..func1_at + 8].copy_from_slice(&0i32.to_le_bytes());
    let func2_at = pcln_offset + func2 as usize;
    blob[func2_at + 4..func2_at + 8].copy_from_slice(&(first_name.len() as i32).to_le_bytes());

    // functab: entry 0 at text+0, func at +0x100; entry 1 at text+0x40, func at +0x120.
    blob[pcln_offset..pcln_offset + 4].copy_from_slice(&0u32.to_le_bytes());
    blob[pcln_offset + 4..pcln_offset + 8].copy_from_slice(&func1.to_le_bytes());
    blob[pcln_offset + 8..pcln_offset + 12].copy_from_slice(&0x40u32.to_le_bytes());
    blob[pcln_offset + 12..pcln_offset + 16].copy_from_slice(&func2.to_le_bytes());
    blob
}

#[test]
fn resolves_function_ranges_from_the_go_symbol_table() {
    let blob = sample_pclntab();
    let map = |va: u64| {
        if (0x1000..0x2000).contains(&va) {
            Some(0x4000 + (va - 0x1000) as usize)
        } else {
            None
        }
    };
    let funcs = parse_pclntab(
        &blob,
        &blob,
        0,
        &[],
        &["authclient.checkFreeTierEligibility"],
        map,
    );
    assert_eq!(funcs.len(), 1);
    assert_eq!(funcs[0].start, 0x4000);
    assert_eq!(funcs[0].end, 0x4040);
    assert!(funcs[0].name.ends_with("checkFreeTierEligibility"));
}

#[test]
fn an_unrelated_or_corrupt_blob_yields_nothing() {
    let funcs = parse_pclntab(
        b"not a pclntab",
        b"not a pclntab",
        0,
        &[],
        &["checkFreeTierEligibility"],
        |_| Some(0),
    );
    assert_eq!(funcs, Vec::<FuncRange>::new());
}

/// Clears `pcHeader.textStart` so the parser has to resolve it elsewhere.
fn zero_text_start(blob: &mut [u8]) {
    blob[24..32].fill(0);
}

fn text_map(va: u64) -> Option<usize> {
    if (0x1000..0x2000).contains(&va) {
        Some(0x4000 + (va - 0x1000) as usize)
    } else {
        None
    }
}

#[test]
fn a_zero_text_start_is_resolved_from_runtime_firstmoduledata() {
    let mut data = sample_pclntab();
    zero_text_start(&mut data[..0x400]);
    data.resize(0x900, 0);
    let pc_header_va = 0x5000u64;
    let record = 0x800usize;
    data[record..record + 8].copy_from_slice(&pc_header_va.to_le_bytes());
    data[record + 8..record + 16].copy_from_slice(&(pc_header_va + 0x50).to_le_bytes());
    data[record + 104..record + 112].copy_from_slice(&(pc_header_va + 0x200).to_le_bytes());
    data[record + 176..record + 184].copy_from_slice(&0x1000u64.to_le_bytes());
    data[record + 184..record + 192].copy_from_slice(&0x1010u64.to_le_bytes());
    let sections = vec![Section {
        name: ".data".to_owned(),
        file_offset: record,
        size: 192,
        va: 0x3000,
    }];
    let blob = &data[..0x400];
    let funcs = parse_pclntab(
        &data,
        blob,
        pc_header_va,
        &sections,
        &["authclient.checkFreeTierEligibility"],
        text_map,
    );
    assert_eq!(funcs.len(), 1);
    assert_eq!(funcs[0].start, 0x4000);
    assert_eq!(funcs[0].end, 0x4040);
}

#[test]
fn a_zero_text_start_without_moduledata_falls_back_to_the_text_section() {
    let mut blob = sample_pclntab();
    zero_text_start(&mut blob);
    let sections = vec![Section {
        name: ".text".to_owned(),
        file_offset: 0x4000,
        size: 0x1000,
        va: 0x1000,
    }];
    let funcs = parse_pclntab(
        &blob,
        &blob,
        0,
        &sections,
        &["authclient.checkFreeTierEligibility"],
        text_map,
    );
    assert_eq!(funcs.len(), 1);
    assert_eq!(funcs[0].start, 0x4000);
}

#[test]
fn a_module_section_with_relative_relocations_resolves_text() {
    let mut data = vec![0u8; 0x300];
    data[0..4].copy_from_slice(b"\x7fELF");
    data[0x12..0x14].copy_from_slice(&0x3eu16.to_le_bytes());
    let relocations: [(u64, u64); 4] = [
        (0x5000, 0x6000),
        (0x5008, 0x6048),
        (0x50b0, 0x7000),
        (0x50b8, 0x7100),
    ];
    for (index, (slot, addend)) in relocations.iter().enumerate() {
        let offset = 0x40 + index * 24;
        data[offset..offset + 8].copy_from_slice(&slot.to_le_bytes());
        data[offset + 8..offset + 16].copy_from_slice(&8u64.to_le_bytes());
        data[offset + 16..offset + 24].copy_from_slice(&(*addend as i64).to_le_bytes());
    }
    let sections = vec![
        Section {
            name: ".go.module".to_owned(),
            file_offset: 0x100,
            size: 0x100,
            va: 0x5000,
        },
        Section {
            name: ".rela.dyn".to_owned(),
            file_offset: 0x40,
            size: 24 * 4,
            va: 0x1000,
        },
    ];
    let text = meta::resolve_text_start(&data, &sections, 0x6000, 0x48, 0x200);
    assert_eq!(text, Some(0x7000));
}

#[test]
fn arm64_relative_slot_values_do_not_hide_the_module_relocations() {
    let mut data = vec![0u8; 0x300];
    data[0..4].copy_from_slice(b"\x7fELF");
    data[0x12..0x14].copy_from_slice(&0xb7u16.to_le_bytes());
    let module_offset = 0x100usize;
    for (delta, value) in [(8u64, 0x48u64), (104, 0x200), (128, 0x200)] {
        let offset = module_offset + delta as usize;
        data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }
    let relocations: [(u64, u64); 6] = [
        (0x5000, 0x6000),
        (0x5008, 0x6048),
        (0x5068, 0x6200),
        (0x5080, 0x6200),
        (0x50b0, 0x7000),
        (0x50b8, 0x7100),
    ];
    for (index, (slot, addend)) in relocations.iter().enumerate() {
        let offset = 0x40 + index * 24;
        data[offset..offset + 8].copy_from_slice(&slot.to_le_bytes());
        data[offset + 8..offset + 16].copy_from_slice(&1027u64.to_le_bytes());
        data[offset + 16..offset + 24].copy_from_slice(&(*addend as i64).to_le_bytes());
    }
    let sections = vec![
        Section {
            name: ".go.module".to_owned(),
            file_offset: module_offset,
            size: 0x100,
            va: 0x5000,
        },
        Section {
            name: ".rela.dyn".to_owned(),
            file_offset: 0x40,
            size: 24 * 6,
            va: 0x1000,
        },
    ];
    let text = meta::resolve_text_start(&data, &sections, 0x6000, 0x48, 0x200);
    assert_eq!(text, Some(0x7000));
}

#[test]
fn a_pclntab_inside_rdata_is_found_by_magic() {
    let header = sample_pclntab();
    let mut data = vec![0u8; 0x400];
    data[0x80..0x80 + 72].copy_from_slice(&header[..72]);
    let sections = vec![Section {
        name: ".rdata".to_owned(),
        file_offset: 0x40,
        size: 0x300,
        va: 0x2000,
    }];
    let found = meta::find_pclntab(&data, 0, &sections).expect("pcHeader inside .rdata");
    assert_eq!(found.file_offset, 0x80);
    assert_eq!(found.size, 0x2c0);
    assert_eq!(found.va, 0x2040);
}

#[test]
fn the_architecture_is_detected_from_the_container_header() {
    let mut pe = vec![0u8; 128];
    pe[0..2].copy_from_slice(b"MZ");
    pe[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
    pe[0x40..0x44].copy_from_slice(b"PE\0\0");
    pe[0x44..0x46].copy_from_slice(&0x8664u16.to_le_bytes());
    assert_eq!(meta::arch_of(&pe), Arch::X64);
    pe[0x44..0x46].copy_from_slice(&0xaa64u16.to_le_bytes());
    assert_eq!(meta::arch_of(&pe), Arch::Arm64);
    assert_eq!(meta::arch_of(b"not a binary"), Arch::Unknown);
}
