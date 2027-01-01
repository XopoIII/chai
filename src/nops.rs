//! x86-64 no-op padding used to align branches.
//!
//! Go's assembler emits multi-byte NOPs before conditional jumps, for example
//! `66 90` (operand-size prefix plus `xchg eax,eax`) for the Intel JCC erratum
//! padding. The gate analyzers treat padding as part of the surrounding
//! instruction sequence instead of requiring the branch to follow immediately.

/// Returns the first offset at or after `pos` that is not a NOP instruction.
pub(crate) fn skip_x64(data: &[u8], mut pos: usize) -> usize {
    loop {
        let mut probe = pos;
        while matches!(data.get(probe), Some(&0x66) | Some(&0x2E)) {
            probe += 1;
        }
        if data.get(probe) == Some(&0x90) {
            pos = probe + 1;
            continue;
        }
        if data.get(probe) == Some(&0x0F)
            && data.get(probe + 1) == Some(&0x1F)
            && let Some(length) = modrm_length(data, probe + 2)
        {
            pos = probe + 2 + length;
            continue;
        }
        break;
    }
    pos
}

/// Length of the `ModRM` byte (and SIB or displacement) of `0F 1F /0`.
fn modrm_length(data: &[u8], offset: usize) -> Option<usize> {
    let modrm = *data.get(offset)?;
    if (modrm >> 3) & 7 != 0 {
        return None;
    }
    let mode = modrm >> 6;
    let rm = modrm & 7;
    if mode == 3 {
        return Some(1);
    }
    let mut length = 1usize;
    let mut base = rm;
    if rm == 4 {
        base = *data.get(offset + 1)? & 7;
        length += 1;
    }
    match mode {
        0 => {
            if base == 5 {
                length += 4;
            }
        }
        1 => length += 1,
        2 => length += 4,
        _ => {}
    }
    (offset
        .checked_add(length)
        .is_some_and(|end| end <= data.len()))
    .then_some(length)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_single_and_two_byte_nops() {
        let data = [0x90, 0x66, 0x90, 0x48, 0x85];
        assert_eq!(skip_x64(&data, 0), 3);
    }

    #[test]
    fn skips_multi_byte_nops_with_and_without_prefixes() {
        let data = [
            0x0F, 0x1F, 0x00, 0x0F, 0x1F, 0x44, 0x00, 0x00, 0x66, 0x0F, 0x1F, 0x44, 0x00, 0x00,
            0x31, 0xC0,
        ];
        assert_eq!(skip_x64(&data, 0), 14);
        assert_eq!(skip_x64(&data, 3), 14);
    }

    #[test]
    fn leaves_a_non_nop_instruction_alone() {
        let data = [0x0F, 0x85, 0x00, 0x00];
        assert_eq!(skip_x64(&data, 0), 0);
    }

    #[test]
    fn refuses_a_truncated_multi_byte_nop() {
        let data = [0x0F, 0x1F, 0x44, 0x00];
        assert_eq!(skip_x64(&data, 0), 0);
    }
}
