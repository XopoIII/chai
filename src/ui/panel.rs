//! Panels, cards and headings: the parts of a screen that frame other rows.

use crate::term;
use crate::theme::Role;

use super::Style;
use super::text::Line;

/// Column where a menu description starts.
const DESCRIPTION: usize = 30;

impl Style {
    /// The lines of a bordered panel with one row per checked item.
    pub(super) fn panel_lines(&self, title: &str, rows: &[(char, &str, &str)]) -> Vec<Line> {
        let glyphs = self.glyphs();
        let glyph_width = rows
            .iter()
            .map(|(kind, _, _)| term::width(self.icon(*kind)))
            .max()
            .unwrap_or(1);
        // A label longer than the screen would push the value off the edge.
        let label_width = rows
            .iter()
            .map(|(_, label, _)| term::width(label))
            .max()
            .unwrap_or(0)
            .max(1)
            .min(self.cap.width().saturating_sub(glyph_width + 8).max(1));
        let mut detail_width = 0;
        for (_, _, detail) in rows {
            detail_width = detail_width.max(term::width(detail));
        }
        // One row: gutter, border, space, mark, space, label, space, value,
        // space, border. Everything between the borders is the inner width.
        let content = glyph_width + 1 + label_width + 1 + detail_width;
        let max_inner = self.cap.width().saturating_sub(4);
        let minimum = glyph_width + 1 + label_width + 1 + 1;
        let inner = content.min(max_inner).max(minimum.min(max_inner));
        let title = term::fit(title, inner.saturating_sub(4), glyphs.ellipsis);
        let title_width = term::width(&title);
        let [
            top_left,
            top_right,
            bottom_left,
            bottom_right,
            horizontal,
            vertical,
        ] = glyphs.boxed;
        let mut lines = Vec::new();

        let mut top = Line::new();
        top.push("  ", Role::Text);
        top.push(&top_left.to_string(), Role::Faint);
        top.push(&format!("{horizontal} "), Role::Faint);
        top.push_bold(&title, Role::Accent);
        top.push(" ", Role::Faint);
        let fill = inner.saturating_sub(title_width + 1);
        top.push(&horizontal.to_string().repeat(fill), Role::Faint);
        top.push(&top_right.to_string(), Role::Faint);
        lines.push(top);

        for (kind, label, detail) in rows {
            let mut body = Line::new();
            body.push("  ", Role::Text);
            body.push(&vertical.to_string(), Role::Faint);
            body.push(" ", Role::Text);
            body.push(self.icon(*kind), Self::role(*kind));
            body.pad(4 + glyph_width + 1);
            body.push_bold(label, Role::Strong);
            body.pad(4 + glyph_width + 1 + label_width + 1);
            let room = inner.saturating_sub(body.width() - 4);
            let detail = term::fit(detail, room, glyphs.ellipsis);
            body.push(&detail, Self::value_role(*kind));
            body.pad(4 + inner);
            body.push(" ", Role::Text);
            body.push(&vertical.to_string(), Role::Faint);
            lines.push(body);
        }

        let mut bottom = Line::new();
        bottom.push("  ", Role::Text);
        bottom.push(&bottom_left.to_string(), Role::Faint);
        bottom.push(&horizontal.to_string().repeat(inner + 2), Role::Faint);
        bottom.push(&bottom_right.to_string(), Role::Faint);
        lines.push(bottom);
        lines
    }

