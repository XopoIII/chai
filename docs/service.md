# The background service

English · [Russian](ru/service.md)

`chai install` turns the session-only tool into a small system service. After one install
there is nothing to keep open: the proxy and, on macOS, the scoped DNS relay start at boot,
survive logouts and keep working after the terminal is closed.

```
chai                    # the menu
chai install            # one-time setup, asks for sudo or UAC
chai status             # what works right now
chai update             # check GitHub and install the newest release
chai uninstall          # remove the service and every file it wrote
```

## What the installer does

1. asks once about the background service, daily updates and the relay path on a fresh
   setup: do not use free public relays (default), free public relays via Smart DNS, your
   own public IPv4 relay with or without the Smart DNS fallback, or configure later. When a
   configuration already exists — an installed service or a user config with a relay choice
   — the installer keeps and uses it without asking about relays or rewriting the existing
   `auto_update` setting; `--relay`, `--auto-update` and `--no-auto-update` still override
   explicitly;
2. asks for a password, then copies the binary, the config, the unit and starts the service;
3. measures the network once in the user's context: protocol matrix per surface, the routing
   plan, throttled domains and anything in the environment that needs attention;
4. patches `agy` when a known signature matches, lists other AI CLIs, and runs one real
   request through the proxy, so "installed" is never reported as "works"; `--no-verify`
   skips that last step;
5. reports `done`.

`chai install --dry-run` runs steps 1 and 3 and stops before the password, so the checks can
be previewed without changing anything.

## What the service runs

```
chai service run
  relay check (TLS handshake through every configured relay, in parallel)
  loopback CONNECT proxy on 127.0.0.1:<proxy_port>   # default 8899
  macOS only: scoped DNS relay on 127.0.0.1:53
  scoped browser rules: /etc/resolver on macOS, NRPT on Windows, systemd-resolved on Linux
  rules for Gemini, Flow, Antigravity, ChatGPT, Claude, Copilot and Grok domains
  routing check in a worker thread, every five minutes
  sleeps, re-checks, restarts the DNS relay if port 53 was busy
```

The proxy is the same one used by the session mode. TLS is never terminated: the client
performs its own handshake and chai only decides which TCP address to open.

The browsing plan is rebuilt every five minutes on a separate thread with a hard budget, so
a slow or dead relay never stalls the service loop. A finished plan replaces the DNS table
in place; an empty plan is thrown away and the previous rules keep serving.

## Relays

`relay =` accepts a comma-separated list.

- The CLI proxy orders the healthy relays by measured latency and retries the next address
  when a connection fails.
- Browser answers carry every healthy relay for that domain, up to four, so a browser can
  fail over on its own.
- A relay that answers and then stalls mid-transfer is reported as throttling, not as a
  missing relay: `chai doctor` names it, and the plan says how many domains behaved that
  way.
- The service watches Antigravity logs every five seconds. A fresh location refusal runs
  `relay_rotate =` when configured; if it succeeds the configured relay stays first,
  otherwise the relay is set aside and the proxy pins and scoped DNS rules are rebuilt
  through Smart DNS without a restart. `smart_dns_fallback = yes` enables that fallback
  even when `smart_dns = no`; both are off by default. A fresh install asks before turning
  them on, while an existing configuration is kept as it is. Two failed connections through
  the active configured relay also trigger `relay_rotate =` with a 20 second cooldown. The
  server side of that rotation is described in
  [Running your own relay server](relay-server.md).
- `relay_list` in the config points at an HTTPS URL or a local file with extra addresses.
  `chai relay update` refreshes it, `chai relay list` shows the merged set, and `chai install`
  refreshes it into the system state directory. Entries must be public IPv4 addresses, so a
  malformed list cannot point the service at a loopback or LAN address. The repository
  publishes a generated list at `relays.txt`; `docs/relays.md` explains where the addresses
  come from and how to verify a candidate.
- `chai relay scan` asks the Smart DNS providers for every routed surface and verifies each
  answer now; `--write <path>` saves the result in the `relay_list` format. `chai relay check
  <ip>...` tests addresses found anywhere (another provider, a public list, your own VPS)
  against all six surfaces.

## Where the files go

