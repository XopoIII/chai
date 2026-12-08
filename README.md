# chai

One command that runs Google Antigravity CLI (`agy`) through a session-only egress proxy.

No system VPN. No edits to `/etc/hosts`, `/etc/resolver` or `~/.zshenv`. No background
service. `chai` starts a loopback proxy, points only the `agy` child process at it, stays in
the foreground, and disappears when the session ends.

macOS, Linux and Windows.

## Why

Antigravity checks the client region and the server checks the IP. Existing tools either
rewrite system DNS and leave a daemon behind, or patch the binary and break on the next
update. `chai` avoids both: it changes nothing outside its own process tree, and the relay
choice lives only as long as the terminal.

## How it works

```
chai
  preflight: agy, curl, config, journal
  pick a live relay (TLS check through curl --resolve)
  loopback CONNECT proxy on 127.0.0.1:<port>
      daily-cloudcode-pa.googleapis.com -> relay
      aicode.googleapis.com             -> relay
      generativelanguage.googleapis.com -> relay
      every other host                  -> direct
  environment for agy: HTTP(S)_PROXY, ALL_PROXY, NO_PROXY, CLOUD_CODE_URL
  agy in the same terminal
  exit: proxy stopped
```

TLS is never terminated. The client performs its own handshake with the real hostname and
`chai` only picks the TCP address, so certificates are not replaced and the relay sees
ciphertext.

## Requirements

- `agy` in `PATH` (Antigravity CLI).
- `curl` in `PATH` (used for relay health checks; present on macOS, most Linux systems and
  Windows 10+).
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
chai                      # check, start the proxy, run agy
chai -- -p "hello"        # pass arguments to agy
chai -- --model gemini-4-neon-low
chai doctor               # read-only diagnostics
chai doctor --json
chai check                # run agy models through the proxy, end to end
chai check --json
chai revert               # restore files recorded in the journal
chai patch                # inspect the agy binary, its hash and backups
chai patch backup         # keep a copy before any manual patch
chai patch restore --yes  # restore the newest backup after closing agy
chai web                  # browser access for Gemini, ChatGPT and Claude
chai web --dry-run        # validate relays and DNS without changing anything
chai proxy                # run only the proxy (debugging)
```

## Configuration

`~/.config/chai/config.conf` (Windows: `%APPDATA%\chai\config.conf`):

```ini
relay = 45.131.64.204
hosts = daily-cloudcode-pa.googleapis.com, aicode.googleapis.com, generativelanguage.googleapis.com
cloud_code_url = https://daily-cloudcode-pa.googleapis.com
timeout = 12
```

Several relays may be comma-separated. The fastest healthy one is used first; if a relay
dies mid-session, the proxy tries the next one.

## Safety

- system files are not changed;
- `CLOUD_CODE_URL` in the shell is not rewritten; it is set only for the child process when
  the shell does not define it;
- the change journal lives in `~/.local/share/chai/journal.tsv`;
- `chai revert` restores every recorded file;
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

Browser access to Gemini, ChatGPT and Claude needs resolver-level rules; the plan and the
requirements are in `docs/browser-web.md`.

## License

MIT. See `LICENSE`.
