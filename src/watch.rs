//! Fast health watch over the addresses the browser plan currently uses.
//!
//! The browser never touches the loopback proxy, so a dead browser relay is
//! invisible to the tunnel, which only sees the CLI path. Between full plans
//! the service probes each routed anchor on the address the DNS answer
//! carries; a group with no answer left asks for a new plan instead of waiting
//! for the periodic one.

use std::net::Ipv4Addr;
use std::sync::Mutex;

use crate::dns::Rules;
use crate::egress;

/// Consecutive broken checks before the watch asks for a rebuild.
///
/// A single slow probe is not enough: one timeout used to trigger a full plan
/// and turn a blip into a rebuild loop.
const CONFIRM_TICKS: u32 = 2;

/// One routed group and the addresses the browser receives for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) anchor: &'static str,
    pub(crate) relays: Vec<Ipv4Addr>,
}

/// Why a watched group failed its probe, so the log names the layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    /// No address answered at all.
    Silent,
    /// The site answered with its captcha page instead of the surface.
    Challenged,
}

impl Reason {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Silent => "no answer",
            Self::Challenged => "captcha redirect",
        }
    }
}

/// The routes that were applied, watched until the next plan replaces them.
#[derive(Debug, Default)]
pub(crate) struct Watch {
    targets: Vec<Target>,
    misses: u32,
}

impl Watch {
    /// Remembers the routes a fresh plan just applied.
    pub(crate) fn set(&mut self, targets: Vec<Target>) {
        self.targets = targets;
        self.misses = 0;
    }

    /// The routed groups that failed consecutive checks.
    ///
    /// Probes run in parallel and stop at the first address that works, so a
    /// healthy setup costs one request per group. An empty result means every
    /// group answered, or one bad sample has not been confirmed yet.
    pub(crate) fn broken(&mut self, timeout: u64) -> Vec<(&'static str, Reason)> {
        if self.targets.is_empty() {
            self.misses = 0;
            return Vec::new();
        }
        let failed = probe_all(&self.targets, timeout);
        self.confirm(failed)
    }

    /// Counts a failed sample and reports it only once it is confirmed.
    fn confirm(&mut self, failed: Vec<(&'static str, Reason)>) -> Vec<(&'static str, Reason)> {
        if failed.is_empty() {
            self.misses = 0;
            return Vec::new();
        }
        self.misses = self.misses.saturating_add(1);
        if self.misses < CONFIRM_TICKS {
            Vec::new()
        } else {
            failed
        }
    }
}

/// Probes every target at once and keeps the failed ones in panel order.
fn probe_all(targets: &[Target], timeout: u64) -> Vec<(&'static str, Reason)> {
    let failed = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for (index, target) in targets.iter().enumerate() {
            let failed = &failed;
            scope.spawn(move || {
                if let Some(reason) = miss(target, timeout)
                    && let Ok(mut all) = failed.lock()
                {
                    all.push((index, target.anchor, reason));
                }
            });
        }
    });
    let mut entries = failed.into_inner().unwrap_or_default();
    entries.sort_by_key(|(index, _, _)| *index);
    entries
        .into_iter()
        .map(|(_, anchor, reason)| (anchor, reason))
        .collect()
}

/// The routed anchors of a rule table, in the order the panel reports them.
pub(crate) fn targets(rules: &Rules) -> Vec<Target> {
    crate::web::GROUPS
        .iter()
        .filter_map(|group| {
            let relays = rules.get(group.anchor)?;
            (!relays.is_empty()).then(|| Target {
                anchor: group.anchor,
                relays: relays.clone(),
            })
        })
        .collect()
}

/// Returns why no address of a target answered, if none did.
fn miss(target: &Target, timeout: u64) -> Option<Reason> {
    let mut challenged = false;
    for address in &target.relays {
        let probe = egress::probe(&address.to_string(), target.anchor, timeout.min(8));
        if probe.ok {
            return None;
        }
        challenged |= probe.challenged();
    }
    Some(if challenged {
        Reason::Challenged
    } else {
        Reason::Silent
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn an_empty_watch_never_asks_for_a_rebuild() {
        let none: Vec<(&'static str, Reason)> = Vec::new();
        assert_eq!(Watch::default().broken(1), none);
    }

    #[test]
    fn only_routed_anchors_are_watched() {
        let mut rules: BTreeMap<String, Vec<Ipv4Addr>> = BTreeMap::new();
        rules.insert(
            "gemini.google.com".to_owned(),
            vec![Ipv4Addr::new(45, 91, 138, 24)],
        );
        rules.insert(
            "accounts.google.com".to_owned(),
            vec![Ipv4Addr::new(91, 218, 247, 249)],
        );
        let targets = targets(&rules);
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].anchor, "gemini.google.com");
        assert_eq!(targets[1].anchor, "accounts.google.com");
        assert!(targets.iter().all(|target| !target.relays.is_empty()));
    }

    #[test]
    fn one_bad_sample_needs_confirmation_and_a_healthy_sample_resets_it() {
        let mut watch = Watch::default();
        let failed = vec![("gemini.google.com", Reason::Challenged)];
        let none: Vec<(&'static str, Reason)> = Vec::new();
        assert_eq!(watch.confirm(failed.clone()), none);
        assert_eq!(watch.confirm(Vec::new()), none);
        assert_eq!(watch.confirm(failed.clone()), none);
        assert_eq!(
            watch.confirm(failed),
            vec![("gemini.google.com", Reason::Challenged)]
        );
    }

    #[test]
    fn reasons_name_the_layer() {
        assert_eq!(Reason::Silent.label(), "no answer");
        assert_eq!(Reason::Challenged.label(), "captcha redirect");
    }

    #[test]
    fn an_unreachable_address_marks_the_watch_broken() {
        let mut watch = Watch {
            targets: vec![Target {
                anchor: "gemini.google.com",
                relays: vec![Ipv4Addr::new(192, 0, 2, 1)],
            }],
            ..Watch::default()
        };
        let none: Vec<(&'static str, Reason)> = Vec::new();
        assert_eq!(watch.broken(1), none);
        assert_eq!(watch.broken(1), vec![("gemini.google.com", Reason::Silent)]);
    }
}