| Item | macOS | Linux | Windows |
| --- | --- | --- | --- |
| Binary | `/usr/local/bin/chai` | `/usr/local/bin/chai` | `%ProgramData%\chai\chai.exe` |
| Config | `/usr/local/etc/chai/config.conf` | `/etc/chai/config.conf` | `%ProgramData%\chai\config.conf` |
| State | `/usr/local/var/chai` | `/var/lib/chai` | `%ProgramData%\chai\data` |
| Log | `/usr/local/var/log/chai.log` | `journalctl -u chai` | `%ProgramData%\chai\data\chai.log` |
| Unit | `/Library/LaunchDaemons/dev.chai.daemon.plist` | `/etc/systemd/system/chai.service` | `schtasks` task `chai` |
| Shell | `~/.zshenv` managed block | `~/.zshenv` managed block | PowerShell profile managed block |

With a known byte signature the installer also patches the Antigravity CLI eligibility flag
(backup kept, ad hoc re-signed) and restores the original binary on `chai uninstall`.
`--no-patch` leaves the binary untouched.

`chai install` copies the configuration once; later edits to the user config are not
picked up automatically. An existing system config is kept, including its relay and
`auto_update` choices. Edit the system copy and run `chai service restart`.
`chai status` compares the two and shows a warning when they differ.

## The shell block

For `agy` to use the service without typing `chai` first, the installer adds one marked
block to every shell it finds: `~/.zshenv` (zsh), `~/.config/fish/config.fish` (fish) and
`~/.bash_profile` (bash). On Windows it writes the block in PowerShell syntax to
`Documents\PowerShell\Microsoft.PowerShell_profile.ps1` (PowerShell 7) and
`Documents\WindowsPowerShell\Microsoft.PowerShell_profile.ps1` (Windows PowerShell 5.1).

```sh
# >>> chai >>>
export DO_NOT_TRACK="1"
export DISABLE_TELEMETRY="1"
export DISABLE_ERROR_REPORTING="1"
export OTEL_SDK_DISABLED="true"
export ANTIGRAVITY_DISABLE_TELEMETRY="1"
export HTTPS_PROXY="http://127.0.0.1:8899"
...
# <<< chai <<<
```

The Windows block uses `$env:HTTPS_PROXY` and the other proxy variables, and probes
`127.0.0.1:8899` with a short `TcpClient` connect before exporting them unless
`fail_closed = yes` is set. Open a new PowerShell window after `chai install` or `chai
update` so the block applies.

The block is idempotent: reinstalling replaces it instead of adding a second copy. The
`chai uninstall` path removes exactly the block and leaves the rest of the file untouched.
The telemetry exports stay outside the proxy liveness check, so they are set even when
the proxy is down; see [telemetry](telemetry.md) for the Codex-side config chai applies by
default on install and update.

## Browser access

On macOS the service writes `/etc/resolver` rules, on Windows NRPT rules and on Linux a
dummy link with systemd-resolved routing domains, for the same browser domains as `chai web`
including the Antigravity CLI endpoints, and answers their A queries from the relay. `AAAA` and `HTTPS` hints are suppressed so nothing resolves to the
blocked native address. Every other name is forwarded to the resolver
that was active before chai started. Secure DNS (DoH) in the browser must stay off; HTTP/3
needs relay support.

Resolver files that belong to another tool are left alone and reported in the log. chai
never overwrites them without `chai web --force`.

## Secure DNS on Windows

NRPT is only consulted when nothing bypasses the system resolver. `chai install` sets
`EnableAutoDoh=0` for the DNS client and `DnsOverHttpsMode=off` policies for Chrome and
Edge (only for browsers that are installed), journaling the previous values under
`%ProgramData%\chai\data\registry.tsv`. `chai uninstall` puts them back or deletes the
values that did not exist before. Restart the browsers once after installing.

## Windows and WSL2

The address a distribution must use depends on the WSL networking mode:

- `networkingMode=NAT` (the default): WSL2 runs in its own virtual network, so the Windows
  host is the default gateway (`ip route show default`). The service listens on all
  interfaces but accepts only loopback and the `172.16.0.0/12` range, and `chai install`
  adds one firewall rule for the proxy port scoped to that range.
- `networkingMode=mirrored` (`.wslconfig`): the distribution shares the Windows loopback, so
  `127.0.0.1` is the host and the default gateway is the LAN router. Using the gateway here
  points every program at a port nothing listens on, which surfaces as `ECONNREFUSED` in
  tools such as `opencode` or `git`.

The block written to `~/.bashrc`, `~/.zshrc`, `~/.profile` and
`~/.config/fish/config.fish` (when present) decides at shell start:

```sh
if [ "$(wslinfo --networking-mode 2>/dev/null)" = mirrored ]; then
  chai_host=127.0.0.1
else
  chai_host="$(ip route show default 2>/dev/null | awk '{print $3}')"
fi
```

