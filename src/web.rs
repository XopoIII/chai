//! Browser domains and the scoped DNS rules that reach them.
//!
//! macOS uses `/etc/resolver`, Windows NRPT, and Linux the split DNS of
//! systemd-resolved. Everything written is journaled so it can be reverted.

/// One browser surface and the host used to validate a relay for it.
#[derive(Debug)]
pub(crate) struct Group {
    pub(crate) name: &'static str,
    pub(crate) anchor: &'static str,
    pub(crate) domains: &'static [&'static str],
    /// A web page must load over the relay (status below 400) to be routed;
    /// API anchors answer 404 for `/` and still count as reachable.
    pub(crate) strict: bool,
}

/// Gemini, AI Studio and related Google surfaces.
const GEMINI: &[&str] = &[
    "gemini.google.com",
    "gemini.google",
    "bard.google.com",
    "generativeai.google",
    "aistudio.google.com",
    "ai.studio",
    "ai.google.dev",
    "makersuite.google.com",
    "generativelanguage.googleapis.com",
    "alkalicore-pa.clients6.google.com",
    "alkalimakersuite-pa.clients6.google.com",
    "webchannel-alkalimakersuite-pa.clients6.google.com",
    "alkalimakersuite-pa.googleapis.com",
    "alkalimakersuiteapplets.pa.googleapis.com",
    "notebooklm-pa.googleapis.com",
    "notebooklm.googleapis.com",
    "notebooklm.google",
    "notebooklm.google.com",
    "jules.google",
    "jules.google.com",
    "aisandbox-pa.googleapis.com",
    "deepmind.google",
    "deepmind.com",
    "gemini.gstatic.com",
    "cloudcode-pa.googleapis.com",
    "aiplatform.googleapis.com",
    "s-aiplatform.googleapis.com",
];

/// Antigravity CLI endpoints. Routing them through DNS as well means `agy`
/// keeps working even in a shell that does not export the proxy variables.
const ANTIGRAVITY: &[&str] = &["daily-cloudcode-pa.googleapis.com", "aicode.googleapis.com"];

/// `ChatGPT` web surfaces.
const CHATGPT: &[&str] = &[
    "chatgpt.com",
    "chat.openai.com",
    "openai.com",
    "auth.openai.com",
    "auth0.openai.com",
    "api.openai.com",
];

/// Claude web surfaces.
const CLAUDE: &[&str] = &[
    "claude.ai",
    "claude.com",
    "anthropic.com",
    "api.anthropic.com",
    "console.anthropic.com",
];

/// Google sign-in and cookie rotation. Gemini ties the session to this region.
const ACCOUNTS: &[&str] = &["accounts.google.com"];

/// GitHub Copilot web chat. GitHub answers `403 forbidden: access denied` on
/// this API from a blocked region; the relay gets a normal response instead.
const COPILOT: &[&str] = &["api.individual.githubcopilot.com"];

/// Browser groups, in the order they are reported.
pub(crate) const GROUPS: &[Group] = &[
    Group {
        name: "Gemini",
        anchor: "gemini.google.com",
        domains: GEMINI,
        strict: true,
    },
    Group {
        name: "Antigravity",
        anchor: "daily-cloudcode-pa.googleapis.com",
        domains: ANTIGRAVITY,
        strict: false,
    },
    Group {
        name: "Accounts",
        anchor: "accounts.google.com",
        domains: ACCOUNTS,
        strict: false,
    },
    Group {
        name: "ChatGPT",
        anchor: "chatgpt.com",
        domains: CHATGPT,
        strict: true,
    },
    Group {
        name: "Claude",
        anchor: "claude.ai",
        domains: CLAUDE,
        // Cloudflare answers 403 with a JS challenge for the relay address.
        // A browser solves it; a direct connection is a hard region block.
        strict: false,
    },
    Group {
        name: "Copilot",
        anchor: "api.individual.githubcopilot.com",
        domains: COPILOT,
        // The API answers 404 for `/` and 400 without a token; only a real
        // session gets data. Reachability, not status, decides the route.
        strict: false,
    },
];

/// Browser rules are implemented for macOS (resolver files), Windows (NRPT)
/// and Linux (systemd-resolved).
pub(crate) fn supported() -> bool {
    cfg!(any(target_os = "macos", windows, target_os = "linux"))
}

/// Browser groups whose names Google checks for a region or a captcha.
pub(crate) fn google_group(name: &str) -> bool {
    matches!(name, "Gemini" | "Antigravity" | "Accounts")
}

pub(crate) use crate::resolver::{
    applied_count, apply, apply_lenient, clear_state, flush_cache, has_state, is_root, registered,
    revert,
};
