use std::io::{self, IsTerminal};

#[derive(Clone, Copy)]
pub struct Style {
    color: bool,
    ascii: bool,
}

impl Style {
    pub fn detect(force_plain: bool) -> Self {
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

    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{}m{}\x1b[0m", code, s)
        } else {
            s.to_string()
        }
    }

    pub fn green(&self, s: &str) -> String {
        self.paint("32", s)
    }
    pub fn red(&self, s: &str) -> String {
        self.paint("31", s)
    }
    pub fn yellow(&self, s: &str) -> String {
        self.paint("33", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.paint("2", s)
    }
    pub fn bold(&self, s: &str) -> String {
        self.paint("1", s)
    }
    pub fn cyan(&self, s: &str) -> String {
        self.paint("36", s)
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
            _ => detail.to_string(),
        };
        let name = format!("{:<22}", name);
        println!("  {} {} {}", icon, self.bold(&name), detail);
    }

    pub fn ok(&self, name: &str, detail: &str) {
        self.row('o', name, detail);
    }
    pub fn warn(&self, name: &str, detail: &str) {
        self.row('!', name, detail);
    }
    pub fn err(&self, name: &str, detail: &str) {
        self.row('x', name, detail);
    }
    pub fn info(&self, name: &str, detail: &str) {
        self.row('i', name, detail);
    }
    pub fn hint(&self, text: &str) {
        println!("  {} {}", self.dim("→"), self.dim(text));
    }

    pub fn banner(&self, subtitle: &str) {
        let title = format!("chai {}", env!("CARGO_PKG_VERSION"));
        if self.ascii {
            println!("== {} == {}", title, subtitle);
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

/// Включает ANSI/VT-режим в классической консоли Windows 10/11.
#[cfg(windows)]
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
        if GetConsoleMode(handle, &mut mode) == 0 {
            return false;
        }
        SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}
