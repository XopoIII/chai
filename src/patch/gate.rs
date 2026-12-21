//! One gate located in the CLI binary and the bytes that flip it.

/// A gate located by instruction analysis rather than a fixed signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BranchPatch {
    pub(super) offset: usize,
    pub(super) len: u8,
    pub(super) bytes: [u8; 6],
    pub(super) label: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gate {
    /// arm64: the flag load `LDRB W2,[X0,#8]` becomes `MOV W2,#1`.
    Arm64(usize),
    /// `x86_64`: the flag comparison is replaced with four NOPs.
    X64Long(usize),
    /// `x86_64` with the flag checked in a backend helper.
    X64Backend(usize),
    /// A branch found by the adaptive free-tier analyzer.
    Adaptive(BranchPatch),
    /// The entry of `authclient.unifiedLoginEnabled` forced to return false.
    UnifiedLogin {
        offset: usize,
        arch: crate::gopclntab::Arch,
    },
}

impl Gate {
    pub(super) fn patched(self) -> ([u8; 8], usize) {
        match self {
            Gate::Arm64(_) => ([0x22, 0x00, 0x80, 0x52, 0, 0, 0, 0], 4),
            Gate::X64Long(_) | Gate::X64Backend(_) => ([0x90, 0x90, 0x90, 0x90, 0, 0, 0, 0], 4),
            Gate::Adaptive(patch) => {
                let mut bytes = [0u8; 8];
                let len = usize::from(patch.len).min(6);
                bytes[..len].copy_from_slice(&patch.bytes[..len]);
                (bytes, len)
            }
            Gate::UnifiedLogin { arch, .. } => {
                let source = crate::unified::patch_bytes(arch).unwrap_or(&[]);
                let mut bytes = [0u8; 8];
                let len = source.len().min(8);
                bytes[..len].copy_from_slice(&source[..len]);
                (bytes, len)
            }
        }
    }

    pub(super) fn offset(self) -> usize {
        match self {
            Gate::Arm64(offset)
            | Gate::X64Long(offset)
            | Gate::X64Backend(offset)
            | Gate::UnifiedLogin { offset, .. } => offset,
            Gate::Adaptive(patch) => patch.offset,
        }
    }

    pub(super) fn name(self, data: &[u8]) -> &'static str {
        match self {
            Gate::Arm64(_) => "arm64",
            Gate::X64Long(_) => "x86_64",
            Gate::X64Backend(offset) => {
                // The login helper moves the auth result to RAX before the
                // call; the consumer-plan helper (CLI 1.5.28+) has other bytes
                // after the branch. Both need patching.
                if data.get(offset + 10..offset + 13) == Some(&[0x48, 0x89, 0xC8]) {
                    "x86_64-backend"
                } else {
                    "x86_64-plan"
                }
            }
            Gate::Adaptive(patch) => patch.label,
            Gate::UnifiedLogin { arch, .. } => match arch {
                crate::gopclntab::Arch::X64 => "x86_64-unified-login",
                crate::gopclntab::Arch::Arm64 => "arm64-unified-login",
                crate::gopclntab::Arch::Unknown => "unified-login",
            },
        }
    }
}