    /// The lines of a card with no label column: one mark and one sentence.
    pub(super) fn card_lines(&self, title: &str, rows: &[(char, &str)]) -> Vec<Line> {
        let glyphs = self.glyphs();
        let glyph_width = rows
            .iter()
            .map(|(kind, _)| term::width(self.icon(*kind)))
            .max()
            .unwrap_or(1);
        let mut text_width = 0;
        for (_, text) in rows {
            text_width = text_width.max(term::width(text));
        }
        let content = glyph_width + 1 + text_width;
        let max_inner = self.cap.width().saturating_sub(4);
        let minimum = glyph_width + 2;
        let inner = content.min(max_inner).max(minimum.min(max_inner));
        let title = term::fit(title, inner.saturating_sub(4), glyphs.ellipsis);
        let title_width = term::width(&title);
        let [
            top_left,
            top_right,
            bottom_left,
            bottom_right,
            horizontal,
            vertical,
        ] = glyphs.boxed;
        let mut lines = Vec::new();

        let mut top = Line::new();
        top.push("  ", Role::Text);
        top.push(&top_left.to_string(), Role::Faint);
        top.push(&format!("{horizontal} "), Role::Faint);
        top.push_bold(&title, Role::Accent);
        top.push(" ", Role::Faint);
        top.push(
            &horizontal
                .to_string()
                .repeat(inner.saturating_sub(title_width + 1)),
            Role::Faint,
        );
        top.push(&top_right.to_string(), Role::Faint);
        lines.push(top);

        for (kind, text) in rows {
            let mut body = Line::new();
            body.push("  ", Role::Text);
            body.push(&vertical.to_string(), Role::Faint);
            body.push(" ", Role::Text);
            body.push(self.icon(*kind), Self::role(*kind));
            body.pad(4 + glyph_width + 1);
            let room = inner.saturating_sub(glyph_width + 1);
            body.push(
                &term::fit(text, room, glyphs.ellipsis),
                Self::value_role(*kind),
            );
            body.pad(4 + inner);
            body.push(" ", Role::Text);
            body.push(&vertical.to_string(), Role::Faint);
            lines.push(body);
        }

        let mut bottom = Line::new();
        bottom.push("  ", Role::Text);
        bottom.push(&bottom_left.to_string(), Role::Faint);
        bottom.push(&horizontal.to_string().repeat(inner + 2), Role::Faint);
        bottom.push(&bottom_right.to_string(), Role::Faint);
        lines.push(bottom);
        lines
    }

    /// Draws a bordered panel with one row per checked item.
    pub(crate) fn panel(&self, title: &str, rows: &[(char, &str, &str)]) {
        for line in self.panel_lines(title, rows) {
            self.emit(&line);
        }
    }

    pub(crate) fn banner(&self, subtitle: &str) {
        let version = env!("CARGO_PKG_VERSION");
        let subtitle = crate::i18n::translate(subtitle).unwrap_or_else(|| subtitle.to_owned());
        if !self.cap.unicode {
            self.emit_text(&format!("== chai {version} == {subtitle}"));
            return;
        }
        let glyphs = self.glyphs();
        self.emit_text("");
        let mut line = Line::new();
        line.push("  ", Role::Text);
        line.push_bold("chai", Role::Accent);
        line.push(&format!(" {version}"), Role::Faint);
        if !subtitle.is_empty() {
            line.push("  \u{b7}  ", Role::Faint);
            line.push(&subtitle, Role::Muted);
        }
        self.emit(&line.fitted(self.cap.width(), glyphs.ellipsis));
        self.emit(&self.rule(self.cap.width()));
        self.emit_text("");
    }

    /// A dim horizontal rule of `width` cells.
    fn rule(&self, width: usize) -> Line {
        let mut line = Line::new();
        line.push("  ", Role::Text);
        line.push(&self.glyphs().rule.to_string().repeat(width), Role::Faint);
        line
    }

    /// One-line heading: the product name and a short state on the right.
    pub(crate) fn title(&self, text: &str, detail: &str) {
        let mut line = Line::new();
        if !self.cap.unicode {
            line.push("  ", Role::Text);
            line.push_bold(text, Role::Accent);
            if !detail.is_empty() {
                line.push("  ", Role::Text);
                line.push(detail, Role::Muted);
            }
            self.emit(&line);
            self.emit_text("");
            return;
        }
        line.push("  ", Role::Text);
        line.push_bold(text, Role::Accent);
        if !detail.is_empty() {
            let room = self.cap.width();
            let width = term::width(detail);
            if line.width() + 2 + width <= room {
                line.pad_right(room, detail, Role::Muted);
            } else {
                self.emit(&line);
                line = Line::new();
                line.push("  ", Role::Text);
                line.push(detail, Role::Muted);
            }
        }
        self.emit(&line);
        self.emit_text("");
    }

    /// The wordmark and one live state, right-aligned.
    pub(crate) fn heading(&self, kind: char, detail: &str) {
        let detail = crate::i18n::translate(detail).unwrap_or_else(|| detail.to_owned());
        if !self.cap.unicode {
            self.title(
                &format!("chai {}", env!("CARGO_PKG_VERSION")),
                &format!("{} {detail}", self.icon(kind)),
            );
            return;
        }
        let room = self.cap.width();
        let detail_width = 1 + 1 + term::width(&detail);
        let mut line = Line::new();
        line.push("  ", Role::Text);
        line.push_bold("chai", Role::Accent);
        line.push(&format!(" {}", env!("CARGO_PKG_VERSION")), Role::Faint);
        if line.width() + detail_width + 2 <= room {
            line.pad(room - detail_width);
            line.push(self.icon(kind), Self::role(kind));
            line.push(" ", Role::Text);
            line.push(&detail, Role::Muted);
            self.emit(&line);
        } else {
            self.emit(&line);
            self.field(kind, "status", &detail);
        }
        self.emit_text("");
    }

