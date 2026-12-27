//! Terminal styling: colours, symbols and the screens every command prints.
//!
//! One theme drives every surface. A pipe, a log file or `--plain` gets the same
//! lines without colour and with ASCII marks, so a support file stays readable;
//! a real terminal gets the amber palette, aligned columns and rounded panels.

mod live;
mod panel;
mod screen;
mod text;

use std::fs::File;
use std::io::Write as _;
#[cfg(windows)]
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::i18n;

#[cfg(any(windows, test))]
use crate::term::Depth;
use crate::term::{self, Cap};
use crate::theme::{Glyphs, Role, Theme};

use text::Line;

pub(crate) use live::spin;
pub(crate) use screen::Screen;

/// Label column shared by every screen.
pub(crate) const LABEL: usize = 14;

/// Output style chosen from the terminal and the environment.
#[derive(Debug, Clone)]
pub(crate) struct Style {
    cap: Cap,
    theme: Theme,
    /// Local offset in seconds when every line is prefixed with the time, as
    /// the service log needs.
    stamp: Option<i64>,
    /// Optional file that receives a plain copy of every printed line. The
    /// Windows service has no stdout of its own, so it logs through this.
    log: Option<Arc<Mutex<File>>>,
}

/// Builds a style with fixed capabilities, for tests that draw a screen.
#[cfg(test)]
pub(crate) fn sample(columns: usize, unicode: bool) -> Style {
    i18n::set_language_for_tests(i18n::Language::En);
    let cap = Cap {
        vt: unicode,
        color: Depth::None,
        unicode,
        columns,
        rows: 40,
    };
    Style {
        cap,
        theme: Theme::new(&cap),
        stamp: None,
        log: None,
    }
}

/// Formats an age in seconds the way the screens show it.
pub(crate) fn age(seconds: u64) -> String {
    i18n::age(seconds)
}

/// `1 domain` or `4 domains`: the noun agrees with the count it follows.
pub(crate) fn domains(count: usize) -> String {
    i18n::domains(count)
}

impl Style {
    /// Detects whether colour and Unicode symbols may be used.
    pub(crate) fn detect(force_plain: bool) -> Self {
        let cap = Cap::detect(force_plain);
        Style {
            cap,
            theme: Theme::new(&cap),
            stamp: None,
            log: None,
        }
    }

    /// A copy that prefixes every line with the local time.
    ///
    /// The service writes to a file that is read long after the fact, so a row
    /// without a clock is hard to line up with a client log. The offset is
    /// asked from `date` once, which keeps the rest of the output library-free.
    pub(crate) fn stamped(&self) -> Style {
        Style {
            stamp: Some(crate::clock::local_offset_seconds()),
            ..self.clone()
        }
    }

