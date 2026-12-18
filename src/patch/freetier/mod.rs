//! Adaptive free-tier gate analysis for Go binaries.
//!
//! When a new build moves the free-tier check so the fixed byte signature in
//! `patch.rs` no longer matches, the Go symbol table names the owning function
//! and this module locates the branch by decoding instructions inside that
//! function instead. The shapes follow the analyzer in antigravity-cleaner
//! v5.7.0: `checkFreeTierEligibility` and `ValidateAndOnboardAccount` carry the
//! free-tier gate, and CLI 1.5.28+ adds a selected-tier convergence gate in
//! `checkFreeTierEligibility`. Ambiguous or partially patched shapes are
//! refused rather than guessed.

use crate::gopclntab::{Arch, FuncRange};

mod arm64;
mod x64;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

/// One stock gate the caller can flip in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) offset: usize,
    pub(crate) bytes: Vec<u8>,
    pub(crate) label: &'static str,
}

/// Everything the analyzer learned about one binary.
#[derive(Debug, Default)]
pub(crate) struct Analysis {
    pub(crate) stock: Vec<Finding>,
    pub(crate) patched: Vec<usize>,
    /// A slice carried a gate shape that could not be classified safely.
    pub(crate) blocked: bool,
}

/// Result of analyzing one function.
pub(super) enum Outcome {
    Stock {
        offset: usize,
        patch: Vec<u8>,
        label: &'static str,
    },
    Patched {
        offset: usize,
    },
    Missing,
    Ambiguous,
    Corrupted,
}

/// Names of the Go functions that own the free-tier gates.
const FREE_TIER_FUNCTIONS: &[&str] = &["checkFreeTierEligibility", "ValidateAndOnboardAccount"];

/// Analyzes every container slice that carries a known free-tier function.
pub(crate) fn analyze(data: &[u8]) -> Analysis {
    let funcs = crate::gopclntab::find_functions(data, FREE_TIER_FUNCTIONS);
    let mut analysis = Analysis::default();
    if funcs.is_empty() {
        return analysis;
    }
    let mut slices: Vec<(usize, Arch)> = Vec::new();
    for func in &funcs {
        let key = (func.slice, func.arch);
        if !slices.contains(&key) {
            slices.push(key);
        }
    }
    for (slice, arch) in slices {
        let group: Vec<&FuncRange> = funcs
            .iter()
            .filter(|func| func.slice == slice && func.arch == arch)
            .collect();
        analyze_slice(data, arch, &group, &mut analysis);
        if analysis.blocked {
            break;
        }
    }
    analysis
}

fn analyze_slice(data: &[u8], arch: Arch, funcs: &[&FuncRange], analysis: &mut Analysis) {
    let mut hits = Vec::new();
    for func in funcs {
        let outcome = match arch {
            Arch::X64 => x64::analyze_free_tier(data, func),
            Arch::Arm64 => arm64::analyze_free_tier(data, func),
            Arch::Unknown => Outcome::Missing,
        };
        match outcome {
            Outcome::Ambiguous | Outcome::Corrupted => {
                analysis.blocked = true;
                return;
            }
            Outcome::Missing => {}
            hit => hits.push(hit),
        }
    }
    if hits.len() > 1 {
        analysis.blocked = true;
        return;
    }
    if let Some(hit) = hits.pop() {
        record(analysis, hit);
        return;
    }
    // Fallback: the selected-tier convergence gate added in 1.5.28.
    let Some(func) = funcs
        .iter()
        .find(|func| func.name.ends_with("checkFreeTierEligibility"))
    else {
        return;
    };
    let outcome = match arch {
        Arch::X64 => x64::analyze_selected_tier(data, func),
        Arch::Arm64 => arm64::analyze_selected_tier(data, func),
        Arch::Unknown => Outcome::Missing,
    };
    match outcome {
        Outcome::Ambiguous | Outcome::Corrupted => analysis.blocked = true,
        Outcome::Missing => {}
        hit => record(analysis, hit),
    }
}

fn record(analysis: &mut Analysis, outcome: Outcome) {
    match outcome {
        Outcome::Stock {
            offset,
            patch,
            label,
        } => analysis.stock.push(Finding {
            offset,
            bytes: patch,
            label,
        }),
        Outcome::Patched { offset } => analysis.patched.push(offset),
        Outcome::Missing | Outcome::Ambiguous | Outcome::Corrupted => {}
    }
}
