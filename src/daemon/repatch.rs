//! Re-patches Antigravity builds that update themselves while chai runs.
//!
//! The CLI and the app replace their binaries on their own schedule. A replaced
//! binary is stock again and brings the eligibility gate back; that is the
//! `Eligibility check failed` report right after an update. The service watches
//! the copies it already knows and patches a changed build as soon as it sees
//! the new fingerprint. Between changes one stat per file every half a minute
//! is the whole cost.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use crate::provider::Agy;
use crate::ui::Style;

/// Ticks between fingerprint scans; the service loop ticks once per second.
const TICKS: u32 = 30;
/// Ticks between WSL scans. Touching `\\wsl.localhost` and enumerating running
/// distributions is much heavier than a local `stat`, so this pass is slower.
const WSL_TICKS: u32 = 300;
/// Upper bound on client files tracked in one snapshot.
const MAX_FILES: usize = 32;

/// How long to wait before retrying a patch that failed transiently.
const PATCH_RETRY: Duration = Duration::from_secs(120);

/// Size and modification time of one client binary.
type Fingerprint = (u64, u128);

/// State carried across service ticks: the last seen fingerprint of each file.
#[derive(Debug, Default)]
pub(super) struct Watch {
    seen: Option<BTreeMap<PathBuf, Fingerprint>>,
    wsl_seen: Option<BTreeMap<PathBuf, Fingerprint>>,
    retry: BTreeMap<PathBuf, Instant>,
    wsl_retry: BTreeMap<PathBuf, Instant>,
}

/// One discovery pass over the CLI, the language servers and the IDE scripts.
struct Snapshot {
    files: BTreeMap<PathBuf, Fingerprint>,
    agy: Vec<Agy>,
    servers: Vec<crate::lspatch::Target>,
    gates: Vec<crate::idepatch::Target>,
}

/// True when a scan belongs on this tick.
///
/// The first scan waits one interval after the service starts: the install and
/// update commands run their own repair pass right after starting the service,
/// and both patchers must not compete for the same binary.
fn scan_due(seen: bool, ticks: u32) -> bool {
    if seen {
        ticks.is_multiple_of(TICKS)
    } else {
        ticks >= TICKS
    }
}

/// The same grace period and cadence for the slower WSL pass.
fn wsl_scan_due(seen: bool, ticks: u32) -> bool {
    if seen {
        ticks.is_multiple_of(WSL_TICKS)
    } else {
        ticks >= WSL_TICKS
    }
}

/// Checks the known client binaries and patches a build that changed on disk.
pub(super) fn due(style: &Style, watch: &mut Watch, ticks: u32) {
    if scan_due(watch.seen.is_some(), ticks) {
        reconcile(style, &mut watch.seen, &mut watch.retry, snapshot);
    }
    if cfg!(windows) && crate::wsl::available() && wsl_scan_due(watch.wsl_seen.is_some(), ticks) {
        reconcile(
            style,
            &mut watch.wsl_seen,
            &mut watch.wsl_retry,
            wsl_snapshot,
        );
    }
}

/// Re-patches what changed since `seen`, then records the post-patch state so
/// chai's own writes are not picked up again on the next scan.
fn reconcile(
    style: &Style,
    seen: &mut Option<BTreeMap<PathBuf, Fingerprint>>,
    retry: &mut BTreeMap<PathBuf, Instant>,
    take: fn() -> Snapshot,
) {
    let now = Instant::now();
    let current = take();
    let mut changed = changed_paths(seen.as_ref(), &current.files);
    for (path, at) in retry.iter() {
        if *at <= now && current.files.contains_key(path) {
            changed.insert(path.clone());
        }
    }
    // Record the observed fingerprints before patching so a failed attempt is
    // reported once per retry delay rather than every tick on an unchanged
    // file. Failed paths are scheduled in `retry` below.
    *seen = Some(current.files.clone());
    if changed.is_empty() {
        retry.retain(|path, _| current.files.contains_key(path));
        return;
    }
    let agy: Vec<Agy> = current
        .agy
        .into_iter()
        .filter(|item| changed.contains(&item.path))
        .collect();
    let servers: Vec<crate::lspatch::Target> = current
        .servers
        .into_iter()
        .filter(|item| changed.contains(&item.path))
        .collect();
    let gates: Vec<crate::idepatch::Target> = current
        .gates
        .into_iter()
        .filter(|item| changed.contains(&item.path))
        .collect();
    let attempted: BTreeSet<PathBuf> = agy
        .iter()
        .map(|item| item.path.clone())
        .chain(servers.iter().map(|item| item.path.clone()))
        .chain(gates.iter().map(|item| item.path.clone()))
        .collect();
    // Order matters on macOS: the IDE gate is patched after the language
    // servers so its bundle re-sign covers every earlier resource change.
    let mut failed = patch_agy(style, &agy);
    failed.extend(patch_servers(style, &servers));
    failed.extend(patch_gates(style, &gates));
    record_outcomes(retry, &attempted, &failed, now);
    retry.retain(|path, _| current.files.contains_key(path));
    // Absorb chai's own writes so the next scan does not patch them again.
    *seen = Some(take().files);
}

