# Telemetry: Codex CLI and Antigravity

English · [Russian](ru/telemetry.md)

chai sends no telemetry of its own. This command turns off the client-side telemetry of
the tools chai already routes and patches, without replacing their binaries:

```sh
chai telemetry              # show the current state
chai telemetry off          # disable Codex analytics, OTLP metrics and feedback
chai telemetry off --strict # also disable Statsig feature gates
chai telemetry restore      # put the original Codex config back
```

Region checks are not part of this page. The Codex CLI has no client-side country gate;
OpenAI answers on the server. chai fixes the network layer only; see
[ChatGPT is not available in your country](chatgpt-not-available-in-your-country.md).

## Codex CLI

`chai telemetry off` edits `~/.codex/config.toml` (`$CODEX_HOME/config.toml` when
`CODEX_HOME` is set) and writes these switches:

| Setting | Value | What it stops |
| --- | --- | --- |
| `[analytics] enabled` | `false` | OpenAI analytics events and Statsig exposure logging |
| `[otel] exporter` | `"none"` | OTLP log export |
| `[otel] trace_exporter` | `"none"` | OTLP trace export |
| `[otel] metrics_exporter` | `"none"` | OTLP metrics; the default follows analytics and sends to `ab.chatgpt.com` |
| `[feedback] enabled` | `false` | Feedback uploads and Guardian feedback retention |

`--strict` also sets `[features] statsig_gates = false`, which stops the Statsig SDK from
calling `ab.chatgpt.com/v1/initialize` and the signed-in bootstrap route
`/backend-api/wham/statsig/bootstrap`. It is opt-in because those gates also tell the
client which plugins, computer-use and other gated features are available; with Statsig
off, gated features can disappear or stay at their local defaults.

The first edit stores the original file under chai's data directory
(`~/.local/share/chai/telemetry/codex-config.toml.bak` on macOS and Linux) and records a
hash of what it wrote. `chai telemetry restore` puts the original back byte for byte,
including removing a file chai created. If the file changed since chai edited it (or the
backup is missing), both `off --strict` and `restore` refuse and keep the backup; they
never overwrite unrelated edits. An inline table such as `analytics = { ... }` or a
duplicate `[otel]` section is also refused instead of being rewritten. `chai uninstall`
restores the original file together with the other files chai changed.

## Antigravity CLI and language server

The `agy` CLI and the Antigravity backend read `ANTIGRAVITY_DISABLE_TELEMETRY`. chai sets
it to `1` in the managed shell block that `chai install` writes, and in every child
process it starts (`chai run`, `chai check`, `chai exec`). Those children also receive
`OTEL_SDK_DISABLED=true`. This covers the CLI and the extension backend when they inherit
chai's environment; an IDE or desktop app started outside that environment must have its
own telemetry preference turned off.

## What it does not block

- No host or domain is blackholed at the DNS layer. `play.googleapis.com` is shared by
  many Google services, and Codex analytics uses `chatgpt.com` itself, so blocking the
  host would break working traffic instead of removing telemetry.
- No client-side country or account check is changed. Region and plan eligibility stay
  OpenAI's and Google's decisions.
- The `chai` binary has no analytics, no account and no telemetry endpoint of its own.
