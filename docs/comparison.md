# Comparison

English · [Russian](ru/comparison.md)

There are four ways people reach Antigravity, Gemini and the other AI surfaces from
a network the services do not serve. They solve different problems, and mixing them
up is why a setup that "should work" does not.

| | chai | Patch + Smart DNS tools | A full VPN | Manual `hosts` and a proxy |
| --- | --- | --- | --- | --- |
| Scope | a short list of names | a short list of names | all traffic | the names you typed |
| TLS | end to end, not terminated | end to end | end to end | end to end |
| Browser | local DNS relay plus scoped rules | system DNS rules | everything | only if the browser honours the proxy |
| Account gate | optional patch, backup kept | patch of the same client-side check | not touched | not touched |
| Rollback | `chai revert`, `chai uninstall` | menu item that restores backups | remove the profile | edit the file back |
| Platforms | macOS, Linux (systemd-resolved), Windows 11 with WSL2 | Windows, macOS, Linux | broadly | anywhere |
| Telemetry | none | none | depends on the provider | none |
| Licence | MIT | MIT (most of them) | commercial | not applicable |

The two middle columns are not one product. "Patch + Smart DNS" is what most GitHub
tools in this space are, including Antigravity Bypass Russia (v3.2.0) and AI Unlocker:
they patch the client-side country check and point a short list of names at a resolver
that answers with its own relay. That is the same idea as chai. The differences are in
the details, and the details are what a reader should compare.

## What all four have in common

- **None of them changes the country of a Google account.** A relay changes the exit
  address; the account's country is set on Google's side.
- **None of them bypasses authentication or payment.** `#3501`, a licence check or a
  quota is answered by the server, inside TLS, after any of these tools has done its
  job.
- **None of them should terminate TLS.** A tool that installs its own root certificate
  to read and rewrite HTTPS is doing something else, and it can break every site that
  uses certificate pinning.

That is why a comparison of "which one works" is really a comparison of scope and
diagnostics, not of magic.

## Where chai differs

- **One product for the CLI and the browser.** The shell block covers `agy`, `claude`,
  `codex` and anything else through `chai exec`; `chai web` adds the browser domains
  through a local DNS relay. Both use the same verified relay set.
- **A verdict instead of a green light.** `chai check` makes a real `agy models`
  request and names the relay that carried it and the class of the failure
  (`region`, `quota`, `auth`, `timeout`, `unpatched`, `http`). `chai doctor` separates a
  dead relay from a bad local build.
- **Relay hygiene.** An address that Google refused by region is set aside for thirty
  minutes and the next plan starts elsewhere, unless `relay_rotate =` rotates the server
  egress and keeps it first. Relays that failed in earlier runs sink behind the ones that
  answered.
- **Diagnostics for conflicts.** Pins left by another tool, a stale proxy variable, a
  foreign resolver rule and a busy port 53 are reported, not stepped over.
- **Nothing hidden.** The configuration is a text file, the logs stay on the machine,
  there is no account and no analytics.

## Where chai is behind, or simply different

- **No browser extension and no mobile app.** chai is a desktop CLI and a service.
- **Linux needs systemd-resolved** for browser rules; without it there is no
  per-domain resolver API, and chai says so instead of pretending.
- **The Electron bundle of the app is not patched**, only its language server, which
  is where the gate lives. An app update replaces that server, and the next
  `chai install`, `chai update` or `chai doctor --fix` patches it again.
- **No notarization on macOS**: it needs a paid Apple Developer ID, so archives are
  ad-hoc signed.
- **No GUI.** The menu is a terminal menu, and `--plain` is what pipes receive.

## How to choose

- Only the CLI or an editor extension is blocked: a relay and a proxy variable are
  enough, and a VPN for all traffic is more than the problem.
- The browser is blocked too: the same tool needs DNS rules, not only a proxy.
- Every connection has to leave from another country: a VPN is the right tool, and
  chai will happily coexist with one.
- The message is about the account, a licence or a quota: none of these tools is the
  answer. See [the error index](antigravity-errors.md).

## A note on the names

chai is independent work, not affiliated with Google, OpenAI, Anthropic, GitHub or any
other vendor, and not with the tools named above. Names are used to describe what each
thing is, from public documentation, as of December 2026.
