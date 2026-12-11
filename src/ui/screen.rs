//! The interactive menu screen: alternate buffer, hidden cursor, raw keys.
//!
//! Nothing else in chipai uses the alternate screen. Reports stream to the normal
//! screen so scrollback, pipes and a support file keep working; the menu is the
//! one place where a modal screen is the point.

use std::io::{self, IsTerminal, Write as _};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::term::keys::{self, Key, Raw};

/// True while a screen owns the terminal, for the panic hook.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Escape sequences the hook uses to put the shell back.
const RESTORE: &str = "\x1b[?25h\x1b[?1049l";

/// A full-screen menu session. Dropping it restores the shell.
#[derive(Debug)]
pub(crate) struct Screen {
    _raw: Raw,
}

impl Screen {
    /// Takes over the terminal, or reports that it cannot.
    pub(crate) fn open() -> Option<Screen> {
        if !io::stdout().is_terminal() || !io::stdin().is_terminal() {
            return None;
        }
        install_hook();
        let raw = Raw::new()?;
        ACTIVE.store(true, Ordering::Relaxed);
        print!("\x1b[?1049h\x1b[?25l\x1b[2J\x1b[H");
        let _ = io::stdout().flush();
        Some(Screen { _raw: raw })
    }

    /// Clears the screen and puts the cursor in the top left corner.
    pub(crate) fn clear() {
        print!("\x1b[H\x1b[2J");
        let _ = io::stdout().flush();
    }

    /// Waits for one key.
    pub(crate) fn key() -> Key {
        let _ = io::stdout().flush();
        keys::read()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Relaxed);
        print!("{RESTORE}");
        let _ = io::stdout().flush();
    }
}

/// Restores the terminal when a panic would otherwise leave it in the menu.
fn install_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if ACTIVE.swap(false, Ordering::Relaxed) {
                print!("{RESTORE}");
                let _ = io::stdout().flush();
                keys::emergency();
            }
            previous(info);
        }));
    });
}
