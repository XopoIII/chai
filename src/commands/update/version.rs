//! Version comparison for the update check.
//!
//! Tags may carry a leading `v`, a prerelease suffix and build metadata.
//! Comparison follows `SemVer` 2.0.0: the numeric core decides first, a stable
//! release is newer than any prerelease of the same core, and build metadata
//! never changes precedence.

/// Splits a tag into its numeric core and prerelease suffix.
fn split_version(version: &str) -> (&str, &str) {
    let trimmed = version.trim().trim_start_matches(['v', 'V']);
    let without_build = trimmed.split('+').next().unwrap_or(trimmed);
    match without_build.split_once('-') {
        Some((core, prerelease)) => (core, prerelease),
        None => (without_build, ""),
    }
}

fn core_parts(core: &str) -> Vec<u64> {
    core.split('.')
        .map(|part| {
            part.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse::<u64>()
                .unwrap_or(0)
        })
        .collect()
}

/// Compares two prerelease suffixes by `SemVer` precedence.
fn compare_prerelease(left: &str, right: &str) -> std::cmp::Ordering {
    let left_parts: Vec<&str> = left.split('.').collect();
    let right_parts: Vec<&str> = right.split('.').collect();
    for (a, b) in left_parts.iter().zip(right_parts.iter()) {
        if a == b {
            continue;
        }
        let a_numeric = is_numeric(a);
        let b_numeric = is_numeric(b);
        let ordering = match (a_numeric, b_numeric) {
            (true, true) => compare_numeric(a, b),
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (false, false) => a.cmp(b),
        };
        if ordering != std::cmp::Ordering::Equal {
            return ordering;
        }
    }
    left_parts.len().cmp(&right_parts.len())
}

fn is_numeric(identifier: &str) -> bool {
    !identifier.is_empty() && identifier.chars().all(|ch| ch.is_ascii_digit())
}

fn compare_numeric(left: &str, right: &str) -> std::cmp::Ordering {
    let left = left.trim_start_matches('0');
    let right = right.trim_start_matches('0');
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

pub(crate) fn is_newer(candidate: &str, current: &str) -> bool {
    let (new_core, new_pre) = split_version(candidate);
    let (old_core, old_pre) = split_version(current);
    let new = core_parts(new_core);
    let old = core_parts(old_core);
    for index in 0..new.len().max(old.len()) {
        let left = new.get(index).copied().unwrap_or(0);
        let right = old.get(index).copied().unwrap_or(0);
        if left != right {
            return left > right;
        }
    }
    if new_pre == old_pre {
        return false;
    }
    if new_pre.is_empty() {
        return true;
    }
    if old_pre.is_empty() {
        return false;
    }
    compare_prerelease(new_pre, old_pre) == std::cmp::Ordering::Greater
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer("0.10.0", "0.9.0"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(!is_newer("0.2.9", "0.3.0"));
        assert!(is_newer("v0.3.1", "0.3.0"));
    }

    #[test]
    fn a_stable_release_is_newer_than_its_prerelease() {
        assert!(is_newer("0.37.0", "0.37.0-beta.1"));
        assert!(!is_newer("0.37.0-beta.1", "0.37.0"));
        assert!(is_newer("0.37.0-beta.2", "0.37.0-beta.1"));
        assert!(is_newer("0.37.0-rc.1", "0.37.0-beta.9"));
        assert!(is_newer("0.37.1-beta.1", "0.37.0"));
        assert!(!is_newer("0.37.0-beta.1", "0.37.0-beta.1"));
    }

    #[test]
    fn build_metadata_does_not_change_precedence() {
        assert!(!is_newer("0.37.0+build.1", "0.37.0"));
        assert!(!is_newer("0.37.0", "0.37.0+build.1"));
    }

    #[test]
    fn parses_parts_with_suffixes() {
        assert_eq!(split_version("v1.2.3"), ("1.2.3", ""));
        assert_eq!(split_version("0.3.0-beta+meta"), ("0.3.0", "beta"));
        assert_eq!(core_parts("0.3.0"), vec![0, 3, 0]);
    }
}
