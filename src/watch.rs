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

/// One routed group and the addresses the browser receives for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) anchor: &'static str,
    pub(crate) relays: Vec<Ipv4Addr>,
}

/// The routes that were applied, watched until the next plan replaces them.
#[derive(Debug, Default)]
pub(crate) struct Watch {
    targets: Vec<Target>,
}

impl Watch {
    /// Remembers the routes a fresh plan just applied.
    pub(crate) fn set(&mut self, targets: Vec<Target>) {
        self.targets = targets;
    }

    /// True when a routed group has no address that answers.
    ///
    /// Probes run in parallel and stop at the first address that works, so a
    /// healthy setup costs one request per group.
    pub(crate) fn broken(&self, timeout: u64) -> bool {
        if self.targets.is_empty() {
            return false;
        }
        let broken = Mutex::new(false);
        std::thread::scope(|scope| {
            for target in &self.targets {
                let broken = &broken;
                scope.spawn(move || record(target, timeout, broken));
            }
        });
        broken.into_inner().unwrap_or(false)
    }
}

/// Marks the watch broken when no address of one group answers.
fn record(target: &Target, timeout: u64, broken: &Mutex<bool>) {
    if serves(target, timeout) {
        return;
    }
    if let Ok(mut flag) = broken.lock() {
        *flag = true;
    }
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

fn serves(target: &Target, timeout: u64) -> bool {
    target
        .relays
        .iter()
        .any(|address| egress::probe(&address.to_string(), target.anchor, timeout.min(8)).ok)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn an_empty_watch_never_asks_for_a_rebuild() {
        assert!(!Watch::default().broken(1));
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
    fn an_unreachable_address_marks_the_watch_broken() {
        let watch = Watch {
            targets: vec![Target {
                anchor: "gemini.google.com",
                relays: vec![Ipv4Addr::new(192, 0, 2, 1)],
            }],
        };
        assert!(watch.broken(1));
    }
}
