# Changelog

All notable changes to chai are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[semantic versioning](https://semver.org/). The Russian mirror is
[CHANGELOG.ru.md](CHANGELOG.ru.md).

## 0.59.0 - 2027-01-02

### Added

- PowerShell profiles on Windows get the managed proxy and telemetry opt-out block from
  `chai install` and `chai update` (PowerShell 7 and Windows PowerShell 5.1), so `agy` and
  other CLIs started from a new terminal use the proxy and keep telemetry off without
  `chai run`; `chai uninstall` removes the block.
- `chai doctor` classifies fresh `TLS handshake timeout`, deadline and
  `plan model not specified` log lines as `network-timeout` and `model-catalog` instead of
  reporting no refusal; telemetry retries to `play.googleapis.com/log` are ignored.

### Fixed

- Windows service detection: the task marker now lives in the data directory, which Users
  can read, and existing installs are recognized through the legacy marker or the
  listening proxy socket. `chai status` and `chai doctor` no longer report a running
  service as not installed for a non-elevated caller, and uninstall removes the old
  marker from the protected config directory.

## 0.58.0 - 2027-01-01

### Changed

- `chai doctor` now explains that an active Windows system proxy or PAC also affects
  Antigravity's Go backend, which reads the same WinINET values directly, not only browsers.

### Fixed

- The x64 semantic gate analyzers skip compiler alignment NOPs (`66 90`, multi-byte
  `0F 1F` padding) before conditional branches and leave them in place when the flag
  comparison is replaced, so builds with padded branches still match instead of reporting
  an unknown signature.
- A partially patched `agy` reuses a stock backup only when its recorded version matches
  the installed binary, so a leftover backup from an older release cannot be restored over
  a newer version after an update.

## 0.57.0 - 2026-12-31

### Changed

- Upstream pins track Antigravity CLI 1.6.7 as current and 1.6.6 as previous (App 2.43.1,
  IDE 2.10.0 and extension 1.14.0 are unchanged). The official 1.6.7 CLI fixtures pass the
  existing patch and semantic-gate tests on Linux x64, Linux arm64 and Windows x64, so no
  patcher changes are required; 1.6.7 adds no routed hosts, environment gates or
  account/region refusal wordings that chai needs to handle.

## 0.56.0 - 2026-12-30

### Changed

- Upstream pins track Antigravity CLI 1.6.6 as current and 1.6.5 as previous (App 2.43.1,
  IDE 2.10.0 and extension 1.14.0 are unchanged). The official 1.6.6 CLI fixtures pass the
  existing patch and semantic-gate tests on Linux x64, Linux arm64 and Windows x64, so no
  patcher changes are required; 1.6.6 adds no routed hosts or environment gates.
- CLI 1.6.6 reports location refusals as `This feature is not available in your location.`
  `chai doctor` and the live check classify that message as a location refusal, and the log
  explanation and the service's quarantine reason no longer name only the older
  `location is not supported` wording.

## 0.55.0 - 2026-12-29

### Fixed

- Patch locks now use the operating system's advisory file lock instead of a
  `create_new` marker file. A process killed by Ctrl-C, `SIGKILL` or a crash releases
  the lock immediately, so an orphaned `agy.chailock` no longer blocks
  `chai patch apply`, update repair or the service for five minutes. The timeout error
  now names the PID holding the lock.
- The service retries a failed re-patch after two minutes instead of recording the new
  fingerprint and skipping the file until it changes again, so a transient lock or
  write failure recovers automatically.

## 0.54.0 - 2026-12-29

### Changed

- Upstream pins track Antigravity CLI 1.6.5 as current and 1.6.4 as previous (App 2.43.1,
  IDE 2.10.0 and extension 1.14.0 are unchanged). The official 1.6.5 CLI fixtures pass the
  existing patch and semantic-gate tests on Linux x64, Linux arm64 and Windows x64, so no
  patcher changes are required; 1.6.5 adds no routed hosts, environment gates or refusal
  messages that chai would need to handle.

## 0.53.0 - 2026-12-29

### Added

- `chai doctor` probes AICode/Mendel (`aicode.googleapis.com`) separately and reports an
  `aicode` row with stable code `aicode_path`; `aicode.googleapis.com` is now always pinned
  even in older configs that omit it from `hosts`. Antigravity log lines from
  `aicode_fallback`/AICode requests with a regional refusal are classified as
  `aicode-location` with a model-layer hint, and still set the relay aside.
- WSL discovery now covers the Antigravity extension backend `~/.gemini/bin/agy`,
  VS Code-family extension folders and ordinary Linux install prefixes (`/opt`,
  `/usr/share`, snap) inside every running distribution. On Windows the service also
  re-checks WSL copies every five minutes and re-patches updated servers and extension
  backends without a manual `chai patch apply`.

## 0.52.0 - 2026-12-28

### Fixed

- Windows PowerShell calls now use Windows PowerShell 5.1 by absolute path and drop an inherited
  `PSModulePath`, so launching chai from PowerShell 7 no longer tries to load the .NET Core
  `Microsoft.PowerShell.Security` module. Authenticode verification works again, and
  `chai patch` can patch `agy` and the Antigravity language server.
- Windows installs and updates use the real user config at `%APPDATA%\chai\config.conf`
  instead of `~/.config/chai/config.conf`, so the installer copies existing relay and Smart DNS
  settings, applies choices to the right file, and post-install checks measure the configuration
  the installed service actually uses instead of an empty default.

## 0.51.0 - 2026-12-27

### Added

- The console now speaks Russian on a Russian system: the Windows UI language or user
  locale `ru-*`, and `LC_ALL`/`LC_MESSAGES`/`LANG`/`LANGUAGE` starting with `ru` on Unix.
  English stays the default elsewhere, and `CHAI_LANG=ru|en` overrides the detection. The
  menu, status, doctor rows and advice, check verdicts, install and update prompts, relay
  manager and `chai --help` are translated; JSON output, log fields and internal values
  stay English.
- Age and domain-count helpers use Russian unit abbreviations and plural forms that agree
  with the number, and the FAQ documents how the language is chosen.

## 0.50.0 - 2026-12-27

### Added

- WSL discovery and diagnostics no longer start stopped distributions. `chai wsl install
  --all` or `CHAI_WSL_INCLUDE_STOPPED=1` includes them, with a clear warning that this
  starts them; `chai install`, `chai update`, `chai doctor`, `chai patch` and `chai wsl`
  touch only running distributions by default and name the skipped ones.
- Linux Snap installs are discovered for the Antigravity app, language server and `agy`
  (`/snap/antigravity/current`, `/var/lib/snapd/snap/antigravity/current`, `/snap/bin/agy`),
  and `chai patch apply` refuses a read-only Snap mount with a clear message instead of a
  raw write error. `chai patch` also discovers `~/.antigravity-hub-server/bin/<version>/`
  language servers, `~/.gemini/bin/agy`, `~/.antigravity/antigravity/bin/agy` and
  `~/.antigravity/bin/agy`, honours `AGY_CLI_BIN`, and resolves a `<launcher>.real` sibling.

### Fixed

- The adaptive free-tier decoder now handles builds where `checkFreeTierEligibility` uses a
  forward-skip loop instead of a backward one: it takes the single loop's smallest exit and
  analyzes only the bounded window after it for the selected-tier gate. Two such loops are
  reported as ambiguous instead of guessed.
- Documentation: `AGY_CLI_DISABLE_AUTO_UPDATE` must be visible to the IDE that starts `agy`,
  and why chai does not patch Gemini Desktop or use host-resolver blackhole rules.

## 0.49.0 - 2026-12-26

### Added

- Telemetry is off by default for every tool chai launches or patches. The managed
  shell block, the WSL proxy block and every child process (`chai run`, `chai check`,
  `chai exec`) export `DO_NOT_TRACK=1`, `DISABLE_TELEMETRY=1`,
  `DISABLE_ERROR_REPORTING=1`, `OTEL_SDK_DISABLED=true` and
  `ANTIGRAVITY_DISABLE_TELEMETRY=1`; in shell files these exports sit outside the proxy
  liveness check.
- `chai install`, `chai update`, `chai patch apply`, `chai doctor --fix` and
  `chai exec` apply the Codex CLI telemetry switches automatically, with the same
  backup, hash check and refusal of unsupported TOML shapes.
- `chai telemetry restore` records an opt-out marker so later installs and updates keep
  telemetry on until `chai telemetry off` is run again; `chai uninstall` removes the
  marker and restores the original config. `chai telemetry status` shows the marker.

### Changed

- `docs/telemetry.md` and its Russian mirror describe the default-off behaviour and the
  exported variables; `docs/service.md` and both READMEs show the shell-block exports.

## 0.48.0 - 2026-12-26

### Added

- `chai telemetry [status|off|restore]` manages the client telemetry switches for the
  tools chai routes and patches. `off` edits the Codex CLI config (`~/.codex/config.toml`
  or `$CODEX_HOME/config.toml`) to set `analytics.enabled = false`,
  `otel.exporter = "none"`, `otel.trace_exporter = "none"`,
  `otel.metrics_exporter = "none"` and `feedback.enabled = false`. The original file is
  backed up with the hash of what chai wrote; `restore` puts it back byte for byte, and
  `chai uninstall` restores it too. Inline tables, duplicate sections and external edits
  are refused instead of overwritten. `--strict` also sets
  `features.statsig_gates = false` to stop Statsig requests, with the tradeoff that gated
  features may disappear.
- The managed shell block exports `ANTIGRAVITY_DISABLE_TELEMETRY=1`, and children started
  by chai (`chai run`, `chai check`, `chai exec`) also receive `OTEL_SDK_DISABLED=true`.
- `releases.openai.com` is part of the ChatGPT browser group and is pinned in the loopback
  proxy. Session proxies now load the last verified browser rules, and `chai probe` uses
  those rules to report a routed host as `relay`, so `codex update` downloads stay on the
  verified relay path.
- Documentation: `docs/telemetry.md` (with the Russian mirror) explains the switches,
  backup, restore and the limits.

### Changed

- `chai status`, `README.md`, `README.ru.md`, the docs index and `site/public/llms.txt`
  describe the telemetry command and the Codex release host.

### Notes

- Codex CLI has no client-side country check; OpenAI still decides region eligibility on
  the server. Let the service rebuild its plan after upgrading so `releases.openai.com`
  enters the saved browser rules.

## 0.47.0 - 2026-12-26

### Added

- The DNS relay now probes its own loopback UDP listener after every successful bind
  using a reserved `.invalid` name answered locally. The exact reply, including the query
  ID, must arrive from a fresh socket; three misses in a row report a delivery failure
  instead of a bind error, and the first correct reply reports recovery. Each bind owns
  its monitor, so a late probe cannot overwrite a newer relay.
- `chai doctor` reports `dns delivery` (`code: dns_udp_delivery`) when the service is
  running but `127.0.0.1:53` does not answer the local UDP control query, naming the
  active tunnel when there is one. A control answer without an A record for the anchor
  points at the routing rules instead.
- `chai check --json` includes `error_id` from a verification refusal, the text output
  prints it as `error id`, and `chai doctor`'s `antigravity logs` row appends it when the
  verification refusal is in a recent log.

### Changed

- The verification refusal message and the log verdict now tell the user to complete the
  Google verification in the browser with the same account and retry. A reply to the
  local DNS control query does not prove delivery for every application; the row stays
  honest about what it measured.

## 0.46.0 - 2026-12-25

### Added

- `chai doctor`'s `tun` row now also names a Windows split tunnel that owns a low-prefix
  IPv4 route (`0.0.0.0/1` to `0.0.0.0/5`, `128.0.0.0/1` to `/3`) through a VPN adapter while
  the default route stays on the physical adapter, the shape `sing-box` and `sing-tun`
  auto-route take. `tun_bypass = yes` now activates on that shape as well and pins the
  active relay, Smart DNS and DoH bootstrap `/32` routes through the physical gateway.
- `antigravity logs` now scans `acp-server-*.log` beside `cli-*.log` under
  `.gemini/antigravity*`, and the Orca `agy` log folders
  (`~/.gemini/Orca/antigravity-agy-chat/antigravity-acp/log`,
  `~/.gemini/Orca/antigravity-chat/antigravity-acp/log` and
  `~/.gemini/Orca/agy-sessions/*/log`).

### Changed

- `antigravity logs` checks every fresh candidate log, newest first, instead of only the
  newest file, so a short-lived `agy usage` or discovery run cannot hide a refusal still in
  play in a parallel `acp-server` session log. The row names the log that carries it.

### Fixed

- Atomic backup, metadata and config writes refuse a destination that exists and is not a
  regular file (a directory, FIFO, socket or device) with a clear
  `write target ... is not a regular file` message instead of a raw rename error.

## 0.45.0 - 2026-12-24

### Added

- `chai doctor` reports an active Windows system PAC (`AutoConfigURL`, such as Nova's local
  `nova.pac`) or an enabled system proxy as `system proxy` (`code: system_proxy`). The check
  is read-only and never edits WinINET settings.
- `chai check` classifies the Antigravity CLI 1.6.4 quota, credit and plan-limit messages
  (`Your AI credits balance is too low to continue`, `You've reached your quota limit`,
  `You've reached your <plan> <limit>`, `Upgrade to a Google AI plan for higher usage limits`,
  `Quota limit reached`) as `quota`, and the organization prepaid-balance messages as
  `account`. `chai doctor` log analysis names the prepaid-balance lines as an account-layer
  refusal.

### Changed

- `tests/upstream-versions.json` tracks Antigravity App 2.43.1 and CLI 1.6.4 as current
  with App 2.43.0 and CLI 1.6.3 as previous; IDE 2.10.0 and extension 1.14.0 stay current.
  The official App and CLI fixtures pass the existing language-server, ASAR, x64 and arm64
  patch and semantic-gate tests.

## 0.44.0 - 2026-12-23

### Added

- `chai check` and `chai doctor` log analysis classify the Antigravity CLI 1.6.3 messages:
  `The requested model is not available for this account` and the
  `MODEL_NOT_AVAILABLE_FOR_ACCOUNT` reasons report `account`, the CLI's server timeout
  reports `timeout`, `The requested model was not found` reports `not-found`, and a TLS
  certificate failure reports the new `tls` class instead of generic `http`.

### Changed

- `tests/upstream-versions.json` tracks Antigravity App 2.43.0 and Antigravity CLI 1.6.3 as
  current, with App 2.42.0 and CLI 1.6.2 as previous; `linux_arm64` is included for the CLI.
  The official fixture runner now downloads the arm64 Linux archive as well and runs the CLI
  patch and semantic-gate tests against it. The App 2.43.0 language server and `app.asar`
  fixtures pass the existing patches.

### Fixed

- `relay_rotate =` now runs through `cmd /C` on Windows instead of requiring an installed
  `sh`, while Unix keeps `sh -c`. The rotation tests use a command native to each platform.
- The Go symbol-table reader resolves `runtime.firstmoduledata` in ELF arm64 Go 1.28 builds:
  the moduledata slots can hold a relative offset in the file while `.rela.dyn` carries the
  absolute address, and the relocation now wins. Previously the reader fell back to the
  `.text` section start and shifted every function, so `chai patch apply` refused the Linux
  arm64 CLI with `authclient.unifiedLoginEnabled entry prologue does not match` and found no
  semantic region gates. CLI 1.6.2 and 1.6.3 arm64 now patch cleanly.

## 0.43.0 - 2026-12-23

### Added

- `chai patch` now disables every inlined `cli/env/env.IsOnOrDefault("AGY_UNIFIED_LOGIN", true)`
  call site in Antigravity CLI 1.6+, in addition to `authclient.unifiedLoginEnabled`. On x64
  it flips `mov ecx,1` to `mov ecx,0`; on arm64 it flips the default load to `mov x2,xzr`,
  or the call itself to `mov w0,#0` when the compiler hoisted and shares `x2=1` with an
  adjacent flag store. Mixed or unrecognized sites refuse the CLI patch instead of writing
  a partial state.

### Changed

- `agy` wrapper resolution accepts Homebrew cask and static shell wrappers with leading
  `VAR=value` assignments, quoted absolute paths with spaces and comment lines. It still
  rejects shell operators, control flow, line continuations, unterminated quotes and
  non-absolute targets, and resolves the real executable behind a symlink.

### Fixed

- `chai check` and `chai doctor` log analysis classify
  `Your location is not eligible for this service at this time. Detected location: RU` as a
  regional refusal instead of a missing patch, so the service sets the relay aside and can
  switch to Smart DNS.

## 0.42.0 - 2026-12-22

### Changed

- `chai install` detects an existing relay configuration — an installed service or a user
  config with own relay addresses, a relay list, a catalog or Smart DNS — and keeps it
  without asking the free-relay question or rewriting `auto_update`. It prints the kept
  relay summary; explicit flags still override.
- `chai update` and the menu no longer ask about free public relays or write
  `smart_dns`/`smart_dns_fallback`. Updates only replace the binary, repair and restart the
  service, leaving the relay and update configuration intact.

### Fixed

- Reinstalling with `--yes` no longer forces `auto_update = yes` over an existing manual
  choice.
- Updating an own-relay configuration no longer disables `smart_dns_fallback` when the old
  prompt was answered with the default.

## 0.41.0 - 2026-12-22

### Added

- The semantic CLI analyzer now covers `checkConsumerPlanEligibility` as well as
  `handleAuthResult.func1`, accepting the `IneligibilityFromResult` call in a bounded window
  after a callback and a second flag check. The arm64 gate in Antigravity CLI 1.6.2 is
  patched as `arm64-consumer-plan`.
- `chai check` classifies the 1.6.2 paid-billing and organization-policy refusals as
  `account`; `chai doctor` log analysis lists them as an account-layer refusal.
- The managed shell block and the WSL proxy block export `ALL_PROXY` and `all_proxy`.

### Changed

- `tests/upstream-versions.json` tracks Antigravity CLI 1.6.2 as current and 1.6.1 as
  previous. Documentation covers the consumer-plan analyzer and
  `AGY_CLI_DISABLE_AUTO_UPDATE` for CLI 1.6.2.

### Fixed

- The Go symbol-table reader resolves the Go 1.28 `.go.module` record (`__go_module` on
  macOS) and ELF relative relocations, so CLI 1.6.2 on Linux x86_64 resolves the real
  `textStart` and finds every gate at the right offset.
- The x86_64 unified sign-in scan starts at the function body after the stack-check branch
  instead of the morestack target, so `authclient.unifiedLoginEnabled` is found on 1.6.2.

## 0.40.0 - 2026-12-22

### Changed

- Free public relays via Smart DNS are now opt-in. `chai install`, `chai update`, the
  installer one-liners and the menu ask about them even on an installed service; the
  default answer turns `smart_dns` and `smart_dns_fallback` off while keeping configured
  `relay =` addresses. The choice is applied to both the user and service configs;
  non-interactive updates leave the config unchanged.
- New configurations default to `smart_dns = no` and `smart_dns_fallback = no`.

## 0.39.0 - 2026-12-22

### Added

- `chai patch` now locates `authclient.unifiedLoginEnabled` through the Go symbol table
  and forces it to return false on Antigravity 2.40+ and CLI 1.6+, routing the built-in
  sign-in back to the classic gate. A build without the symbol is left on its existing
  gates; a symbol with an unexpected shape is refused.
- `agy` discovery resolves Homebrew cask and Linux static shell wrappers to the binary
  they exec without running the wrapper. `language_server` discovery prefers a `.bin`
  sibling when a build ships a wrapper, and covers `~/Applications` and `PATH` installs
  on Linux, including `antigravity-app`.
- `catalog = dns:<name>` resolves a versioned catalog from a DNS TXT record through three
  `DoH` endpoints with a hedged `UDP` fallback; truncated or failing answers keep the
  cached lists.

### Changed

- Update comparison follows `SemVer` 2.0.0, so a stable release is newer than its own
  prerelease and build metadata does not change precedence.
- Backup candidates in the tunnel race start with a short stagger after the 600 ms primary
  lag instead of waiting another full race delay for each one.
- Windows console setup enables virtual terminal processing on stderr as well as stdout.

## 0.38.0 - 2026-12-21

### Added

- `chai install` asks how to reach the AI hosts: free public relays via Smart DNS
  (default), your own public IPv4 relay with or without the Smart DNS fallback, or
  configure later. The choice is written to the user config before elevation; an already
  installed service keeps its config and points to `chai relay`.
- The Antigravity extension backend `~/.gemini/bin/agy` (`--hub`) is discovered and patched
  with the same gate literals as the language server; an unrecognised build stays untouched.

### Changed

- `chai install --relay <ip>` on a fresh install persists the relay addresses with Smart DNS
  as the fallback instead of ignoring the flag.

## 0.37.0 - 2026-12-21

### Added

- The `agy` patch locates the login gate semantically through the Go symbol table
  (`handleAuthResult.func1` and `IneligibilityFromResult`) for x64 and arm64, verifying
  matching eligible branches and the failure call target; ambiguous or partial shapes are
  refused and left untouched.
- After an IDE gate patch or restore, chai removes the `CachedData` and `Code Cache/js`
  bytecode caches from the Antigravity user-data folders.
- macOS preflight stops patching a bundle that requires Library Validation without an
  exception; `--macos-disable-library-validation` adds only
  `com.apple.security.cs.disable-library-validation=true` while preserving other
  entitlements, signing flags and Hardened Runtime.

### Changed

- Before replacing a patched file, chai confirms the target is still byte-identical to the
  analyzed buffer; a fresh `agy` backup is verified by SHA-256.
- macOS bundle re-signing preserves the original flags and entitlements, and restores skip
  re-signing when the original seal is already valid.

## 0.36.2 - 2026-12-21

### Fixed

- Windows installation and updates no longer fail with `Access is denied` on
  `%ProgramData%\chai\data\cli-source`: hardening a system directory now sets the
  directory ACL and resets existing children to inherit it instead of stripping their
  DACLs, and repairs trees damaged by earlier releases before writing.

## 0.36.1 - 2026-12-21

### Added

- The relay-server template and guide allow `flowmusic.app` and `producer.ai`, and a
  regression test checks that the template covers every routed browser domain.

### Fixed

- A slow relay candidate in the tunnel race sinks behind faster candidates without
  incrementing the hard-failure counter that triggers `relay_rotate`.

## 0.36.0 - 2026-12-21

### Added

- macOS bundle verification uses `codesign --verify --deep --strict`, runs after every
  re-sign in `after_patch` with rollback on failure, and `chai doctor` quotes the first
  `codesign` reason when a seal is broken.
- `chai doctor` adds a `tun` row when a TUN/VPN owns the default route, and a failed
  `local dns` row names the active tunnel and the loopback UDP/53 block.
- Windows opt-in `tun_bypass = yes` keeps active relay, Smart DNS provider and DoH bootstrap
  addresses outside a TUN default route with ActiveStore `/32` routes through the physical
  gateway, tracks them in a state file and removes them on stop or uninstall.
- Failed proxy connections record a rate-limited `proxy 502` event in the service log; the
  `502` body names the host and the last dial error.
- IDE gate discovery follows `package.json` `main` inside `app.asar` (and loose app
  folders), keeping the fixed entries as fallback; a dynamic main without the tier gate is
  not mistaken for an IDE archive.

### Changed

- The tunnel races the next candidate after a 600 ms lag in both TCP connect and the TLS
  stall ladder; a healthy first candidate still opens only one connection.
- Language servers are patched before the IDE gate, so the final macOS bundle re-sign covers
  every changed resource.

## 0.35.0 - 2026-12-20

### Added

- Windows path resolution follows user-owned junctions when `canonicalize` answers
  `ERROR_UNTRUSTED_MOUNT_POINT` (448), walking a bounded `read_link` chain of at most eight
  hops; discovery, deduplication, process matching, backups and path comparisons use it.
- `chai patch apply`, `chai patch restore --yes`, `chai install` and `chai doctor --fix`
  stop the Antigravity app holding an IDE `main.js` or `app.asar` before replacing it,
  matching only executables inside the install root; `chai patch apply` asks first unless
  `--yes` is passed.
- Atomic replacements on Windows retry a busy file for two seconds before reporting it.

### Changed

- Regression tests assert that a partially patched CLI copy stays `partially patched` until
  the remaining stock gate is written, and that a failed IDE write leaves the copy `stock`.

### Documentation

- `docs/patch.md` and the Russian mirror document closing the running Antigravity app
  during IDE gate patching and the `--yes` confirmation.

## 0.34.0 - 2026-12-19

### Added

- `notebook.google.com` and `notebook.google` join the Gemini browser group with Google
  Flow Music hosts (`flowmusic.app` and its `www`/`sb`/`media` hosts, `flowmusic.google`,
  `producer.ai`).
- `chai check` classifies an oversized-message 400 as `message-size` with the byte count
  and MB limit, a transient Google `NOT_FOUND (code 404)` as `not-found`, and
  no-plan/no-paid-tier answers as `plans`. Logs report `no-subscription`; `chai probe`
  hints explain 400, 404 and 429 answers.
- Vendor and binary state verdicts are cached in `inspect-cache.tsv` by path, size and
  mtime after five quiet seconds; `chai doctor` inspects installed copies in parallel.

### Changed

- The release check sends `If-None-Match`, falls back to the `/releases/latest` redirect
  and the last cached tag, verifies the API asset size together with SHA-256, retries
  transfers, stages in a private `0700` directory with an unpredictable name, and backs
  off in 15 s, 1 min, 5 min, 15 min and 1 h steps; `chai doctor` shows the next attempt.
- DNS upstream forwarding runs in a fixed eight-worker pool with a bounded queue and
  reply channel, so local and cached answers never wait behind a slow upstream.
- Patching stops only processes running the exact target binary path; Unix state and
  configuration directories are `0700`, staging files start at `0600`, Windows system
  configuration is restricted to SYSTEM and Administrators (data adds Users read-only),
  elevation scratch directories are unique per run, and busy-file errors name the holder.

### Documentation

- `docs/json.md`, the error index and `docs/browser-web.md` document the new classes,
  verdicts and routed hosts in English and Russian.

## 0.33.1 - 2026-12-19

### Added

- Antigravity CLI 1.6.1 subagent endpoint `assistant-aiplatform.googleapis.com` is routed
  by default: added to the default `hosts` list, pinned for older configurations by the CLI
  proxy, and included in the Gemini browser group. `one.google.com` is added to the
  Antigravity browser group so the CLI `/upgrade` page opens through the relay.

### Changed

- `tests/upstream-versions.json` tracks Antigravity CLI 1.6.1 as current and 1.6.0 as
  previous; App 2.42.0, IDE 2.10.0 and the extension are unchanged. The pinned official
  fixture tests verify 1.6.1 patches cleanly.
- `chai check` classifies `Out of AI credits` as `quota`.

### Documentation

- The error index names the quota and upgrade wording (`Quota limit reached`,
  `Out of AI credits`, `Upgrade to keep going`) and notes that `/upgrade` is an account
  billing layer. Corrected the previous CLI fixture version listed in the 0.33.0 notes.

## 0.33.0 - 2026-12-19

### Added

- The IDE main-process tier gate is patched in loose `main.js` / `extension.js` files and
  IDE `app.asar` archives: the expression after `resetIsTierGCPTos()` becomes `true` with
  space padding, preserving offsets and length, with backup/restore, macOS bundle re-sign,
  integrity-metadata refusal and service re-patching. The separate app's non-IDE archive is
  skipped.
- Stock `agy` and language-server binaries are verified as official builds before patching:
  Google's macOS team identifier, a valid Google LLC Authenticode signer on Windows, or an
  ELF Go binary with Go build info on Linux and WSL copies.
- `tests/upstream-versions.json` pins official App/CLI archives; the new `upstream.yml`
  workflow monitors published versions and runs ignored `official_*` fixture tests against
  disposable copies.
- Language-server discovery covers VS Code-family extensions and Remote-SSH server bundles,
  including suffixed server binary names.

### Changed

- A partially renamed language server reports `partially patched`; `chai patch apply`
  finishes it.
- Bundled app language servers take their version label from `app.asar`'s `package.json`
  when no version directory exists.
- The service watches and re-patches IDE gate files after an IDE update.

### Fixed

- macOS service unload waits for launchd to drop the job after `launchctl bootout`.

## 0.32.3 - 2026-12-18

### Fixed

- Installing or updating chai while `agy` changed no longer races the background service's
  own re-patch. The first service scan waits one interval after startup, lock waits cover a
  full large-binary patch, and a copy another chai process already patched counts as
  success instead of a warning. The lock message now names the service or another chai
  command.
- Atomic binary replacement keeps the target's owner and mode on Unix; a root-owned file in
  a user's directory is repaired from the directory owner, so the service no longer leaves
  `~/.local/bin/agy` owned by root after re-patching it.
- A partially patched `agy` no longer writes an unusable backup of its patched bytes; it
  reuses an existing stock backup or proceeds without a new one.
- The installer prints repair rows under `REPAIRING` instead of leaving the section empty
  and showing them later under `FINISHING`.

## 0.32.2 - 2026-12-18

### Fixed

- `chai status` no longer warns every time that the legacy user config copy differs from
  the system config the installed service reads. The effective system path (and a note
  that the user copy differs) appears only with `chai status --verbose`.

## 0.32.1 - 2026-12-18

### Fixed

- `chai doctor` no longer reports the current fish proxy block in WSL as stale. The stale
  check looked for the POSIX `chai_token=` assignment, which fish writes as
  `set -l chai_token`; it now checks for the mirrored-network `wslinfo --networking-mode`
  line both blocks carry.

## 0.32.0 - 2026-12-18

### Added

- The `agy` patch also finds and patches the free-tier eligibility branch by decoding
  instructions inside `checkFreeTierEligibility` and `ValidateAndOnboardAccount`, so builds
  that move the fixed signatures still patch and Antigravity CLI 1.6.0 gets all three gates.
  Ambiguous or partially patched shapes are reported and left untouched.

### Fixed

- The Go `.gopclntab` reader handles Go 1.26 binaries whose pcHeader leaves `textStart`
  zero (`runtime.firstmoduledata`) and PE builds whose symbol table is folded into `.rdata`;
  function table offsets are now resolved relative to the functab.
- The Windows PE fixup drops a trailing Authenticode certificate table after all sections
  instead of leaving stale signature bytes in the patched binary.

## 0.31.2 - 2026-12-17

### Fixed

- Fail-closed mode no longer refuses unrelated hosts through the loopback proxy. Only a
  protected host that the routing plan marked blocked (an empty pin list) gets a `502`;
  hosts outside chai's names still pass through the proxy, so tools in WSL such as
  `opencode` keep working.

## 0.31.1 - 2026-12-17

### Fixed

- `relay_rotate` runs in its own process group on Unix and a timeout kills the whole
group, so an SSH client and its remote helper stop with the failed attempt instead of
outliving the deadline. Together with the bounded rotation helper, a timed-out run can no
longer hold the remote lock and make the next attempt report a false success.

## 0.31.0 - 2026-12-17

### Added

- `fail_closed = yes` (aliases `strict`, `kill_switch`) keeps chai's own path off the real
  network when a relay is missing: the DNS table always keeps relay-capable browser groups
  and configured CLI hosts, keeps the last relay for a previously routed name, and answers
  NODATA for a protected name with no relay instead of forwarding it to the real resolver.
- In the same mode the loopback proxy refuses a host without a relay with 502 instead of
  dialling it directly (`tunnel::Target::Direct` is gone from that path), and the managed
  shell block exports the proxy without a liveness probe so a stopped service fails instead
  of silently going direct.
- The DNS rule table persists blocked entries (an empty address list) across service
  restarts.

### Documentation

- Added the FAQ section about real IP leaks when a relay fails and documented `fail_closed`
  in the default config template.

## 0.30.2 - 2026-12-17

### Fixed

- The relay-server WARP rotation helper keeps the whole rotation inside the 25-second
  command budget, exits nonzero when another rotation holds the lock, and restores the
  previous endpoint and units when no clean egress is found. Previously a timed-out run
  could hold the lock and let the next call report a false success.
- The relay-server guide now notes that shared WARP exits can be rejected by the API
  across countries; use a clean VPS or proxy egress when rotation finds no accepted exit.

## 0.30.1 - 2026-12-17

### Fixed

- `chai relay add|remove|replace` no longer misreads the verb as a top-level command (for
  example `remove` as the uninstall alias) in the elevated copy, which could show the
  uninstall prompt instead of changing the relay.
- Command words are only recognized before the top-level command is chosen, so arguments to
  `exec` and `run` such as `remove` or `version` reach the program unchanged.

## 0.30.0 - 2026-12-17

### Added

- The service watches `agy` and language-server files and re-patches a build that updated
  itself in the background, so a stock binary after an Antigravity CLI or app update is
  patched without waiting for `chai patch apply`.
- Windows system-mode discovery also inspects local user profiles for `agy` (including
  WinGet's `Links`), the app language server and Antigravity logs; previously the SYSTEM
  service only saw its own profile.
- `chai doctor` checks the patch state of every `agy` copy, warns when installed CLI versions
  differ, and has the `client_duplicates` code for that row. Backups written by the service
  under the system state root are read by user-mode `chai patch status` and `restore`.

### Documentation

- Clarified `400 User location is not supported`: a green transport check is not a model
  request, intermittent errors mean several egress paths, and a refusal that persists across
  relays in supported countries points to the account's country.
- Documented service-side detection of IDE logs, automatic re-patching and the patch checks
  over every `agy` copy.

## 0.29.1 - 2026-12-16

### Fixed

- The interactive menu keeps output post-processing enabled while reading raw keys, so
  newlines return the cursor to the left edge and the items no longer drift across the
  screen.
- The menu re-reads the terminal size before each redraw, so resizing the window keeps the
  layout aligned.

## 0.29.0 - 2026-12-16

### Added

- `relay_rotate =` runs an optional command after a fresh Antigravity region refusal or
  two failed connections through the active configured relay. The command runs with a 25
  second timeout and a 20 second cooldown; success keeps the configured relay first and
  clears its set-aside mark, while failure falls back to Smart DNS.

### Documentation

- Added [Running your own relay server](docs/relay-server.md) in English and Russian and
  the `scripts/relay-server` helper kit: `install.sh` with `--dry-run`, `--status`,
  `--uninstall` and optional `--egress warp`, `warp.sh`, and `setup-rotation.sh` for the
  dedicated rotation key and forced-command line.

## 0.28.0 - 2026-12-16

### Added

- Configured relays now come first, with a verified Smart DNS provider relay as the
  fallback. The service scans Antigravity logs for fresh location refusals, sets the active
  configured relay aside for 30 minutes and rebuilds the CLI pins and scoped DNS rules
  through Smart DNS without a restart. `smart_dns_fallback = yes` keeps this rescue working
  even when `smart_dns = no`.
- `play.googleapis.com` is routed with the Antigravity group.

### Fixed

- The managed zsh and fish proxy blocks pass the host and port to `nc` separately, fixing
  the broken probe on macOS and other BSD `nc` builds; `HTTPS_PROXY` and `CLOUD_CODE_URL`
  are exported again when the proxy is listening.

## 0.27.0 - 2026-12-16

### Added

- `chai relay` opens a visual relay manager in a terminal: it shows the configured
  addresses with counters and set-aside marks, checks a relay on every routed surface,
  edits an IPv4 address in place, adds a new one and deletes one after confirmation.
  The main menu has a **Relays** item that opens the same screen.
- Arrow-key editing keys (`Left`, `Right`, `Home`, `End`, `Delete`) are decoded for
  terminal input fields.
- The main menu keeps the output of every action on screen, such as `status` and
  `doctor`, until you return with the left arrow, `Esc` or `Enter` instead of reopening
  and hiding it immediately. The relay manager also returns with the left arrow.

### Changed

- `chai relay add` and `chai relay remove` now write the config the service actually
  reads and restart the installed service under one administrator prompt instead of
  requiring a separate `chai service restart`. An address named explicitly in the
  config is no longer hidden by the set-aside state.

## 0.26.8 - 2026-12-16

### Fixed

- Browser routing plans now probe every group's domains from one shared queue, so a slow
  first group cannot spend the 45-second budget and leave the remaining groups unmeasured.
  A plan that times out with verified domains applies them and keeps the saved rule for any
  domain it did not reach.
- The service now opens the DNS relay from the last verified rules saved in `rules.tsv`
  before the first plan finishes, and restores it on the next start. After a reboot or on a
  slow network, routed browser names such as `accounts.google.com` keep resolving through
  the relay instead of pointing at a dead `127.0.0.1:53` while NRPT or resolver rules still
  send them there.
- Patch backups are atomic and always come from the stock binary: `chai patch backup`
  refuses an already patched copy, restore skips backups carrying patched bytes, and
  `chai patch apply` verifies the written binary and rolls back on `verify-failed`.
  Language-server restore also verifies that no renamed literal remains.
- `chai doctor` keeps a location refusal over a later token-endpoint 402 line in the same
  Antigravity log, and recognizes the Go token error format without status digits.

## 0.26.7 - 2026-12-15

### Fixed

- The Copilot browser group no longer lists the bare `githubcopilot.com` apex. GitHub
  serves only a `*.github.com` certificate for that name, so no SNI relay could pass TLS
  validation and the plan reported it skipped on every run. Subdomains such as
  `api.githubcopilot.com` and `api.individual.githubcopilot.com` stay routed.

## 0.26.6 - 2026-12-15

### Fixed

- On macOS, unprivileged `chai status` no longer reports `browser no rules yet` while the
  rules are active: `/etc/resolver` is root-only, so the count now falls back to the
  resolver journal when the directory cannot be listed.
- `chai doctor`'s Antigravity log scan no longer misreads a Go source line number
  (`browser.go:402`) next to `oauth2.googleapis.com` as an HTTP 402 token refusal.

## 0.26.5 - 2026-12-15

### Fixed

- Browser routing plans now share a 45-second probe budget across anchors and domains, so
  `checking browser surfaces` finishes in bounded time during a slow or dead network instead
  of stacking timeouts for minutes. A timed-out plan keeps the current rules and logs a
  warning; CLI panels report that the check ran out of time.
- Smart DNS cache re-validation, provider queries (including DoH fallbacks), and reference
  resolver lookups now run concurrently, so one filtered provider or cached group costs its
  own timeout instead of delaying the whole plan.
- `chai uninstall` reminds that already-open terminals and apps keep the old proxy variables
  until restarted.

## 0.26.4 - 2026-12-15

### Fixed

- Flow's `https://flow.google.com/unsupported-country` redirect is now recognized as a
  region refusal in relay probes, `chai check --google` and the log classifier. A relay
  that sends `flow.google.com` there is dropped for that domain and the next relay is
  tried instead of routing the page to an unsupported-country answer.

## 0.26.3 - 2026-12-15

### Fixed

- `chai update` on macOS now waits for launchd to finish unloading the old job before
  starting the service, retries `bootstrap`/`kickstart` across the asynchronous unload, and
  exits with an error and a `chai service start` hint if the service still did not start.
  Previously `launchctl bootstrap` could lose that race after replacing the binary, leaving
  the service down while shell startup files still exported `127.0.0.1:8899` and
  `/etc/resolver` rules still pointed at dead `127.0.0.1:53`: `agy` failed with
  `proxyconnect ... connection refused` and routed sites looked offline.
- `chai service stop` now restores the browser resolver rules before returning, so stopping
  the service no longer leaves routed domains pointing at a dead local DNS port.
- The shell proxy block checks that `127.0.0.1:<port>` accepts connections before exporting
  `HTTP_PROXY`/`HTTPS_PROXY`, so new terminals stay direct while the service is stopped.
  `chai install` and `chai update` rewrite older unguarded blocks.
- `chai uninstall` and `chai revert` on macOS now remove `/etc/resolver` files carrying the
  `# chai` marker even when the journal is missing, and a failed restore no longer discards
  the journal before the files are back. `chai service status`/`doctor` treat a loaded but
  stopped launchd job as stopped, and `doctor` points to `chai service start` or
  `chai revert` when resolver rules exist but `127.0.0.1:53` does not answer.

## 0.26.2 - 2026-12-15

### Fixed

- `chai check --matrix` and the installer's network check no longer mark a relay as failed
  when a site answers a pinned legacy protocol (HTTP/1.1 or TLS 1.2) with its captcha page.
  That cell is now `challenge`: the relay answered, and Google's bot check is not a dead
  relay. The row prints the reason and `matrix.tsv` has a `reason` column.
- The browser panel no longer prints `N of N domains` for Smart DNS groups that were routed
  from the anchor answer without measuring every domain; they show `N domains · smart dns`.
- The browser watchdog needs two consecutive failed probes before rebuilding and logs which
  anchor failed and why (`no answer` or `captcha redirect`).

## 0.26.1 - 2026-12-15

### Fixed

- `chai install` no longer looks stuck after `service loaded`. The repair step starts
  with its own section, names each language server before a potentially slow copy
  (including WSL copies over `\\wsl.localhost`), and the network measurement and live
  request say that they can take up to a minute or 90 seconds.
- The Windows elevated copy streams its output while it runs instead of buffering
  everything until exit, so long installs and updates show progress through UAC.

## 0.26.0 - 2026-12-15

### Added

- `chai doctor` now verifies the DNS path the client actually uses: system resolver
  registration, system A records, and AAAA leak detection. A new `oauth` row probes
  `www.googleapis.com/oauth2/v2/userinfo`, a `warp proxy` row checks an optional WARP
  MASQUE listener, an `antigravity logs` row scans all known client log locations with
  stale-log detection, and an `updates` row shows auto-update state and the last failure.
- Browser rules and CLI proxy pins cover more Antigravity, Google OAuth, OpenAI static/CDN,
  Copilot web and xAI domains. OAuth hosts have their own verified relay ordering, and
  probes reject `/sorry` and `unsupported-location` redirects for every group.
- Optional WARP MASQUE transport: `warp_proxy = 127.0.0.1:1080` routes relay TCP through
  an external loopback SOCKS5 listener such as `usque socks5`.
- TCP keepalive on proxy and upstream sockets for long HTTP/2 and SSE streams.
- The CLI gate patcher understands multiple gates (`login` + consumer-plan), reports a
  partial state, patches all of them, and falls back to a minimal Go `.gopclntab` reader
  when a new build moves instructions.
- The language-server patch also renames `license_required` / `licenseRequired` on
  Antigravity 2.40. `chai check` and the log scanner name `plans`, `account` and
  `verification` refusals separately from an unpatched build.
- `chai install` and `chai update` repair everything `doctor` can attribute to chai:
  patches, stale Windows proxy variables, WSL blocks and list caches. Auto-update is on
  by default in the interactive installer, runs on real elapsed time, backs off for an
  hour after a failure, and updates the user-facing CLI copy as well as the service binary.

### Fixed

- Symlinked `agy` installations (for example Homebrew) are patched through their target
  instead of replacing the link.
- macOS binaries are signed and strictly verified as staged temporary files before the
  rename, and the enclosing bundle is re-signed afterwards; restore re-signs as well.
- Patch writes use an advisory lock, unique staged files and fsync. Windows PE checksums,
  the Authenticode security directory and `FORCE_INTEGRITY` are cleaned after patching.
- Windows NRPT changes notify Dnscache and clear cached unreachable-policy state; Group
  Policy NRPT overrides and persistent registry proxy variables are reported and cleaned.
- `chai doctor` no longer reports a stopped service or stock/partial patches as healthy.

## 0.25.1 - 2026-12-14

### Fixed

- The build on Linux and Windows no longer fails with `-D warnings`: the bundle
  verification helper is compiled only on macOS, where it is used, and the Windows registry
  module keeps no unused `Command` import. No behaviour changed from 0.25.0.

## 0.25.0 — 2026-12-14

### Security

- **The Windows proxy is no longer an open relay.** The service listens on the WSL private
  range, which is also a common LAN range: any device on the subnet could send traffic
  through the user's relays. Loopback stays open, and every other peer now has to present
  the token that `chai install` writes into the system config and `chai wsl install` embeds
  in the proxy URL. With no token configured the proxy refuses every interface connection
  instead of accepting it.
- `config.conf` is written with `0600` rights, and `chai doctor` reports a file that is
  readable by other local users; `chai doctor --fix` tightens it.
- System utilities (`taskkill`, `netsh`, `wsl.exe`, `reg`, `powershell`, `codesign`) are
  called by absolute path, so an elevated run cannot resolve them from the current
  directory.
- `chai` refuses to rewrite a `hosts` file it cannot read back as UTF-8 instead of
  replacing it with a lossy copy; `chai doctor` names the encoding problem.

### Fixed

- The language server patch on macOS re-signs the enclosing `.app` bundle as well as the
  binary. Rewriting `Contents/Resources/bin/language_server` invalidates `CodeResources`,
  which Gatekeeper reports as a damaged application. `chai doctor` verifies the seal, and a
  failed bundle signature puts the original binary back.
- The 502 a client sees when no relay answers carries the reason and the command that
  helps, instead of an empty `Bad Gateway`.
- A connection storm can no longer abort the daemon: tunnels are capped at 256, thread
  creation is handled instead of panicking, and one extra connection is answered with `503`
  and `Retry-After` instead of opening a thread.
- `chai doctor` no longer prints `unknown` for the Smart DNS row: it has a stable code, a
  zone and an advice line, and the detail separates a filtered `udp/53` from the `DoH`
  fallback.

### Added

- `chai doctor` rows for a config readable by other users, a `hosts` file that is not UTF-8,
  the bundle signature, and `AG_LS_PROXY` pointing at another tool.

## 0.24.2 — 2026-12-13

### Changed

- The README, the GitHub description, the site and `llms.txt` say that chai carries the
  Antigravity CLI **and the Antigravity app**, next to Gemini, ChatGPT, Claude, Copilot and
  Grok. The account-gate patch applies to `agy` and to the Antigravity language server, which
  is where the app's gate lives; the Electron bundle itself is still not patched.
- `llms.txt` names `chai patch` and its revert, so an assistant answering "does it change my
  binaries" has the backup-and-restore fact.

## 0.24.1 — 2026-12-13

### Fixed

- `chai patch` on x86_64 picks the login gate when Antigravity CLI also carries a
  consumer-plan gate, and `chai patch status` recognizes a patched login gate.
- The macOS service update waits up to 15 seconds for launchd to unregister the old job.
- The snapshot test uses a unique temporary file name.

## 0.24.0 — 2026-12-12

### Changed

- **The project name is `chai` again.** The command, the binary, the repository, the site,
  the Homebrew tap and formula, the config and system paths, the environment variables, the
  shell markers, the service unit, the WSL block, the support file and the release archives
  all return to `chai`. The `chipai` releases 0.22.0-0.23.1 stay in the history.
- The crate on crates.io keeps the name `chipai`, because `chai` is taken by an unrelated
  project there. The package and the binary may differ, so `cargo install chipai` installs
  the `chai` command.

## 0.23.1 — 2026-12-11

### Changed

- `cargo install chipai` is a supported path in the README, on the site and in `llms.txt`.
  The crate on crates.io carries the same README, so the package page describes every way to
  install it. Nothing in the binary changed from 0.23.0.

## 0.23.0 — 2026-12-11

### Added

- Four pages that start from the message instead of the product: Claude, ChatGPT, Copilot and
  Grok. Each keeps the network refusal, the account decision and the plan apart, lists the
  hosts chipai routes, and gives the one command that confirms the layer.
- `llms.txt` links the same pages, so an assistant answering "is Claude blocked" can cite a
  page that says which layer owns the refusal.

### Changed

- The published crate excludes `docs/`, `site/`, `scripts/` and `.github/`, so a
  `cargo install` downloads the source and nothing else.

## 0.22.0 — 2026-12-11

### Changed

- **The project is renamed from `chai` to `chipai`.** The name pointed at one vendor while
  the same service carries any AI CLI the user adds. This is a breaking rename, not an alias:
  - the command and the crate are `chipai`; there is no `chai` binary in this release;
  - the repository moved to `github.com/XopoIII/chipai`, the site to
    `xopoiii.github.io/chipai/`, and the Homebrew tap to `XopoIII/chipai`;
  - the config and system paths moved (`~/.config/chipai/config.conf`,
    `/etc/chipai/config.conf`, `/usr/local/etc/chipai/config.conf`);
  - the environment variables are now `CHIPAI_THEME`, `CHIPAI_SYSTEM`, `CHIPAI_ELEVATED`,
    `CHIPAI_DEBUG`, `CHIPAI_REPO` and `CHIPAI_INSTALL_DIR`;
  - the shell block markers, the service unit, the WSL block, the support file name and the
    release archive names all use `chipai`.

  To migrate an install made before this release: run the old `chai uninstall --yes`, install
  `chipai`, then remove any `chai` line that an older shell block left in `~/.zshenv`.

## 0.21.0 — 2026-12-11

### Added

- `chai web --group <name>` writes the rules for one browser surface instead of all of them
  (`gemini`, `antigravity`, `accounts`, `chatgpt`, `claude`, `copilot`, `grok`). The plan is
  still measured for every group; only what gets written is narrowed. `--group` is ignored
  by the "the service already provides browser access" shortcut on purpose, so a narrower
  set can be written over a wider one.
- The local DNS relay remembers a forwarded answer for as long as its own records are valid,
  clamped to 30-300 seconds, in a table of at most 256 names. A browser asks the same host
  repeatedly and every miss is a blocking round trip inside the relay loop. A response with
  no records (NODATA, NXDOMAIN, SERVFAIL) is never cached, and a cached answer is served
  with the id of the query that asked for it.
- `chai doctor` names a substituting resolver: a public name answered with a private,
  loopback, link-local, shared or sinkhole address (`10.10.34.x`, `0.0.0.0`, `100.64.0.0/10`)
  is a filter or a stub resolver, not a network. The fake-IP row stays separate, and both
  carry the code a script branches on (`dns_substituted`, `fake_ip_tun`).

## 0.20.0 — 2026-12-11

### Added

- A Smart DNS provider is now asked over its DoH endpoint when plain `udp/53` answers nothing,
  with the hostname pinned to the provider's own address through `curl --resolve`: the
  certificate is still verified for the real name, and no third-party resolver sees it. Only
  the three providers that publish an endpoint are covered; `smart_dns_doh = no` turns the
  fallback off, and the answer goes through the same reference comparison and TLS probe as
  every other answer.
- Every `chai doctor` row now carries a stable `code`, the `zone` it belongs to (`network`,
  `environment`, `service`, `client`, `account`, `setup`) and, for a failed row, one `advice`
  line. Codes survive a rewritten sentence and an address inside a name, so a script can
  branch on `relay_probe` instead of parsing `relay 45.91.138.24`.
- `chai doctor --from <file>` replays a `doctor --json` report without probing anything: the
  rows are read from the file and rendered the same way, with the same exit code. A support
  report from another machine can be read here.
- Relays known to answer `400 User location is not supported` never win a candidate slot on
  latency alone. The built-in list is extended by `deny =` lines in the published catalog, an
  address named with `relay =` is always tried, and `chai doctor` reports a pinned address
  that is on the list.
- `chai doctor` warns when a public name resolves into `198.18.0.0/15` or `240.0.0.0/4`: a TUN
  client (Clash, mihomo, sing-box) owns DNS at that point, and every relay probe fails with a
  TLS error that names nothing. A busy port 53 now reports its owner in the same row.
- The language-server patch discovers `~/.antigravity-server-insiders/bin/<version>` next to
  the stable layout, on macOS, Linux and inside each WSL distribution.
- Two new documentation clusters in English and Russian: the region pages (Antigravity and
  Gemini in Russia, a comparison of the four approaches) and the diagnosis pages (an error
  index, a five-command verification, an FAQ). The FAQ and the verification steps become
  `FAQPage` and `HowTo` structured data, extracted from the page itself so they cannot drift.

## 0.19.0 — 2026-12-11

### Added

- `chai probe <url>` checks one address through the same path as the CLIs and prints the
  HTTP status, time and size. `--no-proxy` forces the direct path, and `--json` prints the
  same facts for scripts. Any HTTP status counts as an answer, so a 4xx is the server's
  decision and not a broken relay. `http://` URLs are probed directly because chai tunnels
  HTTPS only; the URL in the output has its userinfo and query removed.

### Changed

- The documentation now states what a relay does and does not fix: a provider's content
  filter, WAF or account check answers inside TLS, after chai has opened the path. The
  troubleshooting page covers `content-blocked` and `sensitive_words_detected` and how to
  tell them apart from a broken relay.
- The whole interface now follows the documentation palette: an amber wordmark with its live
  state, one aligned label column, dim section rules, rounded panels and a closing card that
  names the next action. `chai install`, `chai update`, `chai status`, `chai doctor`,
  `chai web` and `chai relay` report each step as it finishes instead of printing it later.
- A long value wraps under its own column instead of starting at the left edge, and the layout
  follows the terminal width up to 100 columns. The wordmark switches the console to UTF-8 on
  Windows and puts the previous code page back on exit.
- Secondary text uses a readable grey instead of the dim attribute, which disappeared on dark
  terminal themes; rules and borders keep a quieter grey of their own.
- The menu is built from one table of items, so a key, its description and the command it runs
  cannot drift apart. It is navigated with the arrow keys, Enter runs the selected item, a
  digit runs that item directly, and `q` or Escape closes it; a terminal that cannot enter raw
  mode, and `--plain`, keep the numbered prompt.
- `CHAI_THEME=light` darkens the accent for a light terminal background, `FORCE_COLOR=1`
  renders the full layout when the output is captured by an IDE or a log pane that is not a
  terminal. `NO_COLOR`, `--plain` and `--json` keep their previous plain output, and no
  dependency was added.

## 0.18.4 — 2026-12-11

### Fixed

- The Windows updater could stop at extraction with "cannot extract the downloaded
  archive". `Expand-Archive` is a PowerShell script module, and an elevated process with an
  `AllSigned` execution policy can fail to load it. The archive is now unpacked with the
  bsdtar that ships with Windows 10 1803+, with the old extractor kept as a fallback.

## 0.18.3 — 2026-12-11

### Fixed

- Windows auto-update no longer leaves the service stopped. Ending the
  scheduled task from the service's own process killed it before the follow-up
  run, so a long-running client kept dialing a dead proxy until the next boot.
  A separate `chai restart` task now performs the stop and start.
- The Windows task is registered without the 72-hour default execution limit
  and restarts after a crash instead of waiting for the next boot.

## 0.18.2 — 2026-12-10

### Fixed

- A language-server backup wrote the hex of the whole binary into `sha256=`, which made every
  `.meta` file as large as the backup (about 450 MB for WSL). The record now holds a real
  SHA-256; existing oversized records are rebuilt from their tail on the next `chai patch
  status`, `restore` or `uninstall`.
- `chai patch apply` printed nothing between two 200 MB copies, so a slow WSL write looked
  like a hang. It now names each copy with its size before it is checked and shows a spinner
  while it is patched.

### Changed

- Before a stock copy is rewritten, chai stops the process that holds it: `agy` for the CLI
  and `language_server` for the app (the Windows process or the one in each WSL
  distribution). The app starts a patched server again; no old build is left in memory.

## 0.18.1 — 2026-12-10

### Added

- `chai patch` now covers both account gates. `agy` keeps its verified machine-code
  signature; the Antigravity language server is patched by renaming the `ineligible` literal
  to `inexigible` (same length, exact inverse). Every copy is found and patched: the Windows
  app, each WSL distribution, the macOS bundle and a Linux install. `chai install`,
  `chai update` and `chai doctor --fix` apply it without asking; `chai patch restore`
  reverts every copy, and `chai uninstall` restores them.
- The WSL copy keeps its executable bit after a Windows write: the app checks `test -x`
  before it re-downloads the server, and a write through `\\wsl.localhost` drops that bit.

### Fixed

- Copilot in the IDE: `api.github.com` joins the Copilot group. The extension exchanges its
  GitHub token for a Copilot token there, and GitHub answers `403 At this time, Copilot is
  not available in your location` when the request leaves from a blocked country. The web
  chat uses its own token endpoint, which is why `github.com/copilot` kept working while
  the extension did not. A relay that exits in a supported country is required; one with
  the wrong certificate for the name is skipped.

## 0.18.0 — 2026-12-10

### Added

- A relay that the API rejects by region (`400 User location is not supported`) is set aside
  for thirty minutes, and `chai check` immediately retries once with the next address. New
  commands: `chai relay clear [ip]`, `chai relay add <ip>`, `chai relay remove <ip>`.
- `chai check` and `--json` name the failure class (`region`, `quota`, `auth`, `timeout`,
  `unpatched`, `http`) and the relay that carried the request.
- `chai status --json` prints the same rows as one object for scripts and remote checks.
- `chai install` finishes with one real request through the proxy, so a completed install
  means the model answered; `--no-verify` skips it.
- `chai web --persist` writes the browser rules and exits, relying on the service for DNS.
- The last configuration that produced a successful `chai check` is kept, and
  `chai doctor --fix` restores it when the current file has no relay path at all.
- `chai doctor --fix` also clears the set-aside list, comments out foreign hosts pins and
  removes foreign DNS rules; the hosts file is journaled and `chai revert` restores it.
- `chai support --report` writes `chai-support.json`; the text report now includes the relay
  counters and the set-aside list.
- Relay counters order the candidates: an address that failed goes after one that answered,
  and one success cancels one earlier failure.
- `chai doctor` reports the patch state, a second `agy` installation and when the model last answered.
- `providers_list` points at a versioned list of extra Smart DNS providers, so a provider that
  moves can be followed without a new release; the header names the format and a future one is
  rejected instead of misread.
- `catalog` carries relays and providers in one versioned file (`# chai catalog v1`), and the
  repository publishes `catalog.txt` built from both sources.
- Grok joins the routed browser surfaces: `grok.com`, `cdn.grok.com`, `assets.grok.com`,
  `accounts.x.ai`, `api.x.ai`, `grok.x.ai`, `console.x.ai` and `docs.x.ai`. Directly a
  blocked region gets `403 This service is not available in your region`; through a relay
  the site loads.
- Google Flow is routed with Gemini: `flow.google.com`, `flow.google`, `labs.google` and the
  `aisandbox-pa-webchannel` host the app keeps its session on.
- Copilot routes `api.githubcopilot.com` as well as
  `api.individual.githubcopilot.com`: the chat endpoint answers `403 forbidden: access
  denied` directly and a normal `400` through a relay.
- `chai update` keeps the binary it replaces, and `chai update --rollback` puts it back and
  restarts the service, so a release that does not start is one command away from undone.
- Every document is published in English and Russian: `docs/` and `docs/ru/`.

### Changed

- Smart DNS providers are asked only for Gemini, Antigravity, Accounts, ChatGPT and Claude.
  Asked for GitHub or xAI they answer with the real, region-blocked address, so Copilot and
  Grok use the configured relays only.
- `chai doctor` no longer reports the Smart DNS row as healthy when no provider answered; it
  names the count, and the installer prints it too.
- The unsupported-patch message explains the consequence and the next step instead of failing
  silently.
- `chai check` prints the relay behind a success as well as a failure.

### Fixed

- A configuration with no usable relay is repaired from the last working snapshot instead of
  leaving the user to edit files by hand.

### Documentation

- New sections: the set-aside list and its counters, the model row, two `agy` builds,
  `doctor --fix`, `support --report`, `relay add|remove`, `web --persist`.
- CI checks that every English document has a Russian mirror and that every relative link
  resolves.

## 0.17.3 — 2026-12-10

- The service survives network transitions and shows the uplink state.
- WSL networking is repaired by the installer, and the service writes a plain log.
- Relay discovery reads the shared list and verifies every answer.
