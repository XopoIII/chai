//! Terminal capabilities: colour depth, glyph support and the column count.
//!
//! Everything here is best-effort. A terminal that cannot answer a question gets
//! the conservative answer, so the screens stay readable on a pipe, in a legacy
//! console or over a serial line.

use std::io::{self, IsTerminal};

pub(crate) mod keys;
mod sys;

/// Widest screen the layout uses, however wide the terminal is.
const MAX_COLUMNS: usize = 100;
/// Width and height assumed when the terminal cannot report its own.
const FALLBACK_COLUMNS: usize = 80;
const FALLBACK_ROWS: usize = 24;
/// Left gutter of every printed block.
pub(crate) const GUTTER: usize = 2;

/// How many colours the terminal can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Depth {
    /// No escape sequences at all.
    None,
    /// The sixteen ANSI colours.
    Basic,
    /// The 256-colour palette.
    X256,
    /// 24-bit colour.
    True,
}

/// What the current terminal can do.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Cap {
    /// Escape sequences work (VT processing, a Unix terminal).
    pub(crate) vt: bool,
    /// Colour depth, already reduced by `NO_COLOR` and `--plain`.
    pub(crate) color: Depth,
    /// Box drawing and arrows may be used.
    pub(crate) unicode: bool,
    /// Columns reported by the terminal.
    pub(crate) columns: usize,
    /// Rows reported by the terminal.
    pub(crate) rows: usize,
}

impl Cap {
    /// Asks the terminal what it can do, falling back to the safe answer.
    pub(crate) fn detect(force_plain: bool) -> Cap {
        let tty = io::stdout().is_terminal();
        // A captured pane (an IDE, a recorder, a log viewer) is not a terminal,
        // but it can still render the layout. `FORCE_COLOR` is the explicit
        // opt-in: it never turns on the interactive menu, only the look.
        let forced = !tty && forced_render();
        let (columns, rows) = if tty {
            sys::size()
                .or_else(|| env_columns().map(|columns| (columns, FALLBACK_ROWS)))
                .unwrap_or((FALLBACK_COLUMNS, FALLBACK_ROWS))
        } else if forced {
            (env_columns().unwrap_or(MAX_COLUMNS), FALLBACK_ROWS)
        } else {
            (FALLBACK_COLUMNS, FALLBACK_ROWS)
        };
        let vt = tty && sys::vt();
        let unicode = if force_plain {
            false
        } else if tty {
            sys::utf8_output()
        } else {
            forced
        };
        let color = if force_plain || no_color() {
            Depth::None
        } else if vt || forced {
            let depth = sys::depth();
            if forced && depth == Depth::Basic {
                Depth::X256
            } else {
                depth
            }
        } else {
            Depth::None
        };
        Cap {
            vt,
            color,
            unicode,
            columns,
            rows,
        }
    }

    /// Usable width inside the gutter, capped so a wide screen stays readable.
    pub(crate) fn width(&self) -> usize {
        self.columns.min(MAX_COLUMNS).saturating_sub(GUTTER)
    }

    /// Re-reads the terminal size after a resize.
    pub(crate) fn refresh_size(&mut self) {
        if io::stdout().is_terminal()
            && let Some((columns, rows)) = sys::size()
        {
            self.columns = columns;
            self.rows = rows;
        }
    }
}

/// Reads the `COLUMNS` override some shells export.
fn env_columns() -> Option<usize> {
    std::env::var("COLUMNS")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|value| *value > 0)
}

/// `NO_COLOR` is a presence flag: any value, including an empty one, counts.
fn no_color() -> bool {
    std::env::var_os("NO_COLOR").is_some()
}

/// `FORCE_COLOR` or `CLICOLOR_FORCE`, which ask for the full layout in a pipe.
fn forced_render() -> bool {
    ["CLICOLOR_FORCE", "FORCE_COLOR"]
        .iter()
        .filter_map(std::env::var_os)
        .any(|value| value != "0")
}

/// Display width of one character.
///
/// The screens are English, so a compact approximation is enough: combining
/// marks take no room and the wide East Asian ranges take two cells. Everything
/// else is one cell, including box drawing, arrows and the spinner.
pub(crate) fn char_width(character: char) -> usize {
    let code = character as u32;
    if matches!(
        code,
        0x0300..=0x036F | 0x200B..=0x200F | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F
    ) {
        return 0;
    }
    if matches!(
        code,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x1F900..=0x1F9FF
            | 0x20000..=0x3FFFD
    ) {
        return 2;
    }
    1
}

/// Display width of a string, ignoring escape sequences is the caller's job.
pub(crate) fn width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

/// Cuts `text` to `limit` cells and marks the cut.
pub(crate) fn fit(text: &str, limit: usize, ellipsis: &str) -> String {
    if width(text) <= limit {
        return text.to_owned();
    }
    let tail = width(ellipsis);
    if limit <= tail {
        return ellipsis.chars().take(limit).collect();
    }
    let room = limit - tail;
    let mut out = String::new();
    let mut used = 0;
    for character in text.chars() {
        let cells = char_width(character);
        if used + cells > room {
            break;
        }
        out.push(character);
        used += cells;
    }
    out.push_str(ellipsis);
    out
}

/// Breaks a paragraph into lines that fit `limit` cells.
///
/// Words are kept whole where possible, and a single long token (an address or
/// a path) is cut rather than allowed to overflow the screen.
pub(crate) fn wrap(text: &str, limit: usize) -> Vec<String> {
    if limit == 0 {
        return vec![String::new()];
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut used = 0;
    for word in text.split_whitespace() {
        let size = width(word);
        if used > 0 && used + 1 + size <= limit {
            current.push(' ');
            current.push_str(word);
            used += 1 + size;
            continue;
        }
        if used > 0 {
            lines.push(std::mem::take(&mut current));
            used = 0;
        }
        if size <= limit {
            current.push_str(word);
            used = size;
            continue;
        }
        for character in word.chars() {
            let cells = char_width(character);
            if used + cells > limit {
                lines.push(std::mem::take(&mut current));
                used = 0;
            }
            current.push(character);
            used += cells;
        }
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
}

/// Restores terminal state changed by [`Cap::detect`].
///
/// Only Windows needs it: the output code page is switched to UTF-8 so box
/// drawing arrives as characters rather than mojibake, and the caller puts the
/// previous one back when the process is done.
pub(crate) fn restore() {
    sys::restore();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_characters_take_two_cells() {
        assert_eq!(width("abc"), 3);
        assert_eq!(width("gemini"), 6);
        assert_eq!(char_width('\u{4e2d}'), 2);
        assert_eq!(width("a\u{4e2d}b"), 4);
    }

    #[test]
    fn fit_marks_the_cut_with_the_ascii_tail() {
        assert_eq!(fit("abcdef", 4, "..."), "a...");
        assert_eq!(fit("abcdef", 10, "..."), "abcdef");
        assert_eq!(fit("abcdef", 2, "..."), "..");
    }

    #[test]
    fn wrap_keeps_words_and_cuts_long_tokens() {
        assert_eq!(wrap("a b c", 3), vec!["a b", "c"]);
        assert_eq!(wrap("abcdef", 3), vec!["abc", "def"]);
        assert_eq!(wrap("", 10), vec![""]);
    }
}
