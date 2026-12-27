//! Console language selection and Russian translations.
//!
//! English is the default. The console follows the system locale when it is
//! Russian: `GetUserDefaultLocaleName` and the UI language on Windows, and
//! `LC_ALL`/`LC_MESSAGES`/`LANG`/`LANGUAGE` on Unix. `CHAI_LANG=ru` or
//! `CHAI_LANG=en` overrides the detection.
//!
//! Translations are applied when text is drawn by the UI layer, so internal
//! values, JSON output and log keys stay canonical English.

use std::sync::atomic::{AtomicU8, Ordering};

mod ru;

/// Language of the interactive console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    En,
    Ru,
}

/// Zero means not detected yet; one is English, two is Russian.
static LANGUAGE: AtomicU8 = AtomicU8::new(0);

/// The language selected for this process.
pub(crate) fn language() -> Language {
    match LANGUAGE.load(Ordering::Relaxed) {
        1 => Language::En,
        2 => Language::Ru,
        _ => {
            let detected = detect();
            LANGUAGE.store(
                match detected {
                    Language::En => 1,
                    Language::Ru => 2,
                },
                Ordering::Relaxed,
            );
            detected
        }
    }
}

/// Pins the process language in tests so rendered output does not depend on
/// the locale of the machine running `cargo test`.
#[cfg(test)]
pub(crate) fn set_language_for_tests(language: Language) {
    LANGUAGE.store(
        match language {
            Language::En => 1,
            Language::Ru => 2,
        },
        Ordering::Relaxed,
    );
}

/// Detects the language from `CHAI_LANG`, then from the system locale.
pub(crate) fn detect() -> Language {
    if let Some(value) = std::env::var_os("CHAI_LANG")
        && let Some(language) = parse_choice(&value.to_string_lossy())
    {
        return language;
    }
    if system_is_russian() {
        Language::Ru
    } else {
        Language::En
    }
}

/// Parses an explicit language choice: `ru`, `ru-RU`, `en`, `en_US`.
fn parse_choice(value: &str) -> Option<Language> {
    let lower = value.trim().to_ascii_lowercase();
    if lower.starts_with("ru") {
        Some(Language::Ru)
    } else if lower.starts_with("en") {
        Some(Language::En)
    } else {
        None
    }
}

#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "the Windows UI language and user locale have no safe std wrapper"
)]
fn system_is_russian() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
        fn GetUserDefaultLocaleName(locale_name: *mut u16, locale_name_length: i32) -> i32;
    }
    // LANGID primary language 0x19 is Russian.
    let primary = unsafe { GetUserDefaultUILanguage() } & 0x03ff;
    if primary == 0x19 {
        return true;
    }
    let mut buffer = [0u16; 85];
    let length = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), 85) };
    if length <= 1 {
        return false;
    }
    let end = usize::try_from(length)
        .ok()
        .map_or(0, |len| len.saturating_sub(1))
        .min(buffer.len());
    let locale = String::from_utf16_lossy(&buffer[..end]);
    locale_is_russian(&locale)
}

#[cfg(not(windows))]
fn system_is_russian() -> bool {
    ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|value| !value.is_empty())
        .is_some_and(|value| locale_is_russian(&value.to_string_lossy()))
}

/// True for `ru`, `ru_RU.UTF-8`, `ru-RU` and `ru:en` style locale values.
fn locale_is_russian(value: &str) -> bool {
    let first = value.split(':').next().unwrap_or_default();
    let code = first.split(['.', '@', '_', '-']).next().unwrap_or_default();
    code.eq_ignore_ascii_case("ru")
}

/// Formats an age in seconds the way the screens show it.
pub(crate) fn age(seconds: u64) -> String {
    if language() == Language::Ru {
        return ru::age(seconds);
    }
    if seconds < 90 {
        format!("{seconds} s")
    } else if seconds < 5_400 {
        format!("{} min", seconds / 60)
    } else {
        format!("{} h", seconds / 3_600)
    }
}

/// `1 domain` or `4 domains`: the noun agrees with the count it follows.
pub(crate) fn domains(count: usize) -> String {
    if language() == Language::Ru {
        return ru::domains(count);
    }
    if count == 1 {
        "1 domain".to_owned()
    } else {
        format!("{count} domains")
    }
}

/// Translates one rendered string for the current language.
///
/// Returns `None` in English or when the catalog has no match, so callers keep
/// the original English text untouched.
pub(crate) fn translate(text: &str) -> Option<String> {
    if language() != Language::Ru {
        return None;
    }
    ru::translate(text)
}

/// Translates a string for the current language, keeping the original on a miss.
pub(crate) fn tr(text: &str) -> String {
    translate(text).unwrap_or_else(|| text.to_owned())
}

/// Translates a string for an explicit language; used by tests.
#[cfg(test)]
pub(crate) fn translate_for(language: Language, text: &str) -> String {
    if language == Language::Ru
        && let Some(translated) = ru::translate(text)
    {
        return translated;
    }
    text.to_owned()
}

/// The Russian help screen, with the version substituted for `{}`.
pub(crate) fn help(version: &str) -> String {
    ru::help().replace("{}", version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_choices_and_locales_are_recognized() {
        assert_eq!(parse_choice("ru"), Some(Language::Ru));
        assert_eq!(parse_choice("ru-RU"), Some(Language::Ru));
        assert_eq!(parse_choice("en_US.UTF-8"), Some(Language::En));
        assert_eq!(parse_choice("de"), None);
        assert!(locale_is_russian("ru_RU.UTF-8"));
        assert!(locale_is_russian("ru-RU"));
        assert!(locale_is_russian("ru:en"));
        assert!(!locale_is_russian("en_US.UTF-8"));
        assert!(!locale_is_russian("C.UTF-8"));
    }

    #[test]
    fn english_helpers_stay_english() {
        set_language_for_tests(Language::En);
        assert_eq!(age(30), "30 s");
        assert_eq!(domains(1), "1 domain");
        assert_eq!(domains(4), "4 domains");
        assert_eq!(
            translate_for(Language::En, "not listening"),
            "not listening"
        );
    }

    #[test]
    fn unknown_text_stays_english() {
        assert_eq!(
            translate_for(Language::Ru, "nothing matches this line"),
            "nothing matches this line"
        );
    }
}
