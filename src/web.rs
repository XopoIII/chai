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
    /// Smart DNS providers may serve this surface. They are Google-oriented:
    /// asked for GitHub or xAI they answer with the real address, which is
    /// exactly the region-blocked one. Those groups use configured relays only.
    pub(crate) smart: bool,
    /// Path used to verify the anchor. Normal groups use `/`; OAuth uses the
    /// userinfo endpoint so a relay that cannot carry the sign-in flow is not
    /// accepted for that group.
    pub(crate) probe_path: &'static str,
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
    "geminiweb-pa.clients6.google.com",
    "proactivebackend-pa.clients6.google.com",
    "alkalicore-pa.clients6.google.com",
    "alkalimakersuite-pa.clients6.google.com",
    "webchannel-alkalimakersuite-pa.clients6.google.com",
    "alkalimakersuite-pa.googleapis.com",
    "alkalimakersuiteapplets.pa.googleapis.com",
    "notebooklm-pa.googleapis.com",
    "notebooklm.googleapis.com",
    "notebooklm.google",
    "notebooklm.google.com",
    "notebook.google.com",
    "notebook.google",
    "jules.google",
    "jules.google.com",
    "aisandbox-pa.googleapis.com",
    "deepmind.google",
    "deepmind.com",
    "gemini.gstatic.com",
    "cloudcode-pa.googleapis.com",
    "aiplatform.googleapis.com",
    "assistant-aiplatform.googleapis.com",
    "s-aiplatform.googleapis.com",
    // Flow lives on its own host and keeps its session on a webchannel next
    // to the AI Studio backend. `labs.google` is the old entry point.
    "flow.google.com",
    "flow.google",
    "labs.google",
    "aisandbox-pa-webchannel.clients6.google.com",
    // Google Flow Music lives outside google.com and keeps media on its own
    // hosts; the producer surface belongs to the same service.
    "flowmusic.app",
    "www.flowmusic.app",
    "sb.flowmusic.app",
    "media.flowmusic.app",
    "flowmusic.google",
    "www.flowmusic.google",
    "producer.ai",
    "www.producer.ai",
];

/// Antigravity CLI endpoints. Routing them through DNS as well means `agy`
/// keeps working even in a shell that does not export the proxy variables.
const ANTIGRAVITY: &[&str] = &[
    "daily-cloudcode-pa.googleapis.com",
    "cloudcode-pa.googleapis.com",
    "antigravity-pa.googleapis.com",
    "autopush-cloudcode-pa.googleapis.com",
    "daily-cloudcode-pa.sandbox.googleapis.com",
    "autopush-cloudcode-pa.sandbox.googleapis.com",
    "aicode.googleapis.com",
    "play.googleapis.com",
    "businessaicode.googleapis.com",
    "agentaicode.googleapis.com",
    "autopush-aicode.sandbox.googleapis.com",
    "antigravity.google",
    "antigravity.google.com",
    // `/upgrade` opens the Google One AI plan page in the browser.
    "one.google.com",
];

/// Google OAuth and profile endpoints. They are prone to TLS drops from a
/// blocked network and are needed on the first sign-in.
const OAUTH: &[&str] = &["www.googleapis.com", "oauth2.googleapis.com"];

