//! Long checks: one status line, redrawn in place.
//!
//! The animation lives on its own thread and is removed on drop, so a panic in
//! the work still leaves the terminal clean. Plain and piped output stays quiet.

use std::io::{self, Write as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::Style;
use super::text::Line;
use crate::theme::{Glyphs, Role, Theme};

/// How often the frame and the elapsed time change.
const FRAME: Duration = Duration::from_millis(90);

/// A single-line activity indicator for a long check.
pub(crate) struct Spinner {
    stop: Option<Arc<AtomicBool>>,
    handle: Option<JoinHandle<()>>,
}

impl Spinner {
    /// Starts the indicator when the terminal can redraw a line.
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
        let glyphs = style.glyphs();
        let theme = style.theme;
        let handle = thread::spawn(move || animate(&signal, &label, glyphs, theme));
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

/// Draws the spinner until the work is done, then erases the line.
fn animate(stop: &AtomicBool, label: &str, glyphs: &'static Glyphs, theme: Theme) {
    let start = Instant::now();
    let frames = glyphs.spinner;
    let mut index = 0;
    while !stop.load(Ordering::Relaxed) {
        let frame = frames[index % frames.len()];
        let mut line = Line::new();
        line.push("  ", Role::Text);
        line.push(frame, Role::Accent);
        line.push(" ", Role::Text);
        line.push(label, Role::Text);
        line.push(&format!("  {} s", start.elapsed().as_secs()), Role::Muted);
        print!("\r\x1b[2K{}", line.render(theme));
        let _ = io::stdout().flush();
        index = index.wrapping_add(1);
        thread::sleep(FRAME);
    }
    print!("\r\x1b[2K");
    let _ = io::stdout().flush();
}

/// Runs `work` behind an indicator and returns its value.
pub(crate) fn spin<T>(style: &Style, label: &str, work: impl FnOnce() -> T) -> T {
    let _spinner = Spinner::start(style, label);
    work()
}
