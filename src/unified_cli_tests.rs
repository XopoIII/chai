use super::*;

const ENV_NAME: &[u8] = b"google3/third_party/jetski/cli/env/env.IsOnOrDefault\0";
const UNIFIED_NAME: &[u8] =
    b"google3/third_party/jetski/language_server/auth_client/authclient.unifiedLoginEnabled\0";

struct Func<'a> {
    name: &'a [u8],
    file_offset: usize,
}

fn build_elf(machine: u16, funcs: &[Func<'_>], text: &[u8], rodata: &[u8]) -> Vec<u8> {
    let mut data = vec![0u8; 0x6000];
    data[..4].copy_from_slice(b"\x7fELF");
    data[4] = 2;
    data[5] = 1;
    data[0x12..0x14].copy_from_slice(&machine.to_le_bytes());
    data[0x28..0x30].copy_from_slice(&0x4000u64.to_le_bytes());
    data[0x3a..0x3c].copy_from_slice(&64u16.to_le_bytes());
    data[0x3c..0x3e].copy_from_slice(&5u16.to_le_bytes());
    data[0x3e..0x40].copy_from_slice(&4u16.to_le_bytes());
    let mut names = vec![0u8; 128];
    let raw_names = b"\0.text\0.rodata\0.gopclntab\0.shstrtab\0";
    names[..raw_names.len()].copy_from_slice(raw_names);
    data[0x5000..0x5000 + names.len()].copy_from_slice(&names);
    let mut section = |index: usize, name: u32, va: u64, offset: u64, size: u64| {
        let at = 0x4000 + index * 64;
        data[at..at + 4].copy_from_slice(&name.to_le_bytes());
        data[at + 4..at + 8].copy_from_slice(&1u32.to_le_bytes());
        data[at + 16..at + 24].copy_from_slice(&va.to_le_bytes());
        data[at + 24..at + 32].copy_from_slice(&offset.to_le_bytes());
        data[at + 32..at + 40].copy_from_slice(&size.to_le_bytes());
    };
    section(1, 1, 0x401000, 0x1000, 0x1000);
    section(2, 7, 0x402000, 0x2000, 0x1000);
    section(3, 15, 0x403000, 0x3000, 0x800);
    section(4, 26, 0, 0x5000, names.len() as u64);
    data[0x1000..0x1000 + text.len()].copy_from_slice(text);
    data[0x2000..0x2000 + rodata.len()].copy_from_slice(rodata);
    let blob = 0x3000usize;
    data[blob..blob + 4].copy_from_slice(&0xffff_fff1u32.to_le_bytes());
    data[blob + 6] = 1;
    data[blob + 7] = 8;
    data[blob + 8..blob + 16].copy_from_slice(&(funcs.len() as u64).to_le_bytes());
    data[blob + 24..blob + 32].copy_from_slice(&0x401000u64.to_le_bytes());
    let funcname = 0x100usize;
    let pcln = 0x300usize;
    data[blob + 32..blob + 40].copy_from_slice(&(funcname as u64).to_le_bytes());
    data[blob + 64..blob + 72].copy_from_slice(&(pcln as u64).to_le_bytes());
    let mut cursor = funcname;
    let mut offsets = Vec::new();
    for func in funcs {
        offsets.push(cursor);
        data[blob + cursor..blob + cursor + func.name.len()].copy_from_slice(func.name);
        cursor += func.name.len();
        cursor = (cursor + 7) & !7;
    }
    for (index, func) in funcs.iter().enumerate() {
        let entry = (func.file_offset - 0x1000) as u32;
        let func_off = 0x80u32 + index as u32 * 0x20;
        let at = blob + pcln + index * 8;
        data[at..at + 4].copy_from_slice(&entry.to_le_bytes());
        data[at + 4..at + 8].copy_from_slice(&func_off.to_le_bytes());
        let name_off = (offsets[index] - funcname) as i32;
        let record = blob + pcln + func_off as usize;
        data[record + 4..record + 8].copy_from_slice(&name_off.to_le_bytes());
    }
    data
}

fn literal_and_decoy() -> Vec<u8> {
    let mut rodata = vec![0u8; 0x100];
    rodata[..ENV_LITERAL.len()].copy_from_slice(ENV_LITERAL);
    rodata[0x50..0x50 + 17].copy_from_slice(b"AGY_CLI_HIDE_LOGO");
    rodata
}

fn x64_fixture() -> Vec<u8> {
    let mut text = vec![0u8; 0x1000];
    let env = 0x1000usize;
    let unified = 0x1080usize;
    let caller1 = 0x1100usize;
    let caller2 = 0x1200usize;
    let decoy = 0x1300usize;
    text[0] = 0xC3;
    let mut put = |at: usize, literal_va: u64, with_nops: bool| {
        let base = 0x401000 + (at - 0x1000);
        let target = if literal_va == 0x402000 {
            0x402000
        } else {
            0x402050
        };
        let disp = i64::from(target) - i64::try_from(base + 7).expect("pc");
        let start = at - 0x1000;
        text[start..start + 3].copy_from_slice(&[0x48, 0x8D, 0x05]);
        text[start + 3..start + 7].copy_from_slice(&(disp as i32).to_le_bytes());
        text[start + 7..start + 12].copy_from_slice(&X64_NEEDLE);
        text[start + 12..start + 17].copy_from_slice(&[0xB9, 1, 0, 0, 0]);
        let mut call = start + 17;
        if with_nops {
            text[call..call + 2].copy_from_slice(&[0x66, 0x90]);
            call += 2;
            text[call..call + 3].copy_from_slice(&[0x0F, 0x1F, 0x00]);
            call += 3;
        }
        let next = i64::try_from(base + (call - start) + 5).expect("pc");
        let rel = i64::try_from(0x401000 + (env - 0x1000)).expect("env") - next;
        text[call] = 0xE8;
        text[call + 1..call + 5].copy_from_slice(&(rel as i32).to_le_bytes());
        text[call + 5] = 0xC3;
    };
    put(unified, 0x402000, false);
    put(caller1, 0x402000, false);
    put(caller2, 0x402000, true);
    put(decoy, 0x402050, false);
    let funcs = [
        Func {
            name: ENV_NAME,
            file_offset: env,
        },
        Func {
            name: UNIFIED_NAME,
            file_offset: unified,
        },
        Func {
            name: b"caller.one\0",
            file_offset: caller1,
        },
        Func {
            name: b"caller.two\0",
            file_offset: caller2,
        },
        Func {
            name: b"caller.decoy\0",
            file_offset: decoy,
        },
    ];
    build_elf(0x3e, &funcs, &text, &literal_and_decoy())
}

fn adrp(rd: u32, pc_va: u64, target_va: u64) -> u32 {
    let pages = ((target_va & !0xFFF) as i64 - (pc_va & !0xFFF) as i64) >> 12;
    let imm = pages as u32;
    0x9000_0000 | ((imm & 3) << 29) | (((imm >> 2) & 0x7FFFF) << 5) | rd
}

fn arm64_fixture() -> Vec<u8> {
    let mut text = vec![0u8; 0x1000];
    let env = 0x1000usize;
    let unified = 0x1040usize;
    let caller1 = 0x1080usize;
    let caller2 = 0x1180usize;
    let decoy = 0x1280usize;
    text[0..4].copy_from_slice(&0xD65F_03C0u32.to_le_bytes());
    let mut put_words = |at: usize, words: &[u32]| {
        let start = at - 0x1000;
        for (index, word) in words.iter().enumerate() {
            text[start + index * 4..start + index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
    };
    let env_va = 0x401000u64;
    let bl_env = |at_file: usize, pos: usize| -> u32 {
        let delta = i64::try_from(env_va).expect("env")
            - i64::try_from(0x401000u64 + (at_file + pos - 0x1000) as u64).expect("pc");
        0x9400_0000 | (((delta / 4) as i32 as u32) & 0x03FF_FFFF)
    };
    let unified_va = 0x401000 + (unified - 0x1000) as u64;
    put_words(
        unified,
        &[
            adrp(0, unified_va, 0x402000),
            0x9100_0000,
            0xD280_0221,
            0xB240_03E2,
            bl_env(unified, 16),
            0xD65F_03C0,
        ],
    );
    let c1_va = 0x401000 + (caller1 - 0x1000) as u64;
    put_words(
        caller1,
        &[
            adrp(0, c1_va, 0x402000),
            0x9100_0000,
            0xD280_0221,
            0xB240_03E2,
            bl_env(caller1, 16),
            0xD65F_03C0,
        ],
    );
    let c2_va = 0x401000 + (caller2 - 0x1000) as u64;
    put_words(
        caller2,
        &[
            0xB240_03E2,
            0x3903_1BE2,
            adrp(0, c2_va + 8, 0x402000),
            0x9100_0000,
            0xD280_0221,
            bl_env(caller2, 20),
            0xD65F_03C0,
        ],
    );
    let d_va = 0x401000 + (decoy - 0x1000) as u64;
    put_words(
        decoy,
        &[
            adrp(0, d_va, 0x402000),
            0x9100_0050,
            0xD280_0221,
            0xB240_03E2,
            bl_env(decoy, 16),
            0xD65F_03C0,
        ],
    );
    let funcs = [
        Func {
            name: ENV_NAME,
            file_offset: env,
        },
        Func {
            name: UNIFIED_NAME,
            file_offset: unified,
        },
        Func {
            name: b"caller.one\0",
            file_offset: caller1,
        },
        Func {
            name: b"caller.two\0",
            file_offset: caller2,
        },
        Func {
            name: b"caller.decoy\0",
            file_offset: decoy,
        },
    ];
    build_elf(0xb7, &funcs, &text, &literal_and_decoy())
}

#[test]
fn x64_stock_sites_are_found_and_patched() {
    let mut data = x64_fixture();
    let stock = analyze(&data).expect("stock analysis");
    assert_eq!(stock.stock.len(), 2);
    assert_eq!(stock.stock[0].offset, 0x110C);
    assert_eq!(stock.stock[1].offset, 0x120C);
    assert!(!stock.stock.iter().any(|site| site.offset < 0x1100));
    for site in &stock.stock {
        data[site.offset..site.offset + site.bytes.len()].copy_from_slice(&site.bytes);
    }
    let patched = analyze(&data).expect("patched analysis");
    assert_eq!(patched.stock, Vec::new());
    assert_eq!(patched.patched, vec![0x110C, 0x120C]);
}

#[test]
fn x64_mixed_or_malformed_sites_are_refused() {
    let mut data = x64_fixture();
    let stock = analyze(&data).expect("stock");
    let site = &stock.stock[0];
    data[site.offset + 1] = 0;
    assert!(analyze(&data).is_err());

    let mut data = x64_fixture();
    let stock = analyze(&data).expect("stock");
    let site = &stock.stock[0];
    data[site.offset..site.offset + site.bytes.len()].copy_from_slice(&site.bytes);
    let error = analyze(&data).expect_err("mixed sites");
    assert!(error.contains("mixed"), "{error}");

    let mut data = x64_fixture();
    data[0x110C + 1] = 2;
    let error = analyze(&data).expect_err("bad default");
    assert!(error.contains("encoding mismatch"), "{error}");
}

#[test]
fn arm64_normal_and_shared_sites_are_patched_in_place() {
    let mut data = arm64_fixture();
    let stock = analyze(&data).expect("stock analysis");
    assert_eq!(stock.stock.len(), 2);
    assert_eq!(stock.stock[0].offset, 0x108C);
    assert_eq!(stock.stock[0].bytes, 0xAA1F_03E2u32.to_le_bytes());
    assert_eq!(stock.stock[1].offset, 0x1194);
    assert_eq!(stock.stock[1].bytes, 0x5280_0000u32.to_le_bytes());
    for site in &stock.stock {
        data[site.offset..site.offset + site.bytes.len()].copy_from_slice(&site.bytes);
    }
    let patched = analyze(&data).expect("patched analysis");
    assert_eq!(patched.stock, Vec::new());
    assert_eq!(patched.patched, vec![0x108C, 0x1194]);
}

#[test]
fn arm64_mixed_or_malformed_sites_are_refused() {
    let mut data = arm64_fixture();
    let stock = analyze(&data).expect("stock");
    let site = &stock.stock[0];
    data[site.offset..site.offset + site.bytes.len()].copy_from_slice(&site.bytes);
    let error = analyze(&data).expect_err("mixed sites");
    assert!(error.contains("mixed"), "{error}");

    let mut data = arm64_fixture();
    data[0x108C..0x1090].copy_from_slice(&0xD280_0042u32.to_le_bytes());
    let error = analyze(&data).expect_err("bad default");
    assert!(error.contains("encoding mismatch"), "{error}");
}

#[test]
fn a_binary_without_the_symbol_is_absent() {
    assert_eq!(
        analyze(b"not a go binary").expect("absent"),
        Analysis::default()
    );
}
