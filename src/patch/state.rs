//! State of one `agy` copy, remembered between runs for an unchanged file.

use std::path::Path;

use super::classify_state;

/// State of the known eligibility signatures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Stock,
    /// Some gates are patched and at least one is still stock. This can happen
    /// when a build carries both the login gate and the consumer-plan gate.
    Partial,
    Patched,
    Unsupported,
}

fn label(state: State) -> &'static str {
    match state {
        State::Stock => "stock",
        State::Partial => "partial",
        State::Patched => "patched",
        State::Unsupported => "unsupported",
    }
}

fn parse(label: &str) -> Option<State> {
    match label {
        "stock" => Some(State::Stock),
        "partial" => Some(State::Partial),
        "patched" => Some(State::Patched),
        "unsupported" => Some(State::Unsupported),
        _ => None,
    }
}

/// Reads the binary and reports which signature matches.
pub(crate) fn state() -> Result<State, String> {
    let agy = crate::provider::detect_agy()?;
    state_at(&agy.path)
}

/// Same, for one copy among several installations.
pub(crate) fn state_at(path: &Path) -> Result<State, String> {
    let cached = crate::inspect::cached("agy", path, || {
        let data = std::fs::read(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        Ok(label(classify_state(&data)).to_owned())
    })?;
    parse(&cached).ok_or_else(|| format!("unknown cached agy state: {cached}"))
}
