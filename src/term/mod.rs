//! Terminal capabilities: colour depth, glyph support and the column count.
//!
//! Everything here is best-effort. A terminal that cannot answer a question gets
//! the conservative answer, so the screens stay readable on a pipe, in a legacy
//! console or over a serial line.

use std::io::{self, IsTerminal};

pub(crate) mod keys;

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

#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "the Win32 console code page and size have no safe wrapper without extra crates"
)]
mod sys {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::Depth;

    /// The output handle of the standard output stream.
    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;
    /// The input handle of the standard input stream.
    const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6;
    /// `ENABLE_VIRTUAL_TERMINAL_PROCESSING`.
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    /// Line input, echo and Ctrl-C processing of the console.
    const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
    const ENABLE_LINE_INPUT: u32 = 0x0002;
    const ENABLE_ECHO_INPUT: u32 = 0x0004;
    /// `ENABLE_VIRTUAL_TERMINAL_INPUT`.
    const ENABLE_VIRTUAL_TERMINAL_INPUT: u32 = 0x0200;
    /// The UTF-8 code page.
    const UTF8: u32 = 65001;

    /// Code page to restore, or zero when nothing was changed.
    static PREVIOUS_CP: AtomicU32 = AtomicU32::new(0);

    /// `COORD`: a cell position.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Coord {
        x: i16,
        y: i16,
    }

    /// `SMALL_RECT`: the visible window, in cells.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }

    /// `CONSOLE_SCREEN_BUFFER_INFO`: only the window field is read.
    #[repr(C)]
    struct ScreenBufferInfo {
        size: Coord,
        cursor: Coord,
        attributes: u16,
        window: SmallRect,
        maximum: Coord,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(handle: u32) -> isize;
        fn GetConsoleMode(handle: isize, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: isize, mode: u32) -> i32;
        fn GetConsoleScreenBufferInfo(handle: isize, info: *mut ScreenBufferInfo) -> i32;
        fn GetConsoleOutputCP() -> u32;
        fn SetConsoleOutputCP(code: u32) -> i32;
        fn ReadFile(
            file: isize,
            buffer: *mut core::ffi::c_void,
            length: u32,
            read: *mut u32,
            overlapped: *mut core::ffi::c_void,
        ) -> i32;
        fn WaitForSingleObject(handle: *mut core::ffi::c_void, milliseconds: u32) -> u32;
    }

    /// Turns on ANSI processing in the classic console.
    pub(super) fn vt() -> bool {
        unsafe {
            let handle = GetStdHandle(STD_OUTPUT_HANDLE);
            let mut mode: u32 = 0;
            if GetConsoleMode(handle, &raw mut mode) == 0 {
                return false;
            }
            SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
        }
    }

    /// Reports the visible column and row count of the console.
    pub(super) fn size() -> Option<(usize, usize)> {
        unsafe {
            let handle = GetStdHandle(STD_OUTPUT_HANDLE);
            let mut info = ScreenBufferInfo {
                size: Coord { x: 0, y: 0 },
                cursor: Coord { x: 0, y: 0 },
                attributes: 0,
                window: SmallRect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                maximum: Coord { x: 0, y: 0 },
            };
            if GetConsoleScreenBufferInfo(handle, &raw mut info) == 0 {
                return None;
            }
            let columns = i32::from(info.window.right) - i32::from(info.window.left) + 1;
            let rows = i32::from(info.window.bottom) - i32::from(info.window.top) + 1;
            let columns = usize::try_from(columns).ok().filter(|value| *value > 0)?;
            let rows = usize::try_from(rows).ok().filter(|value| *value > 0)?;
            Some((columns, rows))
        }
    }

    /// The console input handle, when there is one.
    pub(super) fn input() -> Option<isize> {
        let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        (handle != 0 && handle != -1).then_some(handle)
    }

    /// Reads the current input mode of the console.
    pub(super) fn input_mode(handle: isize) -> Option<u32> {
        let mut mode: u32 = 0;
        (unsafe { GetConsoleMode(handle, &raw mut mode) } != 0).then_some(mode)
    }

    /// Writes an input mode and reports whether it took effect.
    pub(super) fn set_input_mode(handle: isize, mode: u32) -> bool {
        unsafe { SetConsoleMode(handle, mode) != 0 }
    }

    /// True when the console has input within `milliseconds`.
    pub(super) fn wait_input(handle: isize, milliseconds: u32) -> bool {
        unsafe { WaitForSingleObject(handle as *mut core::ffi::c_void, milliseconds) == 0 }
    }

    /// Reads exactly one byte from the console, blocking until one arrives.
    ///
    /// `std::io::stdin()` keeps a read-ahead buffer, which swallows the rest of
    /// an arrow key sequence; the wait then sees an empty console and a lone
    /// Escape closes the menu. One byte at a time keeps the queue honest.
    pub(super) fn read_input(handle: isize, byte: &mut u8) -> bool {
        let mut read: u32 = 0;
        let ok = unsafe {
            ReadFile(
                handle,
                std::ptr::from_mut(byte).cast(),
                1,
                &raw mut read,
                std::ptr::null_mut(),
            )
        };
        ok != 0 && read == 1
    }

    /// The mode that turns keys into escape sequences one at a time.
    pub(super) fn raw_input(mode: u32) -> u32 {
        (mode & !(ENABLE_PROCESSED_INPUT | ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT))
            | ENABLE_VIRTUAL_TERMINAL_INPUT
    }

    /// Switches the console to UTF-8 so box drawing renders as characters.
    pub(super) fn utf8_output() -> bool {
        unsafe {
            let current = GetConsoleOutputCP();
            if current == UTF8 {
                return true;
            }
            if SetConsoleOutputCP(UTF8) == 0 {
                return false;
            }
            PREVIOUS_CP.store(current, Ordering::Relaxed);
            true
        }
    }

    /// Puts the previous code page back.
    pub(super) fn restore() {
        let previous = PREVIOUS_CP.swap(0, Ordering::Relaxed);
        if previous != 0 && previous != UTF8 {
            unsafe {
                let _ = SetConsoleOutputCP(previous);
            }
        }
    }

    /// Picks a colour depth from the environment Windows and the terminal set.
    pub(super) fn depth() -> Depth {
        let true_color = std::env::var("COLORTERM").is_ok_and(|value| {
            let value = value.to_ascii_lowercase();
            value.contains("truecolor") || value.contains("24bit")
        });
        if true_color { Depth::True } else { Depth::X256 }
    }
}