/// `ChatGPT` web surfaces.
const CHATGPT: &[&str] = &[
    "chatgpt.com",
    "chat.openai.com",
    "openai.com",
    // The Codex CLI installer and its packages live on this subdomain. The
    // proxy only pins the hosts the plan knows, so an apex match alone leaves
    // `codex update` on the direct path.
    "releases.openai.com",
    "auth.openai.com",
    "auth0.openai.com",
    "api.openai.com",
    "oaistatic.com",
    "oaiusercontent.com",
    "sora.com",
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
///
/// `api.githubcopilot.com` is the chat endpoint itself and is blocked on its
/// own, while the signed-in web app talks to `api.individual.githubcopilot.com`.
const COPILOT: &[&str] = &[
    // The IDE exchanges its GitHub token for a Copilot token here. From a
    // blocked region GitHub answers 403 "Copilot is not available in your
    // location", while the web chat token endpoint still works.
    "api.github.com",
    "api.githubcopilot.com",
    "api.individual.githubcopilot.com",
    "copilot-proxy.githubusercontent.com",
    "copilot.microsoft.com",
    "copilot.cloud.microsoft",
    "copilot.com",
    "sydney.bing.com",
    "edgeservices.bing.com",
    // The apex `githubcopilot.com` is omitted: GitHub serves a certificate
    // for `*.github.com` only, so the name cannot pass TLS validation.
];

/// xAI Grok. The site answers `403 This service is not available in your
/// region` from a blocked region; the relay gets the normal page.
const GROK: &[&str] = &[
    "grok.com",
    "cdn.grok.com",
    "assets.grok.com",
    "x.ai",
    "accounts.x.ai",
    "api.x.ai",
    "grok.x.ai",
    "console.x.ai",
    "docs.x.ai",
];

/// Browser groups, in the order they are reported.
pub(crate) const GROUPS: &[Group] = &[
    Group {
        name: "Gemini",
        anchor: "gemini.google.com",
        domains: GEMINI,
        strict: true,
        smart: true,
        probe_path: "/",
    },
    Group {
        name: "Antigravity",
        anchor: "daily-cloudcode-pa.googleapis.com",
        domains: ANTIGRAVITY,
        strict: false,
        smart: true,
        probe_path: "/",
    },
    Group {
        name: "OAuth",
        anchor: "www.googleapis.com",
        domains: OAUTH,
        strict: false,
        smart: true,
        probe_path: "/oauth2/v2/userinfo",
    },
    Group {
        name: "Accounts",
        anchor: "accounts.google.com",
        domains: ACCOUNTS,
        strict: false,
        smart: true,
        probe_path: "/",
    },
    Group {
        name: "ChatGPT",
        anchor: "chatgpt.com",
        domains: CHATGPT,
        strict: true,
        smart: true,
        probe_path: "/",
    },
    Group {
        name: "Claude",
        anchor: "claude.ai",
        domains: CLAUDE,
        // Cloudflare answers 403 with a JS challenge for the relay address.
        // A browser solves it; a direct connection is a hard region block.
        strict: false,
        smart: true,
        probe_path: "/",
    },
    Group {
        name: "Copilot",
        anchor: "api.githubcopilot.com",
        domains: COPILOT,
        // The API answers 404 for `/` and 400 without a token; only a real
        // session gets data. Reachability, not status, decides the route.
        strict: false,
        smart: false,
        probe_path: "/",
    },
    Group {
        name: "Grok",
        anchor: "grok.com",
        domains: GROK,
        strict: true,
        smart: false,
        probe_path: "/",
    },
];

/// Every name chai claims to protect: domains of relay-capable browser groups
/// and the CLI hosts. Copilot and Grok stay direct when no relay serves them,
/// so strict mode does not block them.
///
/// The strict mode keeps all of them in the DNS rule table, so a name that no
/// relay can serve is answered with no address instead of falling through to
/// the real resolver and exposing the direct network path.
pub(crate) fn protected_domains(
    config: &crate::config::Config,
) -> std::collections::BTreeSet<String> {
    let mut names = std::collections::BTreeSet::new();
    for group in GROUPS {
        if !group.smart {
            continue;
        }
        for domain in group.domains {
            names.insert((*domain).to_ascii_lowercase());
        }
    }
    for host in &config.hosts {
        let host = host.trim().to_ascii_lowercase();
        if !host.is_empty() {
            names.insert(host);
        }
    }
    names
}

/// Browser rules are implemented for macOS (resolver files), Windows (NRPT)
/// and Linux (systemd-resolved).
pub(crate) fn supported() -> bool {
    cfg!(any(target_os = "macos", windows, target_os = "linux"))
}

/// The group named on the command line, by name or by its anchor host.
///
/// `chai web --group gemini` writes the rules for one surface instead of all of
/// them, which is what a user with one broken page actually wants.
pub(crate) fn group(name: &str) -> Option<&'static Group> {
    GROUPS.iter().find(|group| {
        group.name.eq_ignore_ascii_case(name) || group.anchor.eq_ignore_ascii_case(name)
    })
}

/// Every group name, in the order the plan shows them.
pub(crate) fn group_names() -> Vec<&'static str> {
    GROUPS.iter().map(|group| group.name).collect()
}

