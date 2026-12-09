//! Terminal styling: colours, symbols and plain-mode output.

use std::io::{self, IsTerminal, Write as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Output style chosen from the terminal and the environment.
#[derive(Debug, Clone)]
pub(crate) struct Style {
    color: bool,
    ascii: bool,
    /// Local offset in seconds when every line is prefixed with the time, as
    /// the service log needs.
    stamp: Option<i64>,
}

impl Style {
    /// Detects whether colour and Unicode symbols may be used.
    pub(crate) fn detect(force_plain: bool) -> Self {
        let no_color = std::env::var_os("NO_COLOR").is_some();
        let tty = io::stdout().is_terminal();
        let base = tty && !no_color && !force_plain;
        #[cfg(windows)]
        let color = base && enable_vt();
        #[cfg(not(windows))]
        let color = base;
        Style {
            color,
            ascii: force_plain || !tty,
            stamp: None,
        }
    }

    /// A copy that prefixes every line with the local time.
    ///
    /// The service writes to a file that is read long after the fact, so a row
    /// without a clock is hard to line up with a client log. The offset is
    /// asked from `date` once, which keeps the rest of the output library-free.
    pub(crate) fn stamped(&self) -> Style {
        Style {
            color: self.color,
            ascii: self.ascii,
            stamp: Some(local_offset_seconds()),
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

    /// True when the output can be redrawn in place.
    pub(crate) fn animated(&self) -> bool {
        !self.ascii
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn green(&self, text: &str) -> String {
        self.paint("32", text)
    }
    pub(crate) fn red(&self, text: &str) -> String {
        self.paint("31", text)
    }
    pub(crate) fn yellow(&self, text: &str) -> String {
        self.paint("33", text)
    }
    pub(crate) fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }
    pub(crate) fn bold(&self, text: &str) -> String {
        self.paint("1", text)
    }
    pub(crate) fn cyan(&self, text: &str) -> String {
        self.paint("36", text)
    }

    /// True in `--plain` mode or when stdout is not a terminal.
    pub(crate) fn plain(&self) -> bool {
        self.ascii
    }

    /// Keeps plain output to ASCII: a middle dot becomes a hyphen.
    fn ascii_text(&self, text: &str) -> String {
        if self.ascii {
            text.replace('·', "-")
        } else {
            text.to_owned()
        }
    }

    fn icon(&self, kind: char) -> &'static str {
        if self.ascii {
            match kind {
                'o' => "[ ok ]",
                '!' => "[warn]",
                'x' => "[fail]",
                'i' => "[info]",
                _ => "[    ]",
            }
        } else {
            match kind {
                'o' => "✓",
                '!' => "!",
                'x' => "✗",
                'i' => "·",
                _ => " ",
            }
        }
    }

    /// A colorized mark: success, attention, failure or neutral.
    pub(crate) fn mark(&self, kind: char) -> String {
        match kind {
            'o' => self.green(self.icon('o')),
            '!' => self.yellow(self.icon('!')),
            'x' => self.red(self.icon('x')),
            _ => self.dim(self.icon('i')),
        }
    }

    fn row(&self, kind: char, name: &str, detail: &str) {
        let icon = self.mark(kind);
        let detail = self.ascii_text(detail);
        let detail = match kind {
            '!' => self.yellow(&detail),
            'x' => self.red(&detail),
            _ => detail,
        };
        let name = format!("{name:<22}");
        let stamp = self.stamp();
        println!("  {stamp}{} {} {}", icon, self.bold(&name), detail);
    }

    pub(crate) fn ok(&self, name: &str, detail: &str) {
        self.row('o', name, detail);
    }
    pub(crate) fn warn(&self, name: &str, detail: &str) {
        self.row('!', name, detail);
    }
    pub(crate) fn err(&self, name: &str, detail: &str) {
        self.row('x', name, detail);
    }
    pub(crate) fn info(&self, name: &str, detail: &str) {
        self.row('i', name, detail);
    }

    pub(crate) fn hint(&self, text: &str) {
        let arrow = if self.ascii { "->" } else { "→" };
        let stamp = self.stamp();
        println!("  {stamp}{} {}", self.dim(arrow), self.dim(text));
    }

    /// Draws a bordered status panel with one row per checked item.
    pub(crate) fn panel(&self, title: &str, rows: &[(char, &str, &str)]) {
        let width: usize = 62;
        if self.ascii {
            let head = format!("+- {title} ");
            println!(
                "{head}{}",
                "-".repeat(width.saturating_sub(head.chars().count()))
            );
            for (kind, label, detail) in rows {
                let detail = self.ascii_text(detail);
                let line = format!("{} {:<10} {}", self.icon(*kind), label, detail);
                let pad = width.saturating_sub(line.chars().count() + 2);
                println!("| {line}{} |", " ".repeat(pad));
            }
            println!("+{}", "-".repeat(width + 2));
            return;
        }
        let head = format!("── {title} ");
        println!(
            "  ╭{}{}╮",
            head,
            "─".repeat(width.saturating_sub(head.chars().count()))
        );
        for (kind, label, detail) in rows {
            let detail = self.ascii_text(detail);
            let icon = self.mark(*kind);
            let colored = match kind {
                '!' => self.yellow(&detail),
                'x' => self.red(&detail),
                _ => detail.clone(),
            };
            let label = format!("{label:<10}");
            let raw = format!("{} {label} {detail}", self.icon(*kind));
            let pad = width.saturating_sub(raw.chars().count());
            println!(
                "  │ {} {} {}{} │",
                icon,
                self.bold(&label),
                colored,
                " ".repeat(pad)
            );
        }
        println!("  ╰{}╯", "─".repeat(width));
    }

    pub(crate) fn banner(&self, subtitle: &str) {
        let title = format!("chai {}", env!("CARGO_PKG_VERSION"));
        if self.ascii {
            let stamp = self.stamp();
            println!("{stamp}== {title} == {subtitle}");
            return;
        }
        println!();
        println!(
            "  {}  {}",
            self.cyan(&self.bold(&title)),
            self.dim(subtitle)
        );
        println!(
            "  {}",
            self.dim("────────────────────────────────────────────")
        );
        println!();
    }

    /// One-line heading: the product name and a short state on the right.
    pub(crate) fn title(&self, text: &str, detail: &str) {
        let detail = self.ascii_text(detail);
        if detail.is_empty() {
            println!("  {}", self.cyan(&self.bold(text)));
        } else {
            println!("  {}  {}", self.cyan(&self.bold(text)), detail);
        }
        println!();
    }

    /// A dim section label above a group of rows or items.
    pub(crate) fn section(&self, title: &str) {
        println!("  {}", self.dim(title));
    }

    /// A menu line: a right-aligned key and its label.
    pub(crate) fn item(&self, key: &str, text: &str) {
        let key = format!("{key:>2}");
        println!("   {}  {}", self.bold(&key), text);
    }

    /// Rows sharing one label column; only attention rows tint their value.
    pub(crate) fn rows(&self, width: usize, rows: &[(char, &str, &str)]) {
        for (kind, label, value) in rows {
            let icon = self.mark(*kind);
            let value = self.ascii_text(value);
            let value = match kind {
                '!' => self.yellow(&value),
                'x' => self.red(&value),
                _ => value,
            };
            println!(
                "  {} {} {}",
                icon,
                self.dim(&format!("{label:<width$}")),
                value
            );
        }
    }
}

/// Enables ANSI/VT processing in the classic Windows 10/11 console.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Win32 console mode requires raw FFI calls")]
fn enable_vt() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(handle: u32) -> isize;
        fn GetConsoleMode(handle: isize, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: isize, mode: u32) -> i32;
    }
    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // -11
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    unsafe {
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode: u32 = 0;
        if GetConsoleMode(handle, &raw mut mode) == 0 {
            return false;
        }
        SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

/// A single-line activity indicator for a long check.
///
/// The animation lives on its own thread and is removed on drop, so a panic in
/// the work still leaves the terminal clean. Plain and piped output stays quiet.
pub(crate) struct Spinner {
    stop: Option<Arc<AtomicBool>>,
    handle: Option<JoinHandle<()>>,
}

impl Spinner {
    /// Starts the indicator when the output is a terminal.
    pub(crate) fn start(style: &Style, label: &str) -> Spinner {
        if !style.animated() {
            return Spinner {
                stop: None,
                handle: None,
            };
        }
        let stop = Arc::new(AtomicBool::new(false));
        let signal = Arc::clone(&stop);
        let label = label.to_owned();
        let ascii = style.ascii;
        let handle = thread::spawn(move || animate(&signal, &label, ascii));
        Spinner {
            stop: Some(stop),
            handle: Some(handle),
        }
    }

    fn finish(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        self.finish();
    }
}

fn animate(stop: &AtomicBool, label: &str, ascii: bool) {
    let frames: &[&str] = if ascii {
        &["|", "/", "-", "\\"]
    } else {
        &[
            "\u{280b}", "\u{2819}", "\u{2839}", "\u{2838}", "\u{283c}", "\u{2834}", "\u{2826}",
            "\u{2827}", "\u{2807}", "\u{280f}",
        ]
    };
    let mut index = 0;
    while !stop.load(Ordering::Relaxed) {
        print!("\r  {} {label}", frames[index % frames.len()]);
        let _ = io::stdout().flush();
        index += 1;
        thread::sleep(Duration::from_millis(90));
    }
    print!("\r{}\r", " ".repeat(label.chars().count() + 6));
    let _ = io::stdout().flush();
}

/// Runs `work` behind an indicator and returns its value.
pub(crate) fn spin<T>(style: &Style, label: &str, work: impl FnOnce() -> T) -> T {
    let _spinner = Spinner::start(style, label);
    work()
}

/// Local UTC offset in seconds, asked from `date` once per stamped style.
fn local_offset_seconds() -> i64 {
    let Ok(output) = std::process::Command::new("date").arg("+%z").output() else {
        return 0;
    };
    parse_offset(&String::from_utf8_lossy(&output.stdout))
}

/// Parses a `date +%z` offset such as `+1000` or `-0530`.
fn parse_offset(text: &str) -> i64 {
    let text = text.trim();
    let (sign, digits) = match text.as_bytes().first() {
        Some(b'-') => (-1, &text[1..]),
        Some(b'+') => (1, &text[1..]),
        _ => return 0,
    };
    let hours: i64 = digits
        .get(..2)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let minutes: i64 = digits
        .get(2..4)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    sign * (hours * 3_600 + minutes * 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_utc_offset() {
        assert_eq!(parse_offset("+1000\n"), 36_000);
        assert_eq!(parse_offset("-0530"), -19_800);
        assert_eq!(parse_offset("+0000"), 0);
        assert_eq!(parse_offset(""), 0);
        assert_eq!(parse_offset("junk"), 0);
    }
}
