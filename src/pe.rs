//! PE checksum and signature fixup after patching a Windows binary.
//!
//! Replacing bytes invalidates the Authenticode certificate table and the
//! checksum stored in the optional header. The patched image is still valid,
//! but clearing the stale certificate directory, clearing the
//! `FORCE_INTEGRITY` flag and recomputing the checksum keeps Windows happy.
//! The original bytes, including the certificate table, stay in the backup.

const FORCE_INTEGRITY: u16 = 0x0080;

/// Fixes up the PE headers of `buf` when it starts with a valid PE image.
pub(crate) fn fixup_if_pe(buf: &mut [u8]) {
    if buf.len() < 0x40 || buf[0] != b'M' || buf[1] != b'Z' {
        return;
    }
    // The DOS header stores a 32-bit offset to the PE signature at 0x3c.
    let Some(pe_offset) = read_u32(buf, 0x3c).map(|value| value as usize) else {
        return;
    };
    if pe_offset + 24 > buf.len() || buf.get(pe_offset..pe_offset + 4) != Some(b"PE\0\0") {
        return;
    }
    let optional = pe_offset + 24;
    if optional + 72 > buf.len() {
        return;
    }
    let magic = read_u16(buf, optional).unwrap_or(0);
    let security = match magic {
        0x10b => optional + 128,
        0x20b => optional + 144,
        _ => return,
    };
    let checksum_offset = optional + 64;
    let dll_chars_offset = optional + 70;
    if checksum_offset + 4 > buf.len() || dll_chars_offset + 2 > buf.len() {
        return;
    }

    let mut certificate = None;
    if security + 8 <= buf.len() {
        let offset = read_u32(buf, security).unwrap_or(0) as usize;
        let size = read_u32(buf, security + 4).unwrap_or(0) as usize;
        if offset > 0 && size > 0 && offset <= buf.len() {
            certificate = Some((offset, size.min(buf.len() - offset)));
        }
        buf[security..security + 8].fill(0);
    }
    let dll_chars = read_u16(buf, dll_chars_offset).unwrap_or(0);
    if dll_chars & FORCE_INTEGRITY != 0 {
        write_u16(buf, dll_chars_offset, dll_chars & !FORCE_INTEGRITY);
    }

    write_u32(buf, checksum_offset, 0);
    let checksum = pe_checksum(buf, certificate, checksum_offset);
    write_u32(buf, checksum_offset, checksum);
}

/// Standard Windows PE checksum: 16-bit one's complement sum, skipping the
/// checksum field and the certificate table, plus the file length.
fn pe_checksum(buf: &[u8], certificate: Option<(usize, usize)>, checksum_offset: usize) -> u32 {
    let mut sum: u64 = 0;
    let mut index = 0usize;
    while index < buf.len() {
        if index + 1 >= buf.len() {
            sum += u64::from(buf[index]);
            break;
        }
        let in_checksum = index == checksum_offset || index + 1 == checksum_offset;
        let in_certificate = certificate
            .is_some_and(|(start, size)| index >= start && index < start.saturating_add(size));
        if !in_checksum && !in_certificate {
            let word = u16::from_le_bytes([buf[index], buf[index + 1]]);
            sum += u64::from(word);
            sum = (sum & 0xffff) + (sum >> 16);
        }
        index += 2;
    }
    sum = (sum & 0xffff) + (sum >> 16);
    (sum as u32).wrapping_add(buf.len() as u32)
}

fn read_u16(buf: &[u8], offset: usize) -> Option<u16> {
    buf.get(offset..offset + 2)
        .and_then(|bytes| <[u8; 2]>::try_from(bytes).ok())
        .map(u16::from_le_bytes)
}

fn read_u32(buf: &[u8], offset: usize) -> Option<u32> {
    buf.get(offset..offset + 4)
        .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
        .map(u32::from_le_bytes)
}

fn write_u16(buf: &mut [u8], offset: usize, value: u16) {
    if let Some(slot) = buf.get_mut(offset..offset + 2) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
}

fn write_u32(buf: &mut [u8], offset: usize, value: u32) {
    if let Some(slot) = buf.get_mut(offset..offset + 4) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_pe32_plus() -> Vec<u8> {
        let mut data = vec![0u8; 0x200];
        data[0..2].copy_from_slice(b"MZ");
        data[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        data[0x40..0x44].copy_from_slice(b"PE\0\0");
        let optional = 0x40 + 24;
        data[optional..optional + 2].copy_from_slice(&0x20bu16.to_le_bytes());
        // FORCE_INTEGRITY is set.
        data[optional + 70..optional + 72].copy_from_slice(&FORCE_INTEGRITY.to_le_bytes());
        // A certificate table at the end of the file.
        let security = optional + 144;
        data[security..security + 4].copy_from_slice(&0x100u32.to_le_bytes());
        data[security + 4..security + 8].copy_from_slice(&0x100u32.to_le_bytes());
        data
    }

    #[test]
    fn a_patched_pe_gets_a_clean_checksum_and_no_force_integrity() {
        let mut data = fake_pe32_plus();
        fixup_if_pe(&mut data);
        let optional = 0x40 + 24;
        let checksum = read_u32(&data, optional + 64).unwrap_or(0);
        assert_ne!(checksum, 0);
        let dll_chars = read_u16(&data, optional + 70).unwrap_or(0x80);
        assert_eq!(dll_chars & FORCE_INTEGRITY, 0);
        let security = optional + 144;
        assert_eq!(&data[security..security + 8], &[0u8; 8]);
    }

    #[test]
    fn a_non_pe_buffer_is_left_alone() {
        let mut data = b"not a pe file".to_vec();
        let original = data.clone();
        fixup_if_pe(&mut data);
        assert_eq!(data, original);
    }
}
