//! Minimal POSIX signal handling for clean cleanup on Ctrl-C.

#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(unix)]
static STOP: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn on_signal(_signal: i32) {
    STOP.store(true, Ordering::SeqCst);
}

/// Installs handlers for SIGINT and SIGTERM.
#[cfg(unix)]
#[expect(unsafe_code, reason = "POSIX signal() requires an FFI call")]
pub(crate) fn install() {
    unsafe extern "C" {
        fn signal(signum: i32, handler: usize) -> usize;
    }
    unsafe {
        signal(2, on_signal as *const () as usize);
        signal(15, on_signal as *const () as usize);
    }
}

/// Returns true when a termination signal has been received.
#[cfg(unix)]
pub(crate) fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}

/// Signals are not handled on this platform yet.
#[cfg(not(unix))]
pub(crate) fn install() {}

/// Signals are not handled on this platform yet.
#[cfg(not(unix))]
pub(crate) fn stopped() -> bool {
    false
}
