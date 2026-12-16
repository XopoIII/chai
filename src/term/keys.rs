//! One key at a time, for the interactive menu.
//!
//! The terminal is switched to a mode where a key arrives without Enter and the
//! guard restores the previous mode on drop. A failed switch is reported, never
//! forced: the menu then falls back to typing a number.

use std::io::{self, IsTerminal};

/// A key the menu reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Delete,
    Enter,
    Escape,
    Backspace,
    Char(char),
    CtrlC,
    Unknown,
}

/// The terminal, switched to one-key-at-a-time input.
#[derive(Debug)]
pub(crate) struct Raw {
    #[cfg(windows)]
    handle: isize,
    #[cfg(windows)]
    original: u32,
    #[cfg(unix)]
    saved: String,
}

#[cfg(windows)]
static ORIGINAL_MODE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl Raw {
    /// Switches the terminal to raw input, or reports that it cannot.
    pub(crate) fn new() -> Option<Raw> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return None;
        }
        #[cfg(windows)]
        {
            use std::sync::atomic::Ordering;

            let handle = super::sys::input()?;
            let original = super::sys::input_mode(handle)?;
            if !super::sys::set_input_mode(handle, super::sys::raw_input(original)) {
                return None;
            }
            ORIGINAL_MODE.store(original, Ordering::Relaxed);
            Some(Raw { handle, original })
        }
        #[cfg(unix)]
        {
            use std::process::{Command, Stdio};

            // `stty` is part of every Unix userland and knows the terminal's
            // own layout, which differs between Linux and macOS; asking it for
            // the state string avoids duplicating `struct termios`.
            let saved = Command::new("stty")
                .arg("-g")
                .stdin(Stdio::inherit())
                .output()
                .ok()?;
            if !saved.status.success() {
                return None;
            }
            let state = String::from_utf8(saved.stdout).ok()?.trim().to_owned();
            if state.is_empty() {
                return None;
            }
            // `raw` also clears `opost`, which would turn every newline into a
            // bare line feed and leave the cursor in the wrong column. The
            // screens are drawn with `println!`, so output post-processing and
            // the newline-to-CR-LF mapping have to stay on.
            let applied = Command::new("stty")
                .args(["raw", "-echo", "opost", "onlcr"])
                .stdin(Stdio::inherit())
                .status()
                .ok()?;
            if !applied.success() {
                return None;
            }
            Some(Raw { saved: state })
        }
        #[cfg(not(any(windows, unix)))]
        {
            None
        }
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use std::sync::atomic::Ordering;

            let _ = super::sys::set_input_mode(self.handle, self.original);
            ORIGINAL_MODE.store(0, Ordering::Relaxed);
        }
        #[cfg(unix)]
        {
            let _ = std::process::Command::new("stty").arg(&self.saved).status();
        }
    }
}

/// Puts the terminal back after a panic, before the default hook prints.
pub(crate) fn emergency() {
    #[cfg(windows)]
    {
        use std::sync::atomic::Ordering;

        let mode = ORIGINAL_MODE.swap(0, Ordering::Relaxed);
        if mode != 0
            && let Some(handle) = super::sys::input()
        {
            let _ = super::sys::set_input_mode(handle, mode);
        }
    }
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("stty").arg("sane").status();
    }
}

/// Where key bytes come from. The terminal is the real source; a test drives
/// the same parser with a fixed sequence, including the "already queued" case
/// that a buffered stdin broke.
trait Source {
    fn byte(&mut self) -> Option<u8>;
    fn wait(&mut self, millis: u16) -> bool;
}

/// The real terminal.
struct Terminal;

impl Source for Terminal {
    fn byte(&mut self) -> Option<u8> {
        byte()
    }

    fn wait(&mut self, millis: u16) -> bool {
        wait(millis)
    }
}

/// Waits for one key and reports what it was.
pub(crate) fn read() -> Key {
    decode(&mut Terminal)
}

/// Turns a byte stream into keys.
fn decode(source: &mut impl Source) -> Key {
    let Some(first) = source.byte() else {
        return Key::CtrlC;
    };
    if first == 0x1b {
        escape(source)
    } else {
        plain(first)
    }
}

/// Maps one byte that is not the start of an escape sequence.
fn plain(byte: u8) -> Key {
    match byte {
        0x03 => Key::CtrlC,
        b'\r' | b'\n' => Key::Enter,
        0x7f | 0x08 => Key::Backspace,
        0x20..=0x7e => Key::Char(char::from(byte)),
        _ => Key::Unknown,
    }
}

/// Reads one byte, or nothing when stdin is gone.
///
/// `std::io::stdin()` reads ahead: one call can swallow the whole `ESC [ A`
/// sequence, after which the wait sees an empty console and a lone Escape
/// closes the menu. Reading the queue one byte at a time keeps it intact.
#[cfg(windows)]
fn byte() -> Option<u8> {
    let handle = super::sys::input()?;
    let mut value = 0u8;
    super::sys::read_input(handle, &mut value).then_some(value)
}

