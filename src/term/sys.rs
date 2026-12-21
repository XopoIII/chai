//! Platform calls behind the capability check.
//!
//! One module per platform; the rest of `term` calls the re-exported names.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "the Win32 console code page and size have no safe wrapper without extra crates"
)]
mod windows {
    use std::sync::atomic::{AtomicU32, Ordering};

    use crate::term::Depth;

    /// The output handle of the standard output stream.
    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;
    /// The output handle of the standard error stream.
    const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4;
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
    pub(crate) fn vt() -> bool {
        let stdout = enable_vt(STD_OUTPUT_HANDLE);
        let _ = enable_vt(STD_ERROR_HANDLE);
        stdout
    }

    /// Enables virtual terminal processing on one standard output handle.
    fn enable_vt(handle_id: u32) -> bool {
        unsafe {
            let handle = GetStdHandle(handle_id);
            let mut mode: u32 = 0;
            if GetConsoleMode(handle, &raw mut mode) == 0 {
                return false;
            }
            SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
        }
    }

    /// Reports the visible column and row count of the console.
    pub(crate) fn size() -> Option<(usize, usize)> {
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
    pub(crate) fn input() -> Option<isize> {
        let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        (handle != 0 && handle != -1).then_some(handle)
    }

    /// Reads the current input mode of the console.
    pub(crate) fn input_mode(handle: isize) -> Option<u32> {
        let mut mode: u32 = 0;
        (unsafe { GetConsoleMode(handle, &raw mut mode) } != 0).then_some(mode)
    }

    /// Writes an input mode and reports whether it took effect.
    pub(crate) fn set_input_mode(handle: isize, mode: u32) -> bool {
        unsafe { SetConsoleMode(handle, mode) != 0 }
    }

    /// True when the console has input within `milliseconds`.
    pub(crate) fn wait_input(handle: isize, milliseconds: u32) -> bool {
        unsafe { WaitForSingleObject(handle as *mut core::ffi::c_void, milliseconds) == 0 }
    }

    /// Reads exactly one byte from the console, blocking until one arrives.
    ///
    /// `std::io::stdin()` keeps a read-ahead buffer, which swallows the rest of
    /// an arrow key sequence; the wait then sees an empty console and a lone
    /// Escape closes the menu. One byte at a time keeps the queue honest.
    pub(crate) fn read_input(handle: isize, byte: &mut u8) -> bool {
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
    pub(crate) fn raw_input(mode: u32) -> u32 {
        (mode & !(ENABLE_PROCESSED_INPUT | ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT))
            | ENABLE_VIRTUAL_TERMINAL_INPUT
    }

    /// Switches the console to UTF-8 so box drawing renders as characters.
    pub(crate) fn utf8_output() -> bool {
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
    pub(crate) fn restore() {
        let previous = PREVIOUS_CP.swap(0, Ordering::Relaxed);
        if previous != 0 && previous != UTF8 {
            unsafe {
                let _ = SetConsoleOutputCP(previous);
            }
        }
    }

    /// Picks a colour depth from the environment Windows and the terminal set.
    pub(crate) fn depth() -> Depth {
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
mod unix {
    use std::ffi::{c_int, c_ulong};

    use crate::term::Depth;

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
    pub(crate) fn vt() -> bool {
        true
    }

    /// Reads the column and row count of the terminal on standard output.
    pub(crate) fn size() -> Option<(usize, usize)> {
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
    pub(crate) fn utf8_output() -> bool {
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
    pub(crate) fn restore() {}

    /// Picks a colour depth from the environment.
    pub(crate) fn depth() -> Depth {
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

#[cfg(windows)]
pub(super) use windows::*;

#[cfg(unix)]
pub(super) use unix::*;
