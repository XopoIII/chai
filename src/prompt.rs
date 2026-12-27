//! Yes/no prompts shared by install, uninstall and cleanup questions.

use std::io::{IsTerminal, Write};

use crate::ui::Style;

/// Asks a yes/no question with an explicit default; non-terminals take it.
pub(crate) fn confirm_default(question: &str, default_yes: bool) -> bool {
    if !std::io::stdin().is_terminal() {
        return default_yes;
    }
    let hint = if default_yes { "Y/n" } else { "y/N" };
    let question = crate::i18n::tr(question);
    print!("  {question} [{hint}] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).is_err() {
        return default_yes;
    }
    let answer = answer.trim().to_ascii_lowercase();
    if answer.is_empty() {
        return default_yes;
    }
    matches!(answer.as_str(), "y" | "yes")
}

/// Asks a yes/no question; `forced` answers yes without asking.
pub(crate) fn confirm(style: &Style, question: &str, forced: bool) -> bool {
    if forced {
        return true;
    }
    if !std::io::stdin().is_terminal() {
        style.warn("confirm", "not a terminal; pass --yes");
        return false;
    }
    let question = crate::i18n::tr(question);
    print!("  {question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}
