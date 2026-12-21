//! Minimal Go `.gopclntab` reader for adaptive binary patching.
//!
//! Antigravity's `language_server` and `agy` are Go binaries. When a new build
//! moves instructions around, a global byte signature stops matching even
//! though the gate still lives in the same Go function. This module resolves
//! the file-offset range of a handful of named functions from the Go symbol
//! table in ELF64, PE32+ and Mach-O (including fat/universal) containers,
//! using only `std`. The caller can then search for its instruction pattern
//! inside that function instead of the whole 200 MB file.

mod meta;

/// CPU architecture of a binary slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arch {
    X64,
    Arm64,
    Unknown,
}

/// A named Go function and its byte range in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FuncRange {
    pub(crate) name: String,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) arch: Arch,
    /// File offset of the container slice this function belongs to.
    pub(crate) slice: usize,
}

/// One mapped section of a binary container.
#[derive(Debug, Clone)]
struct Section {
    name: String,
    file_offset: usize,
    size: usize,
    va: u64,
}

/// Finds every function whose name ends with one of `suffixes`.
pub(crate) fn find_functions(data: &[u8], suffixes: &[&str]) -> Vec<FuncRange> {
    let mut found = Vec::new();
    for (base, slice) in slices(data) {
        let sections = parse_sections(slice, base);
        if sections.is_empty() {
            continue;
        }
        let Some(pcln) = meta::find_pclntab(slice, base, &sections) else {
            continue;
        };
        let relative = pcln.file_offset.saturating_sub(base);
        let end = relative.saturating_add(pcln.size).min(slice.len());
        if relative >= slice.len() || end <= relative {
            continue;
        }
        let map = |va: u64| map_va(&sections, va);
        let mut funcs = parse_pclntab(
            data,
            &slice[relative..end],
            pcln.va,
            &sections,
            suffixes,
            map,
        );
        let arch = meta::arch_of(slice);
        for func in &mut funcs {
            func.arch = arch;
            func.slice = base;
        }
        found.append(&mut funcs);
    }
    found.sort_by_key(|func| func.start);
    found.dedup_by_key(|func| func.start);
    found
}

