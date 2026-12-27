//! Styled text lines: spans, display width and the renderer.
//!
//! A line is built span by span, so a mark can be green while its label is
//! bold and its value stays plain. Width is counted in cells, never in bytes,
//! because the box borders have to line up on any terminal.

use crate::term::{self, char_width};
use crate::theme::{Role, Theme};

/// A run of text with one look.
#[derive(Debug, Clone)]
struct Span {
    text: String,
    role: Role,
    bold: bool,
}

/// One printed line, before any escape code is added.
#[derive(Debug, Clone, Default)]
pub(crate) struct Line {
    spans: Vec<Span>,
    width: usize,
}

impl Line {
    /// An empty line.
    pub(crate) fn new() -> Line {
        Line::default()
    }

    /// Display width of the line in cells.
    pub(crate) fn width(&self) -> usize {
        self.width
    }
    /// Adds text in a role.
    pub(crate) fn push(&mut self, text: &str, role: Role) -> &mut Line {
        self.push_styled(text, role, false)
    }

    /// Adds text in a role, in bold.
    pub(crate) fn push_bold(&mut self, text: &str, role: Role) -> &mut Line {
        self.push_styled(text, role, true)
    }

    /// Adds text with an explicit weight.
    pub(crate) fn push_styled(&mut self, text: &str, role: Role, bold: bool) -> &mut Line {
        // A newline inside a value would break every column on the screen, so
        // it becomes a space. Values are single-line by design.
        let text: String = text
            .chars()
            .map(|character| match character {
                '\n' | '\r' | '\t' => ' ',
                plain => plain,
            })
            .collect();
        if text.is_empty() {
            return self;
        }
        let text = crate::i18n::translate(&text).unwrap_or(text);
        self.width += term::width(&text);
        self.spans.push(Span { text, role, bold });
        self
    }

    /// Appends spaces until the line is `width` cells wide.
    pub(crate) fn pad(&mut self, width: usize) -> &mut Line {
        if width > self.width {
            self.push(&" ".repeat(width - self.width), Role::Text);
        }
        self
    }

    /// Appends spaces and then `text`, so the line ends at `width` cells.
    pub(crate) fn pad_right(&mut self, width: usize, text: &str, role: Role) -> &mut Line {
        let text_width = term::width(text);
        let gap = width.saturating_sub(self.width + text_width);
        if gap > 0 {
            self.push(&" ".repeat(gap), Role::Text);
        }
        self.push(text, role)
    }

    /// Renders the line with colour for a terminal.
    pub(crate) fn render(&self, theme: Theme) -> String {
        let mut out = String::with_capacity(self.width + self.spans.len() * 12);
        for span in &self.spans {
            out.push_str(&theme.paint(span.role, span.bold, &span.text));
        }
        out
    }

    /// Renders the line as plain text, for a log file.
    pub(crate) fn plain(&self) -> String {
        let mut out = String::with_capacity(self.width);
        for span in &self.spans {
            out.push_str(&span.text);
        }
        out
    }

    /// A copy cut to `limit` cells, marked with `ellipsis` when shortened.
    pub(crate) fn fitted(&self, limit: usize, ellipsis: &str) -> Line {
        if self.width <= limit {
            return self.clone();
        }
        let tail = term::width(ellipsis);
        if limit <= tail {
            let mut out = Line::new();
            out.push(
                &ellipsis.chars().take(limit).collect::<String>(),
                Role::Muted,
            );
            return out;
        }
        let room = limit - tail;
        let mut out = Line::new();
        let mut used = 0;
        let mut last = Role::Muted;
        for span in &self.spans {
            let chunk = cut(&span.text, room - used);
            if !chunk.is_empty() {
                used += term::width(&chunk);
                out.push(&chunk, span.role);
                last = span.role;
            }
            if used >= room {
                break;
            }
        }
        out.push(ellipsis, last);
        out
    }
}

/// The prefix of `text` that fits in `room` cells.
fn cut(text: &str, room: usize) -> String {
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
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::{Cap, Depth};

    fn theme() -> Theme {
        let cap = Cap {
            vt: false,
            color: Depth::None,
            unicode: false,
            columns: 80,
            rows: 24,
        };
        Theme::new(&cap)
    }

    #[test]
    fn width_counts_cells_not_bytes() {
        let mut line = Line::new();
        line.push("chai", Role::Accent);
        line.push(" 0.19.0", Role::Muted);
        assert_eq!(line.width(), 11);
        assert_eq!(line.plain(), "chai 0.19.0");
    }

    #[test]
    fn padding_fills_to_the_column() {
        let mut line = Line::new();
        line.push("ok", Role::Ok);
        line.pad(6);
        line.push("done", Role::Text);
        assert_eq!(line.plain(), "ok    done");
    }

    #[test]
    fn a_cut_line_keeps_its_roles_and_its_width() {
        let mut line = Line::new();
        line.push("abcdef", Role::Accent);
        let cut = line.fitted(5, "...");
        assert_eq!(cut.plain(), "ab...");
        assert_eq!(cut.width(), 5);
        assert_eq!(cut.render(theme()), "ab...");
    }

    #[test]
    fn a_newline_in_a_value_becomes_a_space() {
        let mut line = Line::new();
        line.push("a\nb", Role::Text);
        assert_eq!(line.plain(), "a b");
    }
}