The proxy URL carries credentials: `chai install` writes a token into the system config,
and the block embeds it as `http://chai:<token>@host:port`. A peer that reaches the port
over an interface must present that token; loopback never needs it. The token is what
keeps the WSL range from doubling as an open proxy for the rest of the subnet, so a
distribution whose block predates it gets `407 Proxy Authentication Required` until
`chai wsl install` runs again.

It then probes the proxy port and tries the other candidate before exporting anything. If
nothing answers, the block leaves the shell direct instead of breaking every program in the
distribution. The port and `CLOUD_CODE_URL` come from the installed config, and the
installer reports the address the probe found:

```
[ ok ] wsl Ubuntu: proxy block written, proxy 127.0.0.1:8899 answers
```

Reinstalling rewrites the block in place, so after upgrading to a release that changes it
run `chai wsl install` once; the daily auto-update replaces only the binary. `chai wsl
remove` deletes the block and the firewall rule.

Only running distributions are touched by default. Reading `\\wsl.localhost` or running a
command through `wsl.exe -d` starts a stopped distribution, so `chai install`, `chai update`,
`chai doctor`, `chai patch` and `chai wsl install|remove` name stopped distributions as
skipped instead of waking them. `chai wsl install --all` or `CHAI_WSL_INCLUDE_STOPPED=1`
includes them when you do want them configured, and starts them once.

## Replacing another bypass tool

chai can run next to the tool you already use, then take over once that tool is gone.

1. `chai install` while the old tool still works. Its DNS relay owns port 53, so chai
   only starts the proxy part for now.
2. Open a new terminal and run `agy models`. It now goes through chai's proxy.
3. Turn the old tool off with **its own menu or uninstaller**. Do not delete files by hand:
   well-made tools restore `/etc/hosts`, `/etc/resolver` and the shell profile themselves.
4. Within 30 seconds chai's DNS relay binds port 53 and writes its resolver rules;
   `chai status` shows the browser domain count.
5. Open Gemini, Flow, AI Studio, ChatGPT, Claude, Copilot or Grok in the browser.
6. `chai doctor` should no longer show an `other tools` row. If it still reports pinned
   names in `/etc/hosts`, remove those lines — they shadow chai's resolver rules.
7. Delete the old tool's folder and repository when the browser works.

## Port 53 is busy

Another DNS relay (for example a previous bypass tool) may already hold `127.0.0.1:53`.
The service stays up anyway: the proxy part works immediately, the DNS part retries every
30 seconds and writes resolver rules as soon as the port becomes free. The log names the
owner of the port:

```sh
lsof -nP -iUDP:53
```

Stop the other relay and the browser part comes up by itself within half a minute.

## Updates

`chai update --check` asks GitHub for the newest tag. `chai update` downloads the archive,
verifies `checksums.txt` with the built-in SHA-256, extracts it, replaces the installed
binary and restarts the service. It leaves the relay configuration and `auto_update` setting
untouched, so the service keeps using the chosen relay addresses and Smart DNS flags. The
binary being replaced is kept next to the target, so
`chai update --rollback` puts it back if the new version does not start. The installed
binary is owned by root, so the command asks for sudo itself (UAC on Windows).

When `auto_update = yes` is set in the system config, the service checks once a day, verifies
the archive with the built-in SHA-256, replaces its own binary and restarts itself through
the service manager. The check time is stored in the state directory, so restarts do not
trigger extra downloads.

With `auto_update = no` the service still checks hourly (when the cached answer is older
than six hours) and only logs that a new version exists; `chai update` installs it manually.

## Health checks

- `chai status` opens a TCP connection to the configured proxy port, so "running" means the
  socket really accepts connections, not just that launchd loaded the unit. `chai status
  --json` prints the same rows as one object, for scripts and remote checks.
- After writing resolver rules the service runs `scutil --dns` and logs whether the system
  picked up the `127.0.0.1` nameserver for an anchor domain.
- `chai doctor` asks `127.0.0.1:53` for an Antigravity host when rules are present, probes
  every relay in parallel and adds an `uplink` row when none answers: that row separates a
  blocked relay from an offline machine.
- The launchd log is truncated at service start once it passes 1 MB.

## Full removal

`chai uninstall` (the menu's Uninstall item) is the complete path:

1. stops and unloads the service, removes its unit;
2. restores every `/etc/resolver` file chai changed;
3. removes the marked block from the shell startup files, including the PowerShell profiles on Windows;
4. removes the installed binary, the system config, state and log.

Nothing is left behind and no reboot is needed. The menu asks for confirmation; `--yes`
skips the prompt.
