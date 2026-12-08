//! `chai revert`: restore everything recorded in the journal.

use std::process::ExitCode;

use crate::journal;
use crate::ui::Style;

/// Restores recorded files and clears the journal.
pub(crate) fn run(style: &Style) -> ExitCode {
    style.banner("revert changes");
    match journal::restore_all() {
        Ok(restored) if restored.is_empty() => {
            style.ok("journal", "nothing to revert: no changes recorded");
            ExitCode::SUCCESS
        }
        Ok(restored) => {
            for path in restored {
                style.ok("restored", &path);
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            style.err("revert", &error.to_string());
            ExitCode::from(1)
        }
    }
}
