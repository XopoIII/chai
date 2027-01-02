# ☕️ chai

**Antigravity patcher, scoped-DNS bypass and diagnostics for AI CLIs and AI websites.**

One binary: patch the Antigravity account gates, route blocked AI tools and sites, and name
the layer that failed. No VPN, no paid tiers; TLS stays end to end.

![chai install --dry-run: the network measurement before anything changes](docs/images/install-dry-run.png)

English · [Russian](README.ru.md)

[![Docs](https://img.shields.io/badge/docs-xopoiii.github.io-a45a1a?style=flat-square)](https://xopoiii.github.io/chai/)

```sh
curl -fsSL https://github.com/XopoIII/chai/releases/latest/download/install.sh | sh
```

The installer puts `chai` on the PATH and runs `chai install` once, so the setup asks
its questions a single time: the background service, update checks, and one live request
that proves the path. `chai check` repeats that verdict whenever you want it:

```text
  chai 0.59.0
  ✓ models  34 available
  ✓ live    the proxied path works end to end
  · relay   45.91.138.24
```

If the verdict is not `works`, `chai doctor` names the layer that refused: relay, uplink,
DNS, service, client or account. It does not guess and it does not retry silently.

It is a terminal tool: the menu is a terminal menu, and `--plain` is what pipes and log
files receive. The first screen after an install is the verdict above, not a green light
without proof.

> Independent project, not affiliated with, endorsed by or supported by Google, OpenAI,
> Anthropic, GitHub or anyone else. It does not touch accounts or credentials and does not
> bypass authentication or payment. [Full disclaimer](#legal-and-disclaimer).

## What it does

- `chai` opens a grouped menu: status, run `agy`, browser access, service, updates,
  diagnostics, patch, support, uninstall. The console speaks English and switches to
  Russian on a Russian system; `CHAI_LANG=en|ru` overrides the choice, while JSON and logs
  stay English.
- `chai install` adds a background service that starts at boot and keeps working after the
  terminal is closed:
  - loopback proxy on `127.0.0.1:8899` for `agy` and any other CLI;
  - scoped DNS rules for Gemini, AI Studio, Flow, Antigravity, ChatGPT (including
    `releases.openai.com` for Codex CLI downloads), Claude, Copilot and Grok, as
    `/etc/resolver` on macOS, NRPT on Windows and split DNS through systemd-resolved on
    Linux;
  - a managed block in `~/.zshenv` (and the PowerShell profiles on Windows) so `agy` and
    other tools use the proxy automatically;
  - one measurement of the network after the password: protocols, routing plan and the
    domains that stay direct, so the first install already says what works.
- `chai uninstall` removes the service, the DNS rules, the shell block, the binary, the
  configuration and the logs.
- Telemetry is off by default: `chai install`, `chai update`, `chai patch apply`,
  `chai doctor --fix` and `chai exec` apply the Codex CLI analytics/OTLP/feedback
  switches with a backup (`chai telemetry restore` reverts and opts out), and the shell,
  WSL and child environments export `DO_NOT_TRACK=1`, `DISABLE_TELEMETRY=1`,
  `DISABLE_ERROR_REPORTING=1`, `OTEL_SDK_DISABLED=true` and
  `ANTIGRAVITY_DISABLE_TELEMETRY=1`.
- Verified on macOS and on Windows 11 with WSL2 (service, NRPT, firewall, WSL blocks).

TLS is never terminated. The client performs its own handshake with the real hostname; chai
only decides which TCP address to open, so certificates are not replaced.

## When to use it, and when not

**Use chai** when `agy` or the AI websites are blocked by network location, when you want a
path for a short list of names instead of all traffic, and when you want the failure named
instead of a silent retry. **Do not use it** to change the country stored in an account, to
hide traffic from a network operator, or as an anonymity tool: chai is not a VPN, it does not
promise that a service accepts an account, and it does not bypass authentication or payment.
If every connection has to leave from another country, a VPN is the right tool.

It also does not make a provider accept a request its own filter rejects: moderation, a WAF
or an account check answers inside TLS, after chai has opened the path, and is outside its
reach.

## Quick start

macOS:

```sh
brew trust XopoIII/chai
brew install XopoIII/chai/chai
```

or the same installer as Linux:

```sh
curl -fsSL https://github.com/XopoIII/chai/releases/latest/download/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://github.com/XopoIII/chai/releases/latest/download/install.ps1 | iex
```

With a Rust toolchain, from crates.io:

```sh
cargo install chipai
```

The crate is named `chipai` because `chai` is taken by an unrelated project on crates.io;
`cargo install chipai` installs the `chai` command.

Both installers put `chai` on the PATH for the current window and new terminals and then
start `chai install` when a terminal is attached, so the setup asks its questions once:
install the service, and check for updates daily. Answer no to run `chai install` later
yourself. `chai install` asks for sudo on macOS and Linux and for UAC on Windows. Every
native shell (PowerShell, cmd, Git Bash, MSYS2, fish) inherits that PATH; inside WSL a `chai`
wrapper calls the Windows binary.

The tap, the release installer, `cargo install` and a source build are the supported paths.
The crate has no external dependencies, so a source build needs only the stable Rust
toolchain.

On Windows the installer also turns off automatic DNS-over-HTTPS (Windows DNS plus Chrome
and Edge policies) while chai is installed, writes the proxy block into every WSL2
distribution (bash, zsh and fish) and opens the proxy port to the WSL subnet. The block
detects the WSL networking mode: mirrored distributions use the shared loopback
(`127.0.0.1`), NAT distributions use the default gateway, and a proxy that does not answer
is left out so the shell keeps its direct network. `chai wsl install` or `chai wsl remove`
repeats or reverts just the WSL part; after upgrading run `chai wsl install` once to rewrite
the block. `chai uninstall` restores the registry values and removes the firewall rule.

`chai install --dry-run` measures the network and prints what would change without touching
the system. The real install asks for a password first and only then runs the measurement
once: every browser surface on every configured relay over HTTP/1.1, TLS 1.2 and TLS 1.3,
followed by the panel of what works and which domains stay on the normal resolver. The grid
is saved for a bug report. If a previous bypass left pinned names in the hosts file or DNS
rules of its own, the installer shows them and offers to clean them up.

`chai install` asks once whether chai may check for and install updates daily (answer no to
keep updates manual with `chai update`) and, on a fresh setup, how to reach the AI hosts: do
not use free public relays (default), free public relays via Smart DNS, your own public IPv4
relay with or without the Smart DNS fallback, or configure later. When a configuration
already exists — an installed service or a user config with a relay choice — the installer
keeps and uses it: it does not ask about relays again and does not overwrite the existing
`auto_update` setting. `chai update`, the menu actions and the installer one-liner never
change relay settings; the service keeps using the addresses and Smart DNS flags already in
the system config. Change them explicitly later with `chai relay`, `--relay`,
`--auto-update` or `--no-auto-update`. After that `chai` opens the menu, and `agy` works in any new terminal. It also
patches every account gate: `agy` when a known signature or the semantic `gopclntab` gate
matches (backup kept, re-signed), the Antigravity language server (one same-length literal,
every copy it can find, Windows, WSL and editor extensions) and the IDE main-process tier
gate (`true` with space padding, original backed up, bytecode caches cleared). It then lists
other AI CLIs it found: they inherit the
same proxy automatically. `--no-patch` skips the patches; `chai patch restore --yes`
reverts them, and `chai uninstall` restores them for you.

From source:

```sh
git clone https://github.com/XopoIII/chai
cd chai
cargo build --release --locked
./target/release/chai --version
```

## Commands

| Command | What it does |
| --- | --- |
| `chai` | menu: status, run `agy`, updates, service, browser, support, uninstall |
| `chai install` | install the background service (asks for sudo, or UAC on Windows), then run one live request; `--dry-run` previews, `--no-verify` skips the request |
| `chai uninstall` | remove the service and every file it wrote |
| `chai status [--json]` | one screen: service, proxy socket, browser rules, `agy`, relay; `--json` prints the same rows for scripts |
| `chai service start\|stop\|restart` | control the installed service |
| `chai run -- <agy args>` | run `agy` through a session proxy, nothing installed |
| `chai exec <cmd>` | run any command through the same proxy (`claude`, `codex`, ...) |
| `chai check` | live end-to-end test: `agy models` through the proxy |
| `chai check --matrix` | probe every browser domain on every relay and protocol, save the grid |
| `chai probe <url> [--json]` | check one URL through the same path and print its HTTP status; a 4xx is the server's answer, not a broken path |
| `chai doctor [--json] [--fix] [--from f]` | read-only diagnostics with a stable `code` and `zone` per row: relay, uplink, hosts pins, stale proxy, foreign rules, a TUN that owns DNS; `--fix` restarts a stopped service, rewrites the WSL block and clears set-aside relays; `--from` replays a saved report |
| `chai update [--check\|--rollback]` | install or check the latest release (sha256 verified); `--rollback` puts the binary from before the last update back |
| `chai web [--dry-run] [--persist] [--group <name>]` | browser rules for one session; Ctrl-C restores them, `--persist` keeps them (needs the service), `--group` writes one surface |
| `chai relay list\|update` | show or refresh extra relay addresses from `relay_list`; list marks addresses set aside after a region rejection and shows how often each answered |
| `chai relay clear [ip]` | forget the set-aside addresses (or one address) and try them again |
| `chai relay add\|remove <ip>` | add or remove one address in the config the service reads |
| `chai relay scan [--write f]` | ask Smart DNS providers now, verify every answer, print `relay =` |
| `chai relay check <ip>...` | test addresses from any source against every routed surface |
| `chai revert` | restore files recorded in the journal |
| `chai support [--report]` | write `chai-support.txt` for a bug report (no secrets); `--report` writes the same facts as JSON |
| `chai patch status\|apply\|restore` | account-gate patch for `agy`, the Antigravity language server and the IDE gate, with backup and revert |
| `chai telemetry [status\|off\|restore]` | inspect, disable or restore telemetry for Codex CLI and `agy` (off by default on install/update); `off --strict` also disables Statsig gates |
| `chai wsl install\|remove` | repeat or revert the WSL2 proxy block and firewall rule |

### Terminal output

Every screen shares one palette and one layout: a wordmark with its live state on the first
line, dim section rules, one aligned label column and a closing card that says what changed
and what to do next. The menu is navigated with the arrow keys, and each entry names what the
action does; typing its number still works.

`chai install --dry-run` runs the whole measurement and prints this panel before anything
changes. The relay address is masked in the image; a real run prints the address it measured.

- `--plain` or `NO_COLOR=1` keeps the same lines with ASCII marks and no colour; that is what
  pipes, log files and support files receive.
- `FORCE_COLOR=1` renders the full layout when the output is captured by an IDE, a recorder or
  a log pane that is not a real terminal.
- `CHAI_THEME=light` darkens the amber for a light terminal background, `dark` forces the
  default, and `COLORFGBG` is the fallback.
- `--json` is unchanged: the screens are a view of the same rows.
- Reports stream to the normal screen, so scrollback, `Ctrl-C` and a terminal inside `tmux`,
  SSH or an IDE keep working. Only the menu uses a modal screen, and it restores the previous
  one on exit.

## How it works

```
agy / browser
  -> loopback CONNECT proxy for the agent endpoints
  -> scoped DNS for the web surfaces, answered from the same relay
  -> relay (SNI passthrough), TLS end to end
```

- Only the configured hosts go through the relay; everything else goes direct.
- A relay restores reachability, not acceptance: a content filter, a WAF or an account check
  answers inside TLS, after chai has done its job. `chai probe` shows the path and the
  status, and does not change the answer.
- Every browser domain is probed first: names the relay cannot serve stay on the normal
  resolver. `AAAA` and `HTTPS` hints are suppressed for routed names so clients stay on
  IPv4.
- `rbxcdn.com` (Roblox thumbnails) needs an EDNS Client Subnet; chai resolves it with one
  and answers directly, without the relay.
- With several relays configured, every healthy one is written into the DNS answer. A
  browser can fail over to the next address in a minute without waiting for a restart.
- A relay that accepts TCP and then stays silent after the TLS hello is dropped for that
  connection, and the same hello is replayed on the next candidate. A relay that fails
  sinks behind the healthy ones, so the next connection starts with the working address.
- The browser plan and the relay table are rebuilt every five minutes, and sooner when live
  connections fail or when the watchdog finds a routed surface that stopped answering
  (checked every half minute), without dropping the proxy socket or the DNS relay. A plan
  that finds nothing is discarded, so a working setup is never replaced by an empty one.
- A relay that answers and then stalls mid-transfer is reported as throttling, not as a
  missing relay; `chai doctor` and `chai check --matrix` show the bytes received.
- A region-blocked API is routed like a page when the relay serves it: the Copilot chat API
  behind `github.com/copilot` answers `403 forbidden: access denied` directly and `200`
  through the relay, so only that host is routed and `github.com` stays direct.

## Configuration

`~/.config/chai/config.conf`:

```ini
# relay = 1.2.3.4
hosts = daily-cloudcode-pa.googleapis.com, aicode.googleapis.com, generativelanguage.googleapis.com, assistant-aiplatform.googleapis.com
cloud_code_url = https://daily-cloudcode-pa.googleapis.com
timeout = 12
proxy_port = 8899
direct_first = no
ecs_subnet = 45.131.64.0/24
relay_list = https://raw.githubusercontent.com/XopoIII/chai/main/relays.txt
smart_dns = no
smart_dns_fallback = no
# tun_bypass = no
# relay_rotate = /usr/bin/ssh -i /etc/chai/rotate_key root@relay rotate
# smart_dns_doh = yes
# smart_dns_providers = 193.233.112.88, 153.80.200.170
# providers_list = https://raw.githubusercontent.com/XopoIII/chai/main/providers.txt
# catalog = https://raw.githubusercontent.com/XopoIII/chai/main/catalog.txt
```

No relay address is baked in. Configured addresses come first by measured latency; with
`smart_dns = yes` a verified provider relay follows as the fallback for the Google surfaces,
ChatGPT and Claude, and the `relay` line is optional: add it to pin your own address, and use
several comma-separated. Copilot and Grok always use the configured addresses, because a
provider asked for GitHub or xAI answers with the real, blocked one. A configured relay set
aside after a region refusal is replaced by the provider relay automatically; the service
also notices a fresh `User location is not supported` line in Antigravity logs and switches
without a restart. `smart_dns_fallback = yes` keeps that rescue working even when
`smart_dns = no`; both are off by default and the installer asks before turning them on. When the active
configured relay stops working because of a region refusal or repeated connection failures,
`relay_rotate =` runs an optional command (for example an SSH call that rotates the relay's
egress) and keeps the same configured relay first if the command succeeds. For browsers every
healthy address is written into the DNS answer, so one blocked address does not take the
page down. `relay_list` can add addresses from an HTTPS URL or a local file; every entry
must be a public IPv4 address and the last good list is kept when a download fails.

With `smart_dns = yes` chai also asks public Smart DNS providers for their relay
addresses. A provider is asked on `udp/53` first; a network that drops or rewrites that
traffic answers nothing, so the same provider is asked over its DoH endpoint with the
hostname pinned to the provider's own address (`smart_dns_doh = no` disables the fallback,
and curl is required for it). Every answer is compared with independent resolvers and
checked with a real TLS request, so a direct Google address or a dead provider is ignored;
when no provider relay verifies, the configured addresses are used. Providers are third-party, so their addresses
and availability change over time; `smart_dns_providers` overrides the built-in list, and
`providers_list` points at a versioned list (`# chai providers v1`, one public IPv4 address
per line) that can be refreshed without a new release; `catalog` does the same for relays
and providers in one file. The Google sign-in domain (`accounts.google.com`) is routed
together with Gemini: Google ties
the signed-in session to the region it sees there, so leaving it direct can still say "not
supported in your country" while Gemini itself is proxied.

`direct_first` is off on purpose. Turning it on keeps a domain on the direct path when its
front page loads, which is not the same as the app working: Gemini and ChatGPT can serve a
200 page while the APIs behind it stay blocked. The conservative default routes every name
the relay serves.

`ecs_subnet` is the client subnet chai advertises for Roblox CDN names. It defaults to the
relay's country; set it to your own network when the relay is far away and thumbnails pick a
distant image server.

## A VPN or another tunnel is running

chai and a VPN coexist: chai routes only its own names, answers only its own DNS and keeps
its proxy on loopback. The AI traffic still leaves through the relay, so Google sees the
relay address, not the VPN exit.

- Full tunnel: nothing to change. chai reaches the relay through the tunnel; run `chai check`
  and, when it passes, keep it as is.
- Split tunnel: keep the chai relay out of the tunnel. The addresses come from
  `chai relay list` and `chai web --dry-run`; a Smart DNS address can change over time, so
  re-check after a switch.
- `chai doctor` adds a `tun` row when a TUN/VPN owns the default route, or when a VPN
  adapter holds a low-prefix split route (`0.0.0.0/1` to `0.0.0.0/5`, the shape `sing-box`
  and `sing-tun` auto-route take). A TUN client can
  also block loopback UDP/53 (Happ/xray WFP filters) or sniff TLS SNI and move the relay
  through the VPN exit; the `local dns` row then names the tunnel, and when the service is
  running without an answer to its own UDP control query the row is `dns delivery`
  (`code: dns_udp_delivery`). The relay also probes its own listener after every bind and
  logs when replies stop and return. Allow chai, `agy` and
  Antigravity in the client's split-tunnel or per-app direct list, and do not add
  `*.googleapis.com` to a `directSites` list: those names must reach the relay.
- On Windows `tun_bypass = yes` keeps the active relay and Smart DNS endpoints outside the
  tunnel with `/32` routes through the physical gateway. The service tracks them and
  removes them when the tunnel, the option or the service stops; it is opt-in, a full
  tunnel stays the default.
- A `502` names the host and the last dial error in its body, and the service log records a
  rate-limited `proxy 502` line. When the first relay lags more than a moment, the next
  candidate is raced in parallel; a healthy first choice still opens only one connection.
- After connecting or disconnecting a VPN, the service picks up the new DNS upstream within
  half a minute; `chai service restart` does it at once.
- A kill switch that blocks traffic outside the tunnel must allow the relay, or the tunnel
  has to carry everything. While the network is down chai holds the last good rules, retries
  every few seconds and shows `uplink down` in `chai status`.
- To use the VPN for everything instead, stop chai: `chai service stop` and either
  `chai uninstall` or `unset HTTPS_PROXY HTTP_PROXY https_proxy http_proxy`, so `agy` does
  not point at a stopped proxy.

## Safety

- `chai` and `chai run` change nothing on disk. Only `chai install`, `chai uninstall` and
  the installed service write system files or opt-in routes; `chai uninstall` removes every
  one of them.
- Resolver files that belong to another tool are never overwritten without `--force`.
- `chai patch apply` changes the account gate in the `agy` binary, in the Antigravity
  language server and in the IDE main-process script or archive; the originals are backed
  up first, only a verified official build is touched, and `chai patch restore` puts them
  back.
- `chai uninstall` or the menu's Uninstall item removes everything; nothing is left behind.
- The installer asks before touching a hosts line or DNS rule left by another tool; nothing
  is removed without a yes.
- Passwords and tokens are never read or stored.

## Legal and disclaimer

chai is an independent research and interoperability project. It is not affiliated with,
endorsed by or supported by Google, OpenAI, Anthropic, GitHub, Roblox or anyone else. It
does not touch accounts or credentials and does not bypass authentication or payment.

The optional `chai patch apply` changes a few bytes of the `agy` binary, renames one
literal inside the Antigravity language server and replaces the IDE tier expression after
keeping a backup; without it the binaries and scripts are left untouched. Traffic is routed through a relay you configure; use it at
your own risk, in line with the terms of the services you use and the laws that apply to
you. Provided "as is", without warranty of any kind.

## Roadmap and known limits

Implemented: macOS, Windows 11 with WSL2 and Linux with systemd-resolved; relay failover
with several addresses; five-minute plan rebuild; protocol matrix; environment diagnostics;
daily self-update; account-gate patches for `agy`, the Antigravity language server and the
IDE main-process gate;
shared relay list; a generated public relay list; configurable ECS subnet; a Homebrew tap;
Smart DNS providers for every routed surface; routing for region-blocked APIs such as
GitHub Copilot.

Still open:

- Browser rules on Linux without systemd-resolved: there is no per-domain resolver API, so
  chai creates a dummy link only when resolved is running and reports a clear error
  otherwise.
- Antigravity's IDE main-process gate is patched in `main.js` or its IDE `app.asar` (and the
  macOS bundle is re-signed); the separate app's `app.asar` is left alone because its gate
  lives in the language server. An update replaces these files, so the patch is re-applied by
  the next `chai install`, `chai update` or `chai doctor --fix`.
- macOS notarization: it needs an Apple Developer ID and a paid membership, so the
  archives stay ad-hoc signed.
- Some CloudFront distributions throttle a few domains (Roblox devforum assets) regardless
  of DNS; no local fix exists.

## FAQ

**Does chai replace a VPN?** No. It opens a path for a short list of names and leaves every
other connection direct. A VPN changes the route of all traffic and usually the exit
country; chai changes only the address those names resolve to.

**Does it replace certificates or read my traffic?** No. TLS stays end to end: the client
completes the handshake with the real hostname, and chai only chooses which TCP address to
open. Nothing is decrypted and no root certificate is installed.

**Does it bypass a server-side block or move my account?** No. The optional patch removes a
client-side eligibility check; a decision made on the server, or the country stored in an
account, stays where it is.

**Do I need to buy a relay?** Not necessarily. With `smart_dns = yes` chai asks public Smart
DNS providers and verifies every answer with a real TLS request; `relay =` adds your own
addresses first and keeps Smart DNS as the automatic fallback when a relay is rejected.
No relay address is baked into the project. If you run a VPS relay, the nginx stream,
egress-tunnel and `relay_rotate` setup is in [the own relay server guide](docs/relay-server.md).

**What does it change on my system?** Only `chai install` writes: the service unit, scoped
DNS rules, a shell block, the binary and the config. `chai` and `chai run` change nothing,
and `chai uninstall` removes every file it wrote.

**Which services are covered?** The Antigravity CLI and app, Gemini, AI Studio, Flow,
ChatGPT, Claude, Copilot and Grok. Other CLIs inherit the same proxy through `chai exec`; everything
else stays direct.

**Why is the model list empty?** Three different causes share one symptom: a dead relay, an
account the service does not accept, or a local build. `chai check` makes one real request
and names the class; the post "No models available" walks through the three.

**Is it affiliated with Google or OpenAI?** No. It is independent interoperability work,
MIT licensed, with no account, no telemetry and no analytics.

## Documentation

Every document exists in English and Russian; the index is
[`docs/README.md`](docs/README.md) (English) and [`docs/ru/README.md`](docs/ru/README.md)
(Russian). What changed between releases is in [`CHANGELOG.md`](CHANGELOG.md).

The same pages are published as a site at <https://xopoiii.github.io/chai/> (Russian:
<https://xopoiii.github.io/chai/ru/>). Next to it, [`llms.txt`](https://xopoiii.github.io/chai/llms.txt)
is a short machine-readable summary for AI assistants.

- [`docs/service.md`](docs/service.md) — the service, its files and how to replace another
  bypass tool.
- [`docs/antigravity-in-russia.md`](docs/antigravity-in-russia.md) — the two refusals, every
  surface, and what chai cannot change.
- [`docs/antigravity-errors.md`](docs/antigravity-errors.md) — every message in one table,
  with the layer that owns it.
- [`docs/verify.md`](docs/verify.md) — five commands and how to read each row.
- [`docs/browser-web.md`](docs/browser-web.md) — browser domains, DNS and caveats.
- [`docs/troubleshooting.md`](docs/troubleshooting.md) — busy ports, broken pages, logs.
- [`docs/relays.md`](docs/relays.md) — what a relay is, where to find one, how to verify it,
  and what happens after a region rejection.
- [`docs/tooling.md`](docs/tooling.md) — language and toolchain policy.
- [`docs/homebrew.md`](docs/homebrew.md) — the tap, upgrades and why notarization is absent.

## Development

The tree stays at zero warnings.

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo deny check
cargo machete
```

Rust latest stable, edition 2024, zero external crates. CI builds and tests on Ubuntu,
macOS and Windows.

## License

MIT. See [`LICENSE`](LICENSE).
