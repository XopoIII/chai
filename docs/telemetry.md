# Telemetry: Codex CLI and Antigravity

English · [Russian](ru/telemetry.md)

chai sends no telemetry of its own and turns off the client-side telemetry of the tools
it routes and patches **by default**. No extra command is needed after an install or
update; the switches can be inspected and changed explicitly:

```sh
chai telemetry              # show the current state
chai telemetry off          # re-apply the default Codex switches
chai telemetry off --strict # also disable Statsig feature gates
chai telemetry restore      # put the original Codex config back and keep it on
```

The default is applied by `chai install`, `chai update`, `chai patch apply`,
`chai doctor --fix` and `chai exec`. `chai telemetry restore` records an explicit opt-out,
so later installs and updates leave the restored config alone until `chai telemetry off`
is run again. `chai uninstall` removes the opt-out marker and restores the original file.

Region checks are not part of this page. The Codex CLI has no client-side country gate;
OpenAI answers on the server. chai fixes the network layer only; see
[ChatGPT is not available in your country](chatgpt-not-available-in-your-country.md).

## Environment switches for every launched tool

The managed shell block that `chai install` writes (`~/.zshenv`, `~/.bash_profile`,
`~/.config/fish/config.fish`, and the Windows PowerShell profiles), the WSL proxy block
and every child process started by chai (`chai run`, `chai check`, `chai exec`) export
these variables by default:

| Variable | Value | Covers |
| --- | --- | --- |
| `ANTIGRAVITY_DISABLE_TELEMETRY` | `1` | Antigravity CLI and extension backend |
| `OTEL_SDK_DISABLED` | `true` | any OpenTelemetry SDK exporter |
| `DO_NOT_TRACK` | `1` | tools following the `DO_NOT_TRACK` convention |
| `DISABLE_TELEMETRY` | `1` | CLIs honouring the common switch |
| `DISABLE_ERROR_REPORTING` | `1` | error-reporting clients that ignore the telemetry switch |

In shell files the telemetry exports sit outside the proxy liveness check, so they stay
set even while the proxy is down. Codex analytics and Statsig event logging are not
environment variables; the config below owns them.

## Codex CLI

`chai install`, `chai update`, `chai patch apply`, `chai doctor --fix` and `chai exec`
apply these switches to `~/.codex/config.toml` (`$CODEX_HOME/config.toml` when
`CODEX_HOME` is set):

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
including removing a file chai created, and writes an opt-out marker so later installs and
updates keep telemetry on. If the file changed since chai edited it (or the backup is
missing), both `off --strict` and `restore` refuse and keep the backup; they never
overwrite unrelated edits. An inline table such as `analytics = { ... }` or a duplicate
`[otel]` section is also refused instead of being rewritten.

## Antigravity CLI and language server

The `agy` CLI and the Antigravity backend read `ANTIGRAVITY_DISABLE_TELEMETRY`; chai sets
it to `1` in every shell block and child environment. The same environment carries the
generic switches above into the children it starts. This covers the CLI and the extension
backend when they inherit chai's environment; an IDE or desktop app started outside that
environment must have its own telemetry preference turned off.

## What it does not block

- No host or domain is blackholed at the DNS layer. `play.googleapis.com` is shared by
  many Google services, and Codex analytics uses `chatgpt.com` itself, so blocking the
  host would break working traffic instead of removing telemetry.
- No client-side country or account check is changed. Region and plan eligibility stay
  OpenAI's and Google's decisions.
- The `chai` binary has no analytics, no account and no telemetry endpoint of its own.
