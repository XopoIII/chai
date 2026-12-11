//! The single visual language: colour roles and the glyphs every screen uses.
//!
//! The palette comes from the documentation site, so the terminal and the docs
//! page read as one product. A role says what a piece of text means; the theme
//! turns it into a colour for the terminal that is actually attached.

use std::env;

use crate::term::{Cap, Depth};

/// What a piece of text is for, not what colour it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// Normal text.
    Text,
    /// Emphasised text, such as a label.
    Strong,
    /// The product accent: chipai amber.
    Accent,
    /// Something that works.
    Ok,
    /// Something that needs attention.
    Warn,
    /// Something that failed.
    Err,
    /// Secondary text: descriptions, hints, timestamps. Readable, never dim.
    Muted,
    /// Decoration only: rules, borders, the version. Quiet on purpose.
    Faint,
}

/// One colour written for three terminals.
#[derive(Debug, Clone, Copy)]
struct Tone {
    /// 24-bit colour.
    rgb: (u8, u8, u8),
    /// Index in the 256-colour palette.
    index: u8,
    /// Foreground code of the sixteen-colour palette.
    basic: u8,
}

const ACCENT_DARK: Tone = Tone {
    rgb: (224, 161, 90),
    index: 180,
    basic: 33,
};
const ACCENT_LIGHT: Tone = Tone {
    rgb: (164, 90, 26),
    index: 130,
    basic: 33,
};
const OK_DARK: Tone = Tone {
    rgb: (135, 215, 135),
    index: 114,
    basic: 32,
};
const OK_LIGHT: Tone = Tone {
    rgb: (46, 125, 50),
    index: 28,
    basic: 32,
};
const WARN: Tone = Tone {
    rgb: (255, 175, 0),
    index: 214,
    basic: 33,
};
const ERR: Tone = Tone {
    rgb: (255, 95, 95),
    index: 203,
    basic: 31,
};
const MUTED_DARK: Tone = Tone {
    rgb: (176, 176, 176),
    index: 250,
    basic: 37,
};
const MUTED_LIGHT: Tone = Tone {
    rgb: (88, 88, 88),
    index: 240,
    basic: 30,
};
const FAINT_DARK: Tone = Tone {
    rgb: (110, 110, 110),
    index: 243,
    basic: 90,
};
const FAINT_LIGHT: Tone = Tone {
    rgb: (140, 140, 140),
    index: 245,
    basic: 90,
};

/// The glyphs of one capability level.
#[derive(Debug)]
pub(crate) struct Glyphs {
    /// A step that works.
    pub(crate) ok: &'static str,
    /// A step that needs attention.
    pub(crate) warn: &'static str,
    /// A step that failed.
    pub(crate) err: &'static str,
    /// A neutral note.
    pub(crate) info: &'static str,
    /// The pointer in front of the next action.
    pub(crate) arrow: &'static str,
    /// The mark in front of the selected menu line.
    pub(crate) pointer: &'static str,
    /// Horizontal rule.
    pub(crate) rule: char,
    /// Top left, top right, bottom left, bottom right, horizontal, vertical.
    pub(crate) boxed: [char; 6],
    /// Cut marker for a long value.
    pub(crate) ellipsis: &'static str,
    /// Animation frames for a long check.
    pub(crate) spinner: &'static [&'static str],
}

const UNICODE: Glyphs = Glyphs {
    ok: "\u{2713}",
    warn: "!",
    err: "\u{2717}",
    info: "\u{b7}",
    arrow: "\u{2192}",
    pointer: "\u{25b8}",
    rule: '\u{2500}',
    boxed: [
        '\u{256d}', '\u{256e}', '\u{2570}', '\u{256f}', '\u{2500}', '\u{2502}',
    ],
    ellipsis: "\u{2026}",
    spinner: &[
        "\u{280b}", "\u{2819}", "\u{2839}", "\u{2838}", "\u{283c}", "\u{2834}", "\u{2826}",
        "\u{2827}", "\u{2807}", "\u{280f}",
    ],
};

const ASCII: Glyphs = Glyphs {
    ok: "[ ok ]",
    warn: "[warn]",
    err: "[fail]",
    info: "[info]",
    arrow: "->",
    pointer: ">",
    rule: '-',
    boxed: ['+', '+', '+', '+', '-', '|'],
    ellipsis: "...",
    spinner: &["|", "/", "-", "\\"],
};

/// Colour and glyphs resolved for the attached terminal.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Theme {
    depth: Depth,
    light: bool,
}

impl Theme {
    /// Builds the theme the terminal can actually render.
    pub(crate) fn new(cap: &Cap) -> Theme {
        Theme {
            depth: cap.color,
            light: light_background(),
        }
    }

