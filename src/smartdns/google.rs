//! Google-specific checks for Smart DNS answers.
//!
//! A provider relay is only useful when Google does not send it to the captcha
//! page, and an answer inside Google's own address space is a direct edge, not a
//! relay.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::Mutex;

/// Google's own address space. An answer inside it is a direct Google edge,
/// not a provider relay, even when it differs from the reference answer.
pub(super) fn google_range(address: Ipv4Addr) -> bool {
    const RANGES: &[([u8; 4], u8)] = &[
        ([8, 8, 4, 0], 24),
        ([8, 8, 8, 0], 24),
        ([8, 34, 208, 0], 20),
        ([34, 64, 0, 0], 10),
        ([34, 128, 0, 0], 10),
        ([35, 184, 0, 0], 13),
        ([35, 192, 0, 0], 14),
        ([35, 200, 0, 0], 13),
        ([35, 208, 0, 0], 12),
        ([35, 224, 0, 0], 12),
        ([35, 240, 0, 0], 13),
        ([64, 233, 160, 0], 19),
        ([66, 102, 0, 0], 20),
        ([66, 249, 64, 0], 19),
        ([72, 14, 192, 0], 18),
        ([74, 125, 0, 0], 16),
        ([104, 154, 0, 0], 15),
        ([104, 196, 0, 0], 14),
        ([108, 177, 0, 0], 17),
        ([130, 211, 0, 0], 22),
        ([142, 250, 0, 0], 15),
        ([142, 251, 0, 0], 16),
        ([146, 148, 0, 0], 17),
        ([162, 216, 148, 0], 22),
        ([172, 217, 0, 0], 16),
        ([172, 253, 0, 0], 16),
        ([173, 194, 0, 0], 16),
        ([207, 126, 144, 0], 20),
        ([209, 85, 128, 0], 17),
        ([216, 58, 192, 0], 19),
        ([216, 239, 32, 0], 19),
    ];
    RANGES.iter().any(|(network, bits)| {
        let mask = u32::MAX << (32 - u32::from(*bits));
        u32::from(address) & mask == u32::from(Ipv4Addr::from(*network)) & mask
    })
}

/// True when a provider relay is not blocked by Google. Probed once per
/// address; a relay that does not serve Gemini stays `Unknown`, not blocked.
pub(super) fn google_ok(
    address: Ipv4Addr,
    checked: &Mutex<BTreeMap<Ipv4Addr, bool>>,
    timeout: u64,
) -> bool {
    if let Ok(all) = checked.lock()
        && let Some(known) = all.get(&address)
    {
        return *known;
    }
    let ok = crate::google::health(&address.to_string(), timeout.min(8))
        != crate::google::Health::Blocked;
    if let Ok(mut all) = checked.lock() {
        all.insert(address, ok);
    }
    ok
}