/// Reads one byte, or nothing when stdin is gone.
#[cfg(unix)]
#[expect(
    unsafe_code,
    reason = "an unbuffered read has no safe wrapper without extra crates"
)]
fn byte() -> Option<u8> {
    use std::ffi::c_int;

    unsafe extern "C" {
        #[link_name = "read"]
        fn sys_read(fd: c_int, buffer: *mut core::ffi::c_void, count: usize) -> isize;
    }

    let mut value = 0u8;
    loop {
        let read = unsafe { sys_read(0, (&raw mut value).cast(), 1) };
        if read == 1 {
            return Some(value);
        }
        if read < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return None;
    }
}

/// Reads one byte, or nothing when stdin is gone.
#[cfg(not(any(windows, unix)))]
fn byte() -> Option<u8> {
    None
}

/// Decides whether the escape was pressed alone or starts an arrow.
fn escape(source: &mut impl Source) -> Key {
    if !source.wait(50) {
        return Key::Escape;
    }
    let Some(second) = source.byte() else {
        return Key::Escape;
    };
    if second != b'[' && second != b'O' {
        return Key::Escape;
    }
    if !source.wait(100) {
        return Key::Escape;
    }
    match source.byte() {
        Some(b'A') => Key::Up,
        Some(b'B') => Key::Down,
        Some(b'C') => Key::Right,
        Some(b'D') => Key::Left,
        Some(b'H') => Key::Home,
        Some(b'F') => Key::End,
        Some(digit @ (b'1' | b'3' | b'4' | b'7' | b'8')) => {
            // `ESC [ n ~` ends with a tilde; consume the rest so it is not
            // read later as a separate key.
            let mut number = char::from(digit).to_string();
            for _ in 0..8 {
                if !source.wait(50) {
                    break;
                }
                let Some(next) = source.byte() else {
                    break;
                };
                if next == b'~' {
                    return match number.as_str() {
                        "1" | "7" => Key::Home,
                        "3" => Key::Delete,
                        "4" | "8" => Key::End,
                        _ => Key::Unknown,
                    };
                }
                number.push(char::from(next));
            }
            Key::Unknown
        }
        _ => Key::Unknown,
    }
}

/// True when stdin has a byte within `millis`.
#[cfg(windows)]
fn wait(millis: u16) -> bool {
    super::sys::input().is_some_and(|handle| super::sys::wait_input(handle, u32::from(millis)))
}

/// True when stdin has a byte within `millis`.
#[cfg(unix)]
#[expect(
    unsafe_code,
    reason = "poll has no safe wrapper without extra crates, and it is the only portable wait"
)]
fn wait(millis: u16) -> bool {
    use std::ffi::{c_int, c_short};

    #[cfg(target_os = "linux")]
    type Nfds = std::ffi::c_ulong;
    #[cfg(not(target_os = "linux"))]
    type Nfds = std::ffi::c_uint;

    /// `struct pollfd` from `<poll.h>`.
    #[repr(C)]
    struct PollFd {
        fd: c_int,
        events: c_short,
        revents: c_short,
    }

    const POLLIN: c_short = 0x0001;

    unsafe extern "C" {
        fn poll(fds: *mut PollFd, count: Nfds, timeout: c_int) -> c_int;
    }

    let mut entry = PollFd {
        fd: 0,
        events: POLLIN,
        revents: 0,
    };
    unsafe { poll(&raw mut entry, 1, c_int::from(millis)) > 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_bytes_map_to_keys() {
        assert_eq!(plain(0x03), Key::CtrlC);
        assert_eq!(plain(b'\r'), Key::Enter);
        assert_eq!(plain(b'q'), Key::Char('q'));
        assert_eq!(plain(0x7f), Key::Backspace);
        assert_eq!(plain(0x80), Key::Unknown);
    }

    /// A source over a fixed byte sequence, for the escape decoder.
    struct Bytes(std::collections::VecDeque<u8>);

    impl Bytes {
        fn new(bytes: &[u8]) -> Bytes {
            Bytes(bytes.iter().copied().collect())
        }
    }

    impl Source for Bytes {
        fn byte(&mut self) -> Option<u8> {
            self.0.pop_front()
        }

        fn wait(&mut self, _millis: u16) -> bool {
            !self.0.is_empty()
        }
    }

    #[test]
    fn escape_sequences_decode_editing_keys() {
        let mut cases = [
            (&b"\x1b[A"[..], Key::Up),
            (&b"\x1b[B"[..], Key::Down),
            (&b"\x1b[C"[..], Key::Right),
            (&b"\x1b[D"[..], Key::Left),
            (&b"\x1b[H"[..], Key::Home),
            (&b"\x1b[F"[..], Key::End),
            (&b"\x1b[1~"[..], Key::Home),
            (&b"\x1b[3~"[..], Key::Delete),
            (&b"\x1b[4~"[..], Key::End),
            (&b"\x1b[7~"[..], Key::Home),
            (&b"\x1b[8~"[..], Key::End),
        ];
        for (bytes, expected) in &mut cases {
            let mut source = Bytes::new(bytes);
            assert_eq!(decode(&mut source), *expected, "bytes {bytes:?}");
            assert!(source.byte().is_none(), "bytes {bytes:?} left input behind");
        }
        let mut lone = Bytes::new(b"\x1b");
        assert_eq!(decode(&mut lone), Key::Escape);
    }
}