/// Schedules failed patches for another attempt and clears successes.
fn record_outcomes(
    retry: &mut BTreeMap<PathBuf, Instant>,
    attempted: &BTreeSet<PathBuf>,
    failed: &BTreeSet<PathBuf>,
    now: Instant,
) {
    for path in attempted {
        if failed.contains(path) {
            retry.insert(path.clone(), now + PATCH_RETRY);
        } else {
            retry.remove(path);
        }
    }
}

/// Files that are new or whose fingerprint differs from the previous scan.
fn changed_paths(
    previous: Option<&BTreeMap<PathBuf, Fingerprint>>,
    current: &BTreeMap<PathBuf, Fingerprint>,
) -> BTreeSet<PathBuf> {
    match previous {
        None => current.keys().cloned().collect(),
        Some(previous) => current
            .iter()
            .filter(|(path, fingerprint)| previous.get(*path) != Some(*fingerprint))
            .map(|(path, _)| path.clone())
            .collect(),
    }
}

fn snapshot() -> Snapshot {
    let agy = crate::provider::installed_meta();
    let servers = crate::lspatch::local_targets();
    let gates = crate::idepatch::targets();
    let mut files = BTreeMap::new();
    let paths = agy
        .iter()
        .map(|item| &item.path)
        .chain(servers.iter().map(|item| &item.path))
        .chain(gates.iter().map(|item| &item.path))
        .take(MAX_FILES);
    for path in paths {
        if let Some(fingerprint) = fingerprint(path) {
            files.insert(path.clone(), fingerprint);
        }
    }
    Snapshot {
        files,
        agy,
        servers,
        gates,
    }
}

/// Language servers and extension backends inside running WSL distributions.
fn wsl_snapshot() -> Snapshot {
    let servers = crate::lspatch::wsl_targets();
    let mut files = BTreeMap::new();
    for path in servers.iter().map(|item| &item.path).take(MAX_FILES) {
        if let Some(fingerprint) = fingerprint(path) {
            files.insert(path.clone(), fingerprint);
        }
    }
    Snapshot {
        files,
        agy: Vec::new(),
        servers,
        gates: Vec::new(),
    }
}

fn fingerprint(path: &Path) -> Option<Fingerprint> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((metadata.len(), modified))
}

/// Patches changed CLI builds; the service runs as SYSTEM and never executes
/// a user-profile binary to read its version.
fn patch_agy(style: &Style, items: &[Agy]) -> BTreeSet<PathBuf> {
    let mut failed = BTreeSet::new();
    for agy in items {
        match crate::patch::state_at(&agy.path) {
            Ok(crate::patch::State::Stock | crate::patch::State::Partial) => {
                match crate::patch::apply_at(agy) {
                    Ok(applied) => style.ok(
                        "patch",
                        &format!(
                            "{} updated on its own; re-patched ({})",
                            agy.path.display(),
                            applied.signature
                        ),
                    ),
                    Err(error) => {
                        if matches!(
                            crate::patch::state_at(&agy.path),
                            Ok(crate::patch::State::Patched)
                        ) {
                            style.ok(
                                "patch",
                                &format!("{} is already patched", agy.path.display()),
                            );
                        } else {
                            style.warn("patch", &error);
                            failed.insert(agy.path.clone());
                        }
                    }
                }
            }
            Ok(crate::patch::State::Unsupported) => style.warn(
                "patch",
                &format!(
                    "{} changed and has no verified signature; run `chai update` \
                     or report the build",
                    agy.path.display()
                ),
            ),
            Ok(crate::patch::State::Patched) | Err(_) => {}
        }
    }
    failed
}

/// Patches changed language servers, including a fresh app or WSL version.
fn patch_servers(style: &Style, targets: &[crate::lspatch::Target]) -> BTreeSet<PathBuf> {
    let mut failed = BTreeSet::new();
    for target in targets {
        match crate::lspatch::state(&target.path) {
            Ok(crate::lspatch::State::Stock | crate::lspatch::State::Partial) => {
                match crate::lspatch::apply(target) {
                    Ok(applied) => style.ok(
                        "ide patch",
                        &format!(
                            "{} updated on its own; re-patched · {} occurrences · {}",
                            crate::lspatch::label(&applied.version),
                            applied.occurrences,
                            applied.path.display()
                        ),
                    ),
                    Err(error) => {
                        if matches!(
                            crate::lspatch::state(&target.path),
                            Ok(crate::lspatch::State::Patched)
                        ) {
                            style.ok(
                                "ide patch",
                                &format!("{} is already patched", target.path.display()),
                            );
                        } else {
                            style.warn("ide patch", &error);
                            failed.insert(target.path.clone());
                        }
                    }
                }
            }
            Ok(crate::lspatch::State::Unsupported) => style.warn(
                "ide patch",
                &format!(
                    "{} changed and has no recognised eligibility literal; left untouched",
                    target.path.display()
                ),
            ),
            Ok(crate::lspatch::State::Patched) | Err(_) => {}
        }
    }
    failed
}