    /// The glyphs for this capability level.
    pub(crate) fn glyphs(unicode: bool) -> &'static Glyphs {
        if unicode { &UNICODE } else { &ASCII }
    }

    /// Paints `text` in `role`, with no escape codes when colour is off.
    pub(crate) fn paint(self, role: Role, bold: bool, text: &str) -> String {
        if self.depth == Depth::None {
            return text.to_owned();
        }
        format!("\x1b[{}m{text}\x1b[0m", self.codes(role, bold))
    }

    /// Paints `text` as the selected line of a list: an amber bar.
    pub(crate) fn selected(self, text: &str) -> String {
        if self.depth == Depth::None {
            return text.to_owned();
        }
        let accent = if self.light {
            ACCENT_LIGHT
        } else {
            ACCENT_DARK
        };
        match self.depth {
            Depth::True => format!(
                "\x1b[48;2;{};{};{}m\x1b[38;2;32;22;12m\x1b[1m{text}\x1b[0m",
                accent.rgb.0, accent.rgb.1, accent.rgb.2
            ),
            Depth::X256 => {
                format!(
                    "\x1b[48;5;{}m\x1b[38;5;232m\x1b[1m{text}\x1b[0m",
                    accent.index
                )
            }
            _ => format!("\x1b[7m\x1b[1m{text}\x1b[0m"),
        }
    }

    /// The SGR parameters for a role.
    fn codes(self, role: Role, bold: bool) -> String {
        let mut parts: Vec<String> = Vec::new();
        if bold || role == Role::Strong {
            parts.push("1".to_owned());
        }
        match role {
            Role::Text | Role::Strong => {}
            _ => parts.push(self.tone_params(tone_role(role, self.light))),
        }
        if parts.is_empty() {
            "0".to_owned()
        } else {
            parts.join(";")
        }
    }

    /// The foreground parameters of one tone.
    fn tone_params(self, tone: Tone) -> String {
        match self.depth {
            Depth::True => format!("38;2;{};{};{}", tone.rgb.0, tone.rgb.1, tone.rgb.2),
            Depth::X256 => format!("38;5;{}", tone.index),
            Depth::Basic => tone.basic.to_string(),
            Depth::None => String::new(),
        }
    }
}

/// Maps a role to its tone.
fn tone_role(role: Role, light: bool) -> Tone {
    match role {
        Role::Accent => {
            if light {
                ACCENT_LIGHT
            } else {
                ACCENT_DARK
            }
        }
        Role::Ok => {
            if light {
                OK_LIGHT
            } else {
                OK_DARK
            }
        }
        Role::Warn => WARN,
        Role::Err => ERR,
        Role::Faint => {
            if light {
                FAINT_LIGHT
            } else {
                FAINT_DARK
            }
        }
        _ => {
            if light {
                MUTED_LIGHT
            } else {
                MUTED_DARK
            }
        }
    }
}

/// True when the terminal background looks light, so the amber darkens.
fn light_background() -> bool {
    match env::var("CHIPAI_THEME") {
        Ok(value) if value.eq_ignore_ascii_case("light") => return true,
        Ok(value) if value.eq_ignore_ascii_case("dark") => return false,
        _ => {}
    }
    // The most portable hint: xterm sets `COLORFGBG=fg;bg`, and a background
    // above seven is a light one.
    env::var("COLORFGBG")
        .ok()
        .and_then(|value| value.rsplit(';').next()?.parse::<u8>().ok())
        .is_some_and(|background| background >= 7)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(depth: Depth) -> Cap {
        Cap {
            vt: true,
            color: depth,
            unicode: true,
            columns: 100,
            rows: 40,
        }
    }

    #[test]
    fn a_plain_terminal_gets_no_escape_codes() {
        let theme = Theme::new(&cap(Depth::None));
        assert_eq!(theme.paint(Role::Ok, false, "done"), "done");
        assert_eq!(theme.paint(Role::Accent, true, "chipai"), "chipai");
    }

    #[test]
    fn a_256_colour_terminal_gets_the_amber_index() {
        let theme = Theme {
            depth: Depth::X256,
            light: false,
        };
        assert_eq!(
            theme.paint(Role::Accent, true, "chipai"),
            "\x1b[1;38;5;180mchipai\x1b[0m"
        );
    }

    #[test]
    fn glyph_sets_match_their_capability() {
        assert_eq!(Theme::glyphs(false).ok, "[ ok ]");
        assert_eq!(Theme::glyphs(true).ok, "\u{2713}");
        assert_eq!(Theme::glyphs(false).rule, '-');
        assert_eq!(Theme::glyphs(true).rule, '\u{2500}');
    }

    #[test]
    fn secondary_text_is_readable_without_dim() {
        let theme = Theme {
            depth: Depth::X256,
            light: false,
        };
        assert_eq!(
            theme.paint(Role::Muted, false, "x"),
            "\x1b[38;5;250mx\x1b[0m"
        );
        assert_eq!(theme.codes(Role::Muted, false), "38;5;250");
        assert_eq!(
            theme.paint(Role::Faint, false, "x"),
            "\x1b[38;5;243mx\x1b[0m"
        );
    }

    #[test]
    fn the_selected_bar_uses_the_amber_background() {
        let theme = Theme {
            depth: Depth::X256,
            light: false,
        };
        assert_eq!(
            theme.selected("x"),
            "\x1b[48;5;180m\x1b[38;5;232m\x1b[1mx\x1b[0m"
        );
    }
}
