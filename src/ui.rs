//! Terminal styling: colours, symbols and plain-mode output.

use std::io::{self, IsTerminal};

/// Output style chosen from the terminal and the environment.
#[derive(Debug, Clone)]
pub(crate) struct Style {
    color: bool,
    ascii: bool,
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
        }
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

    fn row(&self, kind: char, name: &str, detail: &str) {
        let icon = match kind {
            'o' => self.green(self.icon('o')),
            '!' => self.yellow(self.icon('!')),
            'x' => self.red(self.icon('x')),
            _ => self.dim(self.icon('i')),
        };
        let detail = match kind {
            '!' => self.yellow(detail),
            'x' => self.red(detail),
            _ => detail.to_owned(),
        };
        let name = format!("{name:<22}");
        println!("  {} {} {}", icon, self.bold(&name), detail);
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
        println!("  {} {}", self.dim("→"), self.dim(text));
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
            let icon = match kind {
                'o' => self.green(self.icon('o')),
                '!' => self.yellow(self.icon('!')),
                'x' => self.red(self.icon('x')),
                _ => self.dim(self.icon('i')),
            };
            let colored = match kind {
                '!' => self.yellow(detail),
                'x' => self.red(detail),
                _ => detail.to_string(),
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
            println!("== {title} == {subtitle}");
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