    /// A dim section label above a group of rows or items.
    pub(crate) fn section(&self, title: &str) {
        let mut line = Line::new();
        line.push("  ", Role::Text);
        line.push(title, Role::Muted);
        if self.cap.unicode {
            let fill = self.cap.width().saturating_sub(term::width(title) + 1);
            if fill >= 3 {
                line.push(" ", Role::Text);
                line.push(&self.glyphs().rule.to_string().repeat(fill), Role::Faint);
            }
        }
        self.emit(&line);
    }

    /// The lines of a menu entry, with the description in its own column.
    pub(super) fn entry_lines(&self, key: &str, label: &str, detail: &str) -> Vec<Line> {
        let mut line = Line::new();
        line.push("    ", Role::Text);
        line.push_bold(&format!("{key:>2}"), Role::Accent);
        line.push("  ", Role::Text);
        line.push_bold(label, Role::Strong);
        if detail.is_empty() {
            return vec![line];
        }
        if self.cap.width() >= DESCRIPTION + 16 {
            line.pad(DESCRIPTION.max(line.width() + 2));
            line.push(detail, Role::Muted);
            return vec![line.fitted(self.cap.width(), self.glyphs().ellipsis)];
        }
        let mut next = Line::new();
        next.push("      ", Role::Text);
        next.push(detail, Role::Muted);
        vec![line, next.fitted(self.cap.width(), self.glyphs().ellipsis)]
    }

    /// A menu line with a description of what the action does.
    pub(crate) fn entry(&self, key: &str, label: &str, detail: &str) {
        for line in self.entry_lines(key, label, detail) {
            self.emit(&line);
        }
    }

    /// The selected menu line: one amber bar across the width.
    pub(crate) fn entry_selected(&self, key: &str, label: &str, detail: &str) {
        use std::io::Write as _;

        let glyphs = self.glyphs();
        let mut line = Line::new();
        line.push("  ", Role::Text);
        line.push(glyphs.pointer, Role::Text);
        line.push(" ", Role::Text);
        line.push(&format!("{key:>2}"), Role::Text);
        line.push("  ", Role::Text);
        line.push(label, Role::Text);
        if !detail.is_empty() {
            line.pad(DESCRIPTION.max(line.width() + 2));
            line.push(detail, Role::Text);
        }
        let width = self.cap.width() + term::GUTTER - 1;
        let mut line = line.fitted(width, glyphs.ellipsis);
        line.pad(width);
        println!("\r\x1b[2K{}", self.theme.selected(&line.plain()));
        let _ = std::io::stdout().flush();
    }

    /// The last card of a command: what changed and what to do next.
    pub(crate) fn done(&self, detail: &str, next: Option<&str>) {
        if !self.cap.unicode {
            self.ok("done", detail);
            if let Some(next) = next {
                self.hint(next);
            }
            return;
        }
        let mut rows = vec![('o', detail)];
        if let Some(next) = next {
            rows.push(('a', next));
        }
        for line in self.card_lines("done", &rows) {
            self.emit(&line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::sample;

    #[test]
    fn a_menu_description_keeps_its_column() {
        let style = sample(80, true);
        let lines = style.entry_lines("8", "Patch Antigravity", "optional, a backup is kept");
        assert_eq!(lines.len(), 1);
        let text = lines[0].plain();
        let column = term::width(&text[..text.find("optional").unwrap()]);
        assert_eq!(column, DESCRIPTION);
        assert!(lines[0].width() <= style.cap.width());
    }

    #[test]
    fn a_narrow_terminal_moves_the_description_to_its_own_line() {
        let style = sample(40, true);
        let lines = style.entry_lines("8", "Patch Antigravity", "optional, a backup is kept");
        assert_eq!(lines.len(), 2);
        for line in &lines {
            assert!(line.width() <= style.cap.width());
        }
    }

    #[test]
    fn every_card_line_has_the_same_width() {
        let style = sample(80, true);
        let lines = style.card_lines("done", &[('o', "chai starts at boot"), ('a', "run `chai`")]);
        let width = lines[0].width();
        for line in &lines {
            assert_eq!(line.width(), width);
        }
        assert!(width <= style.cap.columns);
    }
}