/// Patches changed IDE scripts and archives after an IDE update.
fn patch_gates(style: &Style, targets: &[crate::idepatch::Target]) -> BTreeSet<PathBuf> {
    let mut failed = BTreeSet::new();
    for target in targets {
        match crate::idepatch::state(&target.path) {
            Ok(crate::idepatch::State::Stock | crate::idepatch::State::Partial) => {
                match crate::idepatch::apply(target) {
                    Ok(applied) => style.ok(
                        "ide gate",
                        &format!(
                            "{} updated on its own; re-patched · {} occurrences · {}",
                            crate::idepatch::label(&applied.version),
                            applied.occurrences,
                            applied.path.display()
                        ),
                    ),
                    Err(error) => {
                        if matches!(
                            crate::idepatch::state(&target.path),
                            Ok(crate::idepatch::State::Patched)
                        ) {
                            style.ok(
                                "ide gate",
                                &format!("{} is already patched", target.path.display()),
                            );
                        } else {
                            style.warn("ide gate", &error);
                            failed.insert(target.path.clone());
                        }
                    }
                }
            }
            Ok(crate::idepatch::State::Unsupported) => style.warn(
                "ide gate",
                &format!(
                    "{} changed and has no recognised IDE tier gate; left untouched",
                    target.path.display()
                ),
            ),
            Ok(crate::idepatch::State::Patched) | Err(_) => {}
        }
    }
    failed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(entries: &[(&str, u64, u128)]) -> BTreeMap<PathBuf, Fingerprint> {
        entries
            .iter()
            .map(|(path, size, modified)| (PathBuf::from(path), (*size, *modified)))
            .collect()
    }

    #[test]
    fn the_first_scan_waits_for_the_startup_grace_period() {
        assert!(!scan_due(false, 0));
        assert!(!scan_due(false, TICKS - 1));
        assert!(scan_due(false, TICKS));
        assert!(!scan_due(true, TICKS - 1));
        assert!(scan_due(true, TICKS));
    }

    #[test]
    fn the_wsl_scan_has_its_own_slower_cadence() {
        assert!(!wsl_scan_due(false, 0));
        assert!(!wsl_scan_due(false, WSL_TICKS - 1));
        assert!(wsl_scan_due(false, WSL_TICKS));
        assert!(!wsl_scan_due(true, WSL_TICKS - 1));
        assert!(wsl_scan_due(true, WSL_TICKS));
    }

    #[test]
    fn a_new_or_changed_file_is_observed_and_unchanged_ones_are_skipped() {
        let previous = map(&[("agy", 10, 1), ("server", 20, 2)]);
        let current = map(&[("agy", 10, 1), ("server", 21, 3), ("new", 5, 4)]);
        let changed = changed_paths(Some(&previous), &current);
        assert!(changed.contains(&PathBuf::from("server")));
        assert!(changed.contains(&PathBuf::from("new")));
        assert!(!changed.contains(&PathBuf::from("agy")));
    }

    #[test]
    fn the_first_scan_checks_every_known_file() {
        let current = map(&[("agy", 10, 1), ("server", 20, 2)]);
        assert_eq!(changed_paths(None, &current).len(), 2);
    }

    #[test]
    fn failed_patches_are_retried_after_the_delay_and_successes_clear_it() {
        let mut retry = BTreeMap::new();
        let path = PathBuf::from("agy");
        let attempted = BTreeSet::from([path.clone()]);
        let failed = BTreeSet::from([path.clone()]);
        let now = Instant::now();
        record_outcomes(&mut retry, &attempted, &failed, now);
        assert_eq!(retry.get(&path), Some(&(now + PATCH_RETRY)));
        record_outcomes(&mut retry, &attempted, &BTreeSet::new(), now);
        assert!(retry.is_empty());
    }

    #[test]
    fn a_replaced_binary_changes_the_fingerprint() {
        let dir = std::env::temp_dir().join(format!("chai-repatch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("agy");
        std::fs::write(&path, b"old").expect("old");
        let before = fingerprint(&path).expect("before");
        std::fs::write(&path, b"a newer stock build").expect("new");
        let after = fingerprint(&path).expect("after");
        assert_ne!(before, after);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