/// Returns `(base_offset_in_file, slice)` for thin or fat Mach-O/ELF/PE files.
fn slices(data: &[u8]) -> Vec<(usize, &[u8])> {
    if data.len() >= 8 && data[0..4] == [0xca, 0xfe, 0xba, 0xbe] {
        // 32-bit fat header, big-endian fields.
        let count = u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize;
        let mut out = Vec::new();
        for index in 0..count.min(16) {
            let entry = 8 + index * 20;
            let Some(bytes) = data.get(entry..entry + 20) else {
                break;
            };
            let offset = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
            let size = u32::from_be_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
            if let Some(slice) = data.get(offset..offset.saturating_add(size)) {
                out.push((offset, slice));
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    if data.len() >= 8 && data[0..4] == [0xca, 0xfe, 0xba, 0xbf] {
        let count = u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize;
        let mut out = Vec::new();
        for index in 0..count.min(16) {
            let entry = 8 + index * 32;
            let Some(bytes) = data.get(entry..entry + 32) else {
                break;
            };
            let offset = u64::from_be_bytes([
                bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                bytes[15],
            ]) as usize;
            let size = u64::from_be_bytes([
                bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22],
                bytes[23],
            ]) as usize;
            if let Some(slice) = data.get(offset..offset.saturating_add(size)) {
                out.push((offset, slice));
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    vec![(0, data)]
}

fn parse_sections(data: &[u8], base: usize) -> Vec<Section> {
    if data.len() >= 64 && &data[0..4] == b"\x7fELF" {
        parse_elf(data, base)
    } else if data.len() >= 64 && data[0] == b'M' && data[1] == b'Z' {
        parse_pe(data, base)
    } else if data.len() >= 32 && data[0..4] == [0xcf, 0xfa, 0xed, 0xfe] {
        parse_macho(data, base)
    } else {
        Vec::new()
    }
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        data.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_u64(data: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        data.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

fn c_string(data: &[u8], offset: usize, max: usize) -> Option<String> {
    let tail = data.get(offset..offset.checked_add(max)?)?;
    let end = tail.iter().position(|byte| *byte == 0)?;
    Some(String::from_utf8_lossy(&tail[..end]).into_owned())
}

fn parse_elf(data: &[u8], base: usize) -> Vec<Section> {
    if data.get(4) != Some(&2) || data.get(5) != Some(&1) {
        return Vec::new();
    }
    let Some(shoff) = read_u64(data, 0x28).map(|value| value as usize) else {
        return Vec::new();
    };
    let Some(shentsize) = read_u16(data, 0x3a).map(usize::from) else {
        return Vec::new();
    };
    let Some(shnum) = read_u16(data, 0x3c).map(usize::from) else {
        return Vec::new();
    };
    let Some(shstrndx) = read_u16(data, 0x3e).map(usize::from) else {
        return Vec::new();
    };
    if shentsize < 64 || shoff >= data.len() || shstrndx >= shnum {
        return Vec::new();
    }
    let names_header = shoff + shstrndx * shentsize;
    let Some(names_offset) = read_u64(data, names_header + 24).map(|value| value as usize) else {
        return Vec::new();
    };
    let Some(names_size) = read_u64(data, names_header + 32).map(|value| value as usize) else {
        return Vec::new();
    };
    let Some(names) = data.get(names_offset..names_offset.saturating_add(names_size)) else {
        return Vec::new();
    };
    let mut sections = Vec::new();
    for index in 0..shnum {
        let header = shoff + index * shentsize;
        if header + 64 > data.len() {
            break;
        }
        let Some(name_index) = read_u32(data, header).map(|value| value as usize) else {
            continue;
        };
        let name = c_string(names, name_index, 64).unwrap_or_default();
        let Some(va) = read_u64(data, header + 16) else {
            continue;
        };
        let Some(offset) = read_u64(data, header + 24).map(|value| value as usize) else {
            continue;
        };
        let Some(size) = read_u64(data, header + 32).map(|value| value as usize) else {
            continue;
        };
        sections.push(Section {
            name,
            file_offset: base.saturating_add(offset),
            size,
            va,
        });
    }
    sections
}

fn parse_pe(data: &[u8], base: usize) -> Vec<Section> {
    let Some(pe_offset) = read_u32(data, 0x3c).map(|value| value as usize) else {
        return Vec::new();
    };
    if data.get(pe_offset..pe_offset + 4) != Some(b"PE\0\0") {
        return Vec::new();
    }
    let Some(count) = read_u16(data, pe_offset + 6).map(usize::from) else {
        return Vec::new();
    };
    let Some(symbols_offset) = read_u32(data, pe_offset + 12).map(|value| value as usize) else {
        return Vec::new();
    };
    let Some(symbols_count) = read_u32(data, pe_offset + 16).map(|value| value as usize) else {
        return Vec::new();
    };
    let Some(optional_size) = read_u16(data, pe_offset + 20).map(usize::from) else {
        return Vec::new();
    };
    let optional = pe_offset + 24;
    let magic = read_u16(data, optional).unwrap_or(0);
    let image_base = match magic {
        0x10b => read_u32(data, optional + 28).map_or(0, u64::from),
        0x20b => read_u64(data, optional + 24).unwrap_or(0),
        _ => 0,
    };
    let string_table = symbols_offset.saturating_add(symbols_count.saturating_mul(18));
    let mut sections = Vec::new();
    let table = optional + optional_size;
    for index in 0..count {
        let header = table + index * 40;
        if header + 40 > data.len() {
            break;
        }
        let raw_name = &data[header..header + 8];
        let trimmed = raw_name
            .iter()
            .position(|byte| *byte == 0)
            .map_or(raw_name, |end| &raw_name[..end]);
        let mut name = String::from_utf8_lossy(trimmed).into_owned();
        if let Some(rest) = name.strip_prefix('/')
            && let Ok(offset) = rest.parse::<usize>()
            && string_table
                .checked_add(offset)
                .and_then(|start| start.checked_add(64))
                .is_some_and(|end| end <= data.len())
            && let Some(long) = c_string(data, string_table + offset, 64)
        {
            name = long;
        }
        let Some(virtual_address) = read_u32(data, header + 12).map(u64::from) else {
            continue;
        };
        let Some(raw_size) = read_u32(data, header + 16).map(|value| value as usize) else {
            continue;
        };
        let Some(raw_offset) = read_u32(data, header + 20).map(|value| value as usize) else {
            continue;
        };
        if raw_size == 0 || raw_offset >= data.len() {
            continue;
        }
        sections.push(Section {
            name,
            file_offset: base.saturating_add(raw_offset),
            size: raw_size.min(data.len() - raw_offset),
            va: image_base.wrapping_add(virtual_address),
        });
    }
    sections
}

fn parse_macho(data: &[u8], base: usize) -> Vec<Section> {
    let Some(ncmds) = read_u32(data, 16).map(|value| value as usize) else {
        return Vec::new();
    };
    let mut cursor = 32usize;
    let mut sections = Vec::new();
    for _ in 0..ncmds {
        let Some(cmd) = read_u32(data, cursor) else {
            break;
        };
        let Some(size) = read_u32(data, cursor + 4).map(|value| value as usize) else {
            break;
        };
        if size < 8 || cursor + size > data.len() {
            break;
        }
        if cmd == 0x19 && size >= 72 {
            let Some(nsects) = read_u32(data, cursor + 64).map(|value| value as usize) else {
                cursor += size;
                continue;
            };
            let mut section_cursor = cursor + 72;
            for _ in 0..nsects.min(64) {
                if section_cursor + 80 > cursor + size {
                    break;
                }
                let sect_bytes = &data[section_cursor..section_cursor + 16];
                let end = sect_bytes.iter().position(|byte| *byte == 0).unwrap_or(16);
                let name = String::from_utf8_lossy(&sect_bytes[..end]).into_owned();
                let Some(va) = read_u64(data, section_cursor + 32) else {
                    break;
                };
                let Some(length) = read_u64(data, section_cursor + 40).map(|value| value as usize)
                else {
                    break;
                };
                let Some(offset) = read_u32(data, section_cursor + 48).map(|value| value as usize)
                else {
                    break;
                };
                if offset < data.len() {
                    sections.push(Section {
                        name,
                        file_offset: base.saturating_add(offset),
                        size: length.min(data.len() - offset),
                        va,
                    });
                }
                section_cursor += 80;
            }
        }
        cursor += size;
    }
    sections
}

fn map_va(sections: &[Section], va: u64) -> Option<usize> {
    for section in sections {
        let Some(end) = section.va.checked_add(section.size as u64) else {
            continue;
        };
        if va >= section.va && va < end {
            return Some(
                section
                    .file_offset
                    .saturating_add((va - section.va) as usize),
            );
        }
    }
    None
}

/// Virtual address of a file offset inside a mapped section.
pub(crate) fn offset_to_va(data: &[u8], offset: usize) -> Option<u64> {
    for (base, slice) in slices(data) {
        for section in parse_sections(slice, base) {
            let end = section.file_offset.saturating_add(section.size);
            if offset >= section.file_offset && offset < end {
                return Some(
                    section
                        .va
                        .wrapping_add((offset - section.file_offset) as u64),
                );
            }
        }
    }
    None
}

/// File offset of a virtual address inside a mapped section.
pub(crate) fn va_to_offset(data: &[u8], va: u64) -> Option<usize> {
    for (base, slice) in slices(data) {
        let sections = parse_sections(slice, base);
        if let Some(offset) = map_va(&sections, va)
            && offset < data.len()
        {
            return Some(offset);
        }
    }
    None
}

/// Parses a `.gopclntab` blob and resolves matching function ranges.
#[expect(
    clippy::too_many_lines,
    reason = "pcHeader validation and function table parsing stay together"
)]
fn parse_pclntab(
    data: &[u8],
    blob: &[u8],
    pc_header_va: u64,
    sections: &[Section],
    suffixes: &[&str],
    map: impl Fn(u64) -> Option<usize>,
) -> Vec<FuncRange> {
    if blob.len() < 72 {
        return Vec::new();
    }
    let magic = read_u32(blob, 0).unwrap_or(0);
    if magic != 0xffff_fff1 && magic != 0xffff_fff0 {
        return Vec::new();
    }
    let pointer = usize::from(blob.get(7).copied().unwrap_or(0));
    if pointer != 4 && pointer != 8 {
        return Vec::new();
    }
    let word = |offset: usize| -> Option<u64> {
        if pointer == 8 {
            read_u64(blob, offset)
        } else {
            read_u32(blob, offset).map(u64::from)
        }
    };
    let Some(nfunc) = word(8).map(|value| value as usize) else {
        return Vec::new();
    };
    let Some(header_text_start) = word(8 + pointer * 2) else {
        return Vec::new();
    };
    let Some(funcname_offset) = word(8 + pointer * 3).map(|value| value as usize) else {
        return Vec::new();
    };
    let Some(pcln_offset) = word(8 + pointer * 7).map(|value| value as usize) else {
        return Vec::new();
    };
    if nfunc == 0 || nfunc > 5_000_000 || funcname_offset >= blob.len() || pcln_offset >= blob.len()
    {
        return Vec::new();
    }
    // Go 1.26+ leaves pcHeader.textStart zero and keeps the address in
    // runtime.firstmoduledata instead.
    let text_start = if header_text_start != 0 {
        header_text_start
    } else {
        meta::resolve_text_start(
            data,
            sections,
            pc_header_va,
            funcname_offset as u64,
            pcln_offset as u64,
        )
        .or_else(|| meta::text_section_va(sections))
        .unwrap_or(0)
    };
    let entry_size = 8usize;
    if pcln_offset.saturating_add(nfunc.saturating_mul(entry_size)) > blob.len() {
        return Vec::new();
    }
    let entry_offset =
        |index: usize| -> Option<u32> { read_u32(blob, pcln_offset + index * entry_size) };
    let func_offset =
        |index: usize| -> Option<u32> { read_u32(blob, pcln_offset + index * entry_size + 4) };
    let mut found = Vec::new();
    for index in 0..nfunc {
        let Some(funcoff) =
            func_offset(index).and_then(|value| pcln_offset.checked_add(value as usize))
        else {
            continue;
        };
        let Some(end_of_header) = funcoff.checked_add(8) else {
            continue;
        };
        if blob.get(funcoff..end_of_header).is_none() {
            continue;
        }
        let Some(name_off) = read_u32(blob, funcoff + 4).map(|value| value as i32) else {
            continue;
        };
        let Some(name_start) = funcname_offset.checked_add(name_off as usize) else {
            continue;
        };
        let Some(name) = c_string(blob, name_start, 512) else {
            continue;
        };
        if !suffixes.iter().any(|suffix| name.ends_with(suffix)) {
            continue;
        }
        let Some(entry) = entry_offset(index).map(u64::from) else {
            continue;
        };
        let Some(start) = map(text_start.wrapping_add(entry)) else {
            continue;
        };
        let end = if index + 1 < nfunc {
            entry_offset(index + 1)
                .and_then(|next| map(text_start.wrapping_add(u64::from(next))))
                .unwrap_or(start.saturating_add(0x1000))
        } else {
            start.saturating_add(0x1000)
        };
        found.push(FuncRange {
            name,
            start,
            end: end.max(start + 1),
            arch: Arch::Unknown,
            slice: 0,
        });
    }
    found
}

#[cfg(test)]
#[path = "gopclntab_tests.rs"]
mod tests;