#[cfg(unix)]
#[expect(
    unsafe_code,
    reason = "the terminal window size is an ioctl with no safe wrapper without extra crates"
)]
mod sys {
    use std::ffi::{c_int, c_ulong};

    use super::Depth;

    /// `struct winsize` from `<sys/ioctl.h>`.
    #[repr(C)]
    struct Winsize {
        rows: u16,
        cols: u16,
        xpixel: u16,
        ypixel: u16,
    }

    #[cfg(target_os = "linux")]
    const TIOCGWINSZ: c_ulong = 0x5413;
    #[cfg(not(target_os = "linux"))]
    const TIOCGWINSZ: c_ulong = 0x4008_7468;

    unsafe extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }

    /// True on every Unix terminal: escape sequences are part of the interface.
    pub(super) fn vt() -> bool {
        true
    }

    /// Reads the column and row count of the terminal on standard output.
    pub(super) fn size() -> Option<(usize, usize)> {
        let mut size = Winsize {
            rows: 0,
            cols: 0,
            xpixel: 0,
            ypixel: 0,
        };
        let read = unsafe { ioctl(1, TIOCGWINSZ, &raw mut size) };
        (read == 0 && size.cols > 0).then(|| (usize::from(size.cols), usize::from(size.rows)))
    }

    /// Decides whether the locale can carry box drawing and arrows.
    pub(super) fn utf8_output() -> bool {
        ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .filter_map(std::env::var_os)
            .find(|value| !value.is_empty())
            .is_some_and(|value| {
                let value = value.to_string_lossy().to_ascii_lowercase();
                value.contains("utf-8") || value.contains("utf8")
            })
    }

    /// Unix keeps the code page of the terminal emulator.
    pub(super) fn restore() {}

    /// Picks a colour depth from the environment.
    pub(super) fn depth() -> Depth {
        let term = std::env::var("TERM").unwrap_or_default();
        if term == "dumb" {
            return Depth::None;
        }
        let true_color = std::env::var("COLORTERM").is_ok_and(|value| {
            let value = value.to_ascii_lowercase();
            value.contains("truecolor") || value.contains("24bit")
        });
        if true_color {
            Depth::True
        } else if term.contains("256color") || term.contains("256") {
            Depth::X256
        } else {
            Depth::Basic
        }
    }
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