/// Browser groups whose names Google checks for a region or a captcha.
pub(crate) fn google_group(name: &str) -> bool {
    matches!(name, "Gemini" | "Antigravity" | "Accounts")
}

pub(crate) use crate::resolver::{
    applied_count, apply, apply_lenient, clear_state, flush_cache, is_root, registered, revert,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chatgpt_routes_the_codex_release_host() {
        let group = GROUPS
            .iter()
            .find(|group| group.name == "ChatGPT")
            .expect("ChatGPT group");
        assert!(group.domains.contains(&"releases.openai.com"));
        assert!(group.domains.contains(&"chatgpt.com"));
    }

    #[test]
    fn copilot_routes_the_chat_endpoint_itself() {
        let group = GROUPS
            .iter()
            .find(|group| group.name == "Copilot")
            .expect("Copilot group");
        assert!(group.domains.contains(&"api.githubcopilot.com"));
        assert!(!group.domains.contains(&"githubcopilot.com"));
        assert!(group.domains.contains(&"api.github.com"));
        assert!(!group.smart);
    }

    #[test]
    fn grok_routes_the_site_and_its_bundle_host() {
        let group = GROUPS
            .iter()
            .find(|group| group.name == "Grok")
            .expect("Grok group");
        assert!(group.domains.contains(&"grok.com"));
        assert!(group.domains.contains(&"cdn.grok.com"));
        assert!(!group.smart);
    }

    #[test]
    fn cli_subagents_and_the_upgrade_page_are_routed() {
        let gemini = GROUPS
            .iter()
            .find(|group| group.name == "Gemini")
            .expect("Gemini group");
        assert!(
            gemini
                .domains
                .contains(&"assistant-aiplatform.googleapis.com")
        );
        let antigravity = GROUPS
            .iter()
            .find(|group| group.name == "Antigravity")
            .expect("Antigravity group");
        assert!(antigravity.domains.contains(&"one.google.com"));
    }

    #[test]
    fn flow_travels_with_gemini() {
        let group = GROUPS
            .iter()
            .find(|group| group.name == "Gemini")
            .expect("Gemini group");
        assert!(group.domains.contains(&"flow.google.com"));
        assert!(
            group
                .domains
                .contains(&"aisandbox-pa-webchannel.clients6.google.com")
        );
        assert!(group.smart);
    }

    #[test]
    fn notebook_and_flow_music_hosts_stay_with_gemini() {
        let group = GROUPS
            .iter()
            .find(|group| group.name == "Gemini")
            .expect("Gemini group");
        for host in [
            "notebook.google.com",
            "notebook.google",
            "flowmusic.app",
            "www.flowmusic.app",
            "sb.flowmusic.app",
            "media.flowmusic.app",
            "flowmusic.google",
            "www.flowmusic.google",
            "producer.ai",
            "www.producer.ai",
        ] {
            assert!(group.domains.contains(&host), "missing {host}");
        }
    }

    #[test]
    fn every_group_domain_is_lowercase_and_unique() {
        for group in GROUPS {
            let mut seen = std::collections::BTreeSet::new();
            for domain in group.domains {
                assert_eq!(*domain, domain.to_ascii_lowercase());
                assert!(
                    seen.insert(*domain),
                    "duplicate domain {domain} in {}",
                    group.name
                );
            }
        }
    }

    #[test]
    fn relay_server_allowlist_covers_every_routed_domain() {
        let template = include_str!("../scripts/relay-server/nginx-chai-relay.conf");
        let prefix = "~*^(.+\\.)?";
        let suffix = "$ $ssl_preread_server_name;";
        let allowed: Vec<String> = template
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                let rest = line.strip_prefix(prefix)?.strip_suffix(suffix)?;
                Some(rest.replace("\\.", "."))
            })
            .collect();
        assert!(!allowed.is_empty(), "the template has no allowlist rules");
        for group in GROUPS {
            for domain in group.domains {
                let covered = allowed
                    .iter()
                    .any(|rule| domain == rule || domain.ends_with(&format!(".{rule}")));
                assert!(
                    covered,
                    "{domain} from {} is missing from the relay-server allowlist",
                    group.name
                );
            }
        }
    }
}
