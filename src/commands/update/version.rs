//! Version comparison for the update check.
//!
//! Tags may carry a leading `v` and a suffix; only the numeric prefix decides
//! whether a release is newer, so a signed or suffixed tag never looks older
//! than the same number without one.

fn parts(version: &str) -> Vec<u64> {
    version
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|part| {
            part.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse::<u64>()
                .unwrap_or(0)
        })
        .collect()
}

pub(crate) fn is_newer(candidate: &str, current: &str) -> bool {
    let new = parts(candidate);
    let old = parts(current);
    for index in 0..new.len().max(old.len()) {
        let left = new.get(index).copied().unwrap_or(0);
        let right = old.get(index).copied().unwrap_or(0);
        if left != right {
            return left > right;
        }
    }
    false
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
    fn parses_parts_with_suffixes() {
        assert_eq!(parts("v1.2.3"), vec![1, 2, 3]);
        assert_eq!(parts("0.3.0-beta"), vec![0, 3, 0]);
    }
}
