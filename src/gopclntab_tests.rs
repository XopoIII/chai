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

    // _func entries: nameOff is at +4.
    let func1 = 0x100usize;
    blob[func1 + 4..func1 + 8].copy_from_slice(&0i32.to_le_bytes());
    let func2 = 0x120usize;
    blob[func2 + 4..func2 + 8].copy_from_slice(&(first_name.len() as i32).to_le_bytes());

    // functab: entry 0 at text+0, func at 0x100; entry 1 at text+0x40, func at 0x120.
    blob[pcln_offset..pcln_offset + 4].copy_from_slice(&0u32.to_le_bytes());
    blob[pcln_offset + 4..pcln_offset + 8].copy_from_slice(&(func1 as u32).to_le_bytes());
    blob[pcln_offset + 8..pcln_offset + 12].copy_from_slice(&0x40u32.to_le_bytes());
    blob[pcln_offset + 12..pcln_offset + 16].copy_from_slice(&(func2 as u32).to_le_bytes());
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
    let funcs = parse_pclntab(&blob, &["authclient.checkFreeTierEligibility"], map);
    assert_eq!(funcs.len(), 1);
    assert_eq!(funcs[0].start, 0x4000);
    assert_eq!(funcs[0].end, 0x4040);
    assert!(funcs[0].name.ends_with("checkFreeTierEligibility"));
}

#[test]
fn an_unrelated_or_corrupt_blob_yields_nothing() {
    let funcs = parse_pclntab(b"not a pclntab", &["checkFreeTierEligibility"], |_| Some(0));
    assert_eq!(funcs, Vec::<FuncRange>::new());
}