    /// A copy that appends a plain copy of every line to `path`.
    ///
    /// Only the Windows task needs it: launchd and systemd already redirect the
    /// service output to the log file.
    #[cfg(windows)]
    pub(crate) fn with_log(&self, path: &Path) -> std::io::Result<Style> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        let cap = Cap {
            color: Depth::None,
            unicode: false,
            ..self.cap
        };
        Ok(Style {
            cap,
            theme: Theme::new(&cap),
            log: Some(Arc::new(Mutex::new(file))),
            ..self.clone()
        })
    }

    /// True in `--plain` mode or when stdout is not a terminal.
    pub(crate) fn plain(&self) -> bool {
        !self.cap.unicode
    }

    /// True when the cursor can be moved to redraw a status line.
    pub(crate) fn animated(&self) -> bool {
        self.cap.unicode && self.cap.vt
    }

    /// True when the terminal is too short for the full menu.
    pub(crate) fn compact(&self) -> bool {
        self.cap.rows < 30
    }

    /// Paints one piece of text for a full-screen view.
    pub(crate) fn paint(&self, role: Role, bold: bool, text: &str) -> String {
        let text = i18n::translate(text).unwrap_or_else(|| text.to_owned());
        self.theme.paint(role, bold, &text)
    }

    /// Paints a selected row with the same amber bar as the main menu.
    pub(crate) fn paint_selected(&self, text: &str) -> String {
        let text = i18n::translate(text).unwrap_or_else(|| text.to_owned());
        self.theme.selected(&text)
    }

    /// Usable width inside the gutter, capped for readability.
    pub(crate) fn width(&self) -> usize {
        self.cap.width()
    }

    /// Re-reads the terminal size before redrawing a full-screen view.
    pub(crate) fn refresh_size(&mut self) {
        self.cap.refresh_size();
    }

    fn glyphs(&self) -> &'static Glyphs {
        Theme::glyphs(self.cap.unicode)
    }

    /// Prints one line and mirrors it to the log, when one is attached.
    fn emit(&self, line: &Line) {
        let stamp = self.stamp();
        println!("{stamp}{}", line.render(self.theme));
        if let Some(log) = &self.log
            && let Ok(mut file) = log.lock()
        {
            let _ = writeln!(file, "{stamp}{}", line.plain());
        }
    }

    /// Prints one plain-text line, stamped and mirrored like a styled one.
    fn emit_text(&self, text: &str) {
        let stamp = self.stamp();
        println!("{stamp}{text}");
        if let Some(log) = &self.log
            && let Ok(mut file) = log.lock()
        {
            let _ = writeln!(file, "{stamp}{text}");
        }
    }

    fn stamp(&self) -> String {
        let Some(offset) = self.stamp else {
            return String::new();
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs());
        let local = (now as i64 + offset).rem_euclid(86_400);
        format!(
            "[{:02}:{:02}:{:02}] ",
            local / 3_600,
            local % 3_600 / 60,
            local % 60
        )
    }

    /// The visible mark of one row: success, attention, failure or neutral.
    fn icon(&self, kind: char) -> &'static str {
        let glyphs = Theme::glyphs(self.cap.unicode);
        match kind {
            'o' => glyphs.ok,
            '!' => glyphs.warn,
            'x' => glyphs.err,
            'a' => glyphs.arrow,
            _ => glyphs.info,
        }
    }

    /// The colour of one row.
    fn role(kind: char) -> Role {
        match kind {
            'o' => Role::Ok,
            '!' => Role::Warn,
            'x' => Role::Err,
            _ => Role::Muted,
        }
    }

    /// The colour of the value of one row.
    fn value_role(kind: char) -> Role {
        match kind {
            '!' => Role::Warn,
            'x' => Role::Err,
            'a' => Role::Muted,
            _ => Role::Text,
        }
    }

    /// Builds the lines of one row: a mark, a label and a value.
    ///
    /// A long value wraps under itself instead of starting at column zero, so a
    /// path or an error message stays attached to its label.
    fn row_lines(&self, kind: char, label: &str, detail: &str, width: usize) -> Vec<Line> {
        let mut head = Line::new();
        head.push("  ", Role::Text);
        head.push(self.icon(kind), Self::role(kind));
        head.push(" ", Role::Text);
        let label_width = width.max(term::width(label));
        let label_start = head.width();
        head.push_bold(label, Role::Strong);
        head.pad(label_start + label_width);
        head.push(" ", Role::Text);
        let prefix = head.width();
        let available = self.cap.width().saturating_sub(prefix);
        let mut lines = Vec::new();
        if !self.cap.unicode || term::width(detail) <= available || available < 16 {
            head.push(detail, Self::value_role(kind));
            lines.push(head);
            return lines;
        }
        let wrapped = term::wrap(detail, available);
        if let Some(first) = wrapped.first() {
            head.push(first, Self::value_role(kind));
        }
        lines.push(head);
        for rest in wrapped.iter().skip(1) {
            let mut line = Line::new();
            line.push(&" ".repeat(prefix), Role::Text);
            line.push(rest, Self::value_role(kind));
            lines.push(line);
        }
        lines
    }

    pub(crate) fn ok(&self, name: &str, detail: &str) {
        self.field('o', name, detail);
    }
    pub(crate) fn warn(&self, name: &str, detail: &str) {
        self.field('!', name, detail);
    }
    pub(crate) fn err(&self, name: &str, detail: &str) {
        self.field('x', name, detail);
    }
    pub(crate) fn info(&self, name: &str, detail: &str) {
        self.field('i', name, detail);
    }

    /// One row with the standard label column.
    pub(crate) fn field(&self, kind: char, name: &str, detail: &str) {
        for line in self.row_lines(kind, name, detail, LABEL) {
            self.emit(&line);
        }
    }

    /// Rows sharing one label column.
    pub(crate) fn rows(&self, width: usize, rows: &[(char, &str, &str)]) {
        for (kind, label, value) in rows {
            for line in self.row_lines(*kind, label, value, width) {
                self.emit(&line);
            }
        }
    }

    pub(crate) fn hint(&self, text: &str) {
        let arrow = self.glyphs().arrow;
        let mut line = Line::new();
        line.push("  ", Role::Text);
        line.push(arrow, Role::Muted);
        line.push(" ", Role::Muted);
        line.push(text, Role::Muted);
        self.emit(&line);
    }

    /// An empty line, which a log file keeps as well.
    pub(crate) fn blank(&self) {
        self.emit_text("");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(columns: usize) -> Style {
        let cap = Cap {
            vt: false,
            color: Depth::None,
            unicode: true,
            columns,
            rows: 40,
        };
        Style {
            cap,
            theme: Theme::new(&cap),
            stamp: None,
            log: None,
        }
    }

    #[test]
    fn a_long_value_wraps_under_its_label() {
        let style = style(60);
        let lines = style.row_lines('o', "proxy", &"x".repeat(120), 14);
        assert!(lines.len() > 1);
        for line in &lines {
            assert!(line.width() <= style.cap.width(), "line is too wide");
        }
    }

    #[test]
    fn a_panel_is_rectangular_and_fits_the_screen() {
        let style = style(80);
        let lines = style.panel_lines(
            "what works",
            &[
                ('o', "Gemini", "4 of 4 domains · 45.91.138.24 · smart dns"),
                ('!', "ChatGPT", "left direct: no relay passed the TLS check"),
            ],
        );
        let width = lines[0].width();
        assert!(width <= style.cap.columns);
        for line in &lines {
            assert_eq!(line.width(), width, "panel line is not square");
        }
    }

    #[test]
    fn a_narrow_screen_still_gets_one_piece_per_line() {
        let style = style(30);
        let lines = style.panel_lines("done", &[('o', "result", "chai starts at boot")]);
        for line in &lines {
            assert!(line.width() <= style.cap.columns);
        }
    }

    #[test]
    fn plain_rows_keep_the_bracket_marks() {
        let style = Style::detect(true);
        assert_eq!(style.icon('o'), "[ ok ]");
        assert_eq!(style.icon('!'), "[warn]");
        assert_eq!(style.icon('x'), "[fail]");
    }

    #[cfg(windows)]
    #[test]
    fn mirrors_every_line_to_the_log_file() {
        i18n::set_language_for_tests(i18n::Language::En);
        let path = std::env::temp_dir().join(format!("chai-ui-log-{}.txt", std::process::id()));
        let style = Style::detect(true).with_log(&path).unwrap();
        style.ok("wsl", "proxy 127.0.0.1:8899 answers");
        style.warn("proxy", "not listening");
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.contains("[ ok ]"));
        assert!(text.contains("proxy 127.0.0.1:8899 answers"));
        assert!(text.contains("[warn]"));
        assert!(text.contains("not listening"));
    }
}
