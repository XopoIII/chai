//! The IDE main-process tier gate in JavaScript and ASAR entries.
//!
//! The IDE checks `resetIsTierGCPTos() , <expr>.isGoogleInternal` and only
//! offers the account path when the expression is true. Replacing just the
//! expression with `true` padded by spaces keeps every offset, source map and
//! archive index unchanged.

/// The call whose result gates the free tier.
const ANCHOR: &[u8] = b"resetIsTierGCPTos()";
/// The property at the end of the stock expression.
const MARKER: &[u8] = b"isGoogleInternal";
/// The replacement expression; the rest of its span becomes spaces.
const REPLACEMENT: &[u8] = b"true";

/// What one pass found in a script.
#[derive(Debug, Default, Clone)]
pub(crate) struct Scan {
    /// Stock expressions to replace, as ranges relative to the script.
    pub(crate) spans: Vec<std::ops::Range<usize>>,
    /// Expressions that already carry `true`.
    pub(crate) existing: usize,
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

fn is_identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'$')
}

fn is_identifier(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$')
}

fn skip_space(data: &[u8], mut at: usize) -> usize {
    while data.get(at).copied().is_some_and(is_space) {
        at += 1;
    }
    at
}

fn find_from(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= data.len() {
        return None;
    }
    let last = data.len().saturating_sub(needle.len());
    if from > last {
        return None;
    }
    data[from..=last]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| from + offset)
}

/// Parses a dotted identifier chain and returns its end and whether it ends
/// with `.isGoogleInternal` (also when more dots follow, matching the caller's
/// prefix match).
fn expression_end(data: &[u8], start: usize) -> Option<(usize, bool)> {
    let mut at = start;
    if !data.get(at).copied().is_some_and(is_identifier_start) {
        return None;
    }
    at += 1;
    while data.get(at).copied().is_some_and(is_identifier) {
        at += 1;
    }
    if matches!(&data[start..at], b"null" | b"true" | b"false") {
        return Some((at, false));
    }
    let mut segments = 1_usize;
    while data.get(at) == Some(&b'.') {
        let segment_start = at + 1;
        let Some(first) = data.get(segment_start).copied() else {
            break;
        };
        if !is_identifier_start(first) {
            break;
        }
        let mut end = segment_start + 1;
        while data.get(end).copied().is_some_and(is_identifier) {
            end += 1;
        }
        if &data[segment_start..end] == MARKER && segments >= 1 {
            return Some((end, true));
        }
        segments += 1;
        at = end;
    }
    if segments >= 2 {
        None
    } else {
        Some((at, false))
    }
}

/// Finds every stock expression and counts already-patched ones.
pub(crate) fn scan(data: &[u8]) -> Scan {
    let mut scan = Scan::default();
    let mut from = 0;
    while let Some(anchor) = find_from(data, ANCHOR, from) {
        let mut at = skip_space(data, anchor + ANCHOR.len());
        let Some(separator) = data.get(at).copied() else {
            break;
        };
        if !matches!(separator, b',' | b';') {
            from = anchor + ANCHOR.len();
            continue;
        }
        at = skip_space(data, at + 1);
        if data
            .get(at..)
            .is_some_and(|rest| rest.starts_with(REPLACEMENT))
            && !data
                .get(at + REPLACEMENT.len())
                .copied()
                .is_some_and(is_identifier)
        {
            scan.existing += 1;
            from = at + REPLACEMENT.len();
            continue;
        }
        let Some((end, matched)) = expression_end(data, at) else {
            from = anchor + ANCHOR.len();
            continue;
        };
        if matched {
            scan.spans.push(at..end);
            from = end;
        } else {
            from = anchor + ANCHOR.len();
        }
    }
    scan
}

/// Applies every stock span in place, preserving the script length.
pub(crate) fn apply(data: &mut [u8], spans: &[std::ops::Range<usize>]) {
    for span in spans {
        let Some(slot) = data.get_mut(span.clone()) else {
            continue;
        };
        slot.fill(b' ');
        let length = REPLACEMENT.len().min(slot.len());
        slot[..length].copy_from_slice(&REPLACEMENT[..length]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_this_and_qualified_expressions() {
        let data = b"a(); resetIsTierGCPTos() , this.isGoogleInternal; b()";
        let found = scan(data);
        assert_eq!(found.spans.len(), 1);
        assert_eq!(&data[found.spans[0].clone()], b"this.isGoogleInternal");
        let mut patched = data.to_vec();
        apply(&mut patched, &found.spans);
        assert_eq!(patched.len(), data.len());
        assert_eq!(
            &patched[..],
            b"a(); resetIsTierGCPTos() , true                 ; b()"
        );
        let again = scan(&patched);
        assert_eq!(again.spans.len(), 0);
        assert_eq!(again.existing, 1);
    }

    #[test]
    fn handles_newlines_and_qualified_names() {
        let data = b"resetIsTierGCPTos()\n;\nwindow.flag.isGoogleInternal.next";
        let found = scan(data);
        assert_eq!(found.spans.len(), 1);
        assert_eq!(
            &data[found.spans[0].clone()],
            b"window.flag.isGoogleInternal"
        );
    }

    #[test]
    fn unrelated_markers_and_null_results_stay_untouched() {
        for data in [
            &b"x.isGoogleInternal"[..],
            b"resetIsTierGCPTos(); null.isGoogleInternal",
            b"resetIsTierGCPTos() + this.isGoogleInternal",
        ] {
            assert!(scan(data).spans.is_empty(), "{data:?}");
        }
        let trueish = b"resetIsTierGCPTos(), trueish.isGoogleInternal";
        assert_eq!(scan(trueish).spans.len(), 1);
        let plain = b"resetIsTierGCPTos(), this.isGoogleInternal";
        let mut patched = plain.to_vec();
        let found = scan(&patched);
        apply(&mut patched, &found.spans);
        assert_eq!(scan(&patched).spans.len(), 0);
        assert_eq!(scan(&patched).existing, 1);
    }
}
