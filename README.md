# chai

One command for Google Antigravity CLI (`agy`) and the AI websites, in a region-locked
network. A menu, a background service and a session proxy. No VPN.

`chai install` puts a small system service in place: it starts at boot, keeps the loopback
proxy alive, and on macOS also serves scoped DNS for Gemini, ChatGPT and Claude. Close the
terminal and it keeps working. `chai` on its own opens a menu with status, updates and a
full uninstall.

macOS, Linux and Windows.

## Why

Antigravity checks the client region and the server checks the IP. Existing tools either
rewrite system DNS and leave a daemon behind with no way back, or patch the binary and
break on the next update. chai does neither blindly: everything it installs is journaled,
visible in the menu, and removed by one command.

## How it works

```
chai (menu)
  1 run agy        session proxy, nothing installed
  2 status         what works right now
  3 updates        GitHub release, checksum, replace, restart
  4 service        start/stop the background relay
  5 install        launchd/systemd/schtasks + shell block
  ...
  9 uninstall      stop, restore resolver files, remove every file
```

The proxy is a loopback HTTP CONNECT proxy. TLS is never terminated: the client performs
its own handshake with the real hostname and chai only picks the TCP address, so
certificates are not replaced and the relay sees ciphertext.

```
daily-cloudcode-pa.googleapis.com -> relay
aicode.googleapis.com             -> relay
generativelanguage.googleapis.com -> relay
every other host                  -> direct
```

The background service also writes per-domain DNS rules (macOS `/etc/resolver`, Windows
NRPT) for the Gemini, Antigravity, ChatGPT and Claude domains, so the browser uses the
relay too. Every domain
is probed first: only the names the relay actually serves are routed, and the rest stay on
the normal resolver. `AAAA` and `HTTPS` hints are suppressed for routed names, which keeps
clients on the IPv4 relay instead of the blocked native address.

## Moving off another bypass

chai can be installed next to the tool you use today; nothing is overwritten. When you are
ready, turn the old tool off with its own uninstaller. Port 53 becomes free, chai's DNS
relay binds it within 30 seconds, and `chai doctor` stops reporting leftovers. The full
sequence is in [`docs/service.md`](docs/service.md#replacing-another-bypass-tool).

## Requirements

- `agy` in `PATH` (Antigravity CLI).
- `curl` in `PATH` (relay health checks and updates; present on macOS, most Linux systems
  and Windows 10+).
- Rust 1.100+ to build from source; no runtime dependency beyond the two above.

## Install

From a release:

```sh
curl -fsSL https://github.com/XopoIII/chai/releases/latest/download/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://github.com/XopoIII/chai/releases/latest/download/install.ps1 | iex
```

From source:

```sh
git clone https://github.com/XopoIII/chai
cd chai
cargo build --release --locked
./target/release/chai --version
```

## Usage

```sh
chai                      # the menu
chai install              # background service, starts at boot (asks for sudo)
chai uninstall            # full removal: service, resolver rules, shell block, files
chai status               # one panel: service, proxy, browser, agy, relay
chai support              # chai-support.txt for a bug report (no secrets)
chai update [--check]     # check GitHub and install the newest release
chai service status       # launchd/systemd/schtasks state
chai service start        # start without rewriting the unit
chai service stop
chai service restart
chai run -- -p "hello"    # agy through a session proxy, nothing installed
chai exec claude          # any command through the same proxy
chai exec codex --help
chai -- --model gemini-4-neon-low
chai doctor               # read-only diagnostics
chai doctor --json
chai check                # run agy models through the proxy, end to end
chai check --json
chai web                  # browser access for one session; Ctrl-C restores it
chai web --dry-run        # validate relays and DNS without changing anything
chai revert               # restore files recorded in the journal
chai patch                # inspect the agy binary, its hash and backups
chai patch backup         # keep a copy before any manual patch
chai patch restore --yes  # restore the newest backup after closing agy
chai proxy                # run only the proxy (debugging)
```

`chai exec` is the generic path: the child gets `HTTPS_PROXY`, `HTTP_PROXY`,
`NO_PROXY` and `CLOUD_CODE_URL`, and pinned hosts go through the relay while everything
else stays direct. Any CLI that honours the proxy variables works.

The background service, its files and its logs are described in
[`docs/service.md`](docs/service.md). Browser requirements and caveats are in
[`docs/browser-web.md`](docs/browser-web.md). Common failures are covered in
[`docs/troubleshooting.md`](docs/troubleshooting.md).

## Configuration

`~/.config/chai/config.conf` (Windows: `%APPDATA%\chai\config.conf`):

```ini
relay = 45.131.64.204
hosts = daily-cloudcode-pa.googleapis.com, aicode.googleapis.com, generativelanguage.googleapis.com
cloud_code_url = https://daily-cloudcode-pa.googleapis.com
timeout = 12
proxy_port = 8899
```

Several relays may be comma-separated. The fastest healthy one is used first; if a relay
dies mid-session, the proxy tries the next one. `chai install` copies this file to the
system location the service reads.

## Safety

- `chai` and `chai run` change nothing on disk;
- only `chai install` writes system files, and every change is journaled;
- `chai uninstall` removes the service, the resolver rules, the shell block and the files;
- `CLOUD_CODE_URL` in the shell is not rewritten, and the shell block only adds proxy
  variables between its own markers;
- resolver files that belong to another tool are never overwritten without `--force`;
- passwords and tokens are never read or stored.

## Version policy

- Rust is the **latest stable**, pinned through `rust-toolchain.toml`.
- Rust **edition 2024**.
- **Zero external crates**: only the standard library, so there is nothing to age out.
- If a Go tool is ever added, it targets the **latest Go release, currently 1.27.4**; see
  `docs/tooling.md`.
- CI builds and tests on Ubuntu, macOS and Windows.

## Development gates

The tree stays at zero warnings.

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo deny check
cargo machete
sh scripts/check-file-size.sh
sh scripts/check-english.sh
```

Git hooks: `lefthook install`. AI assistant files and agent instructions are excluded from
the repository; see `.gitignore.ai` and `scripts/install-ai-excludes.sh`.

## License

MIT. See `LICENSE`.
