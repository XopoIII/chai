# Troubleshooting

English · [Russian](ru/troubleshooting.md)

Start with two commands; between them they answer most questions.

```sh
chipai status     # service, proxy socket, browser rules, agy, relay
chipai doctor     # deeper, read-only; also reports foreign tools
```

If something is still wrong, `chipai support` writes `chipai-support.txt` with the status, the
doctor output, the environment (proxy values redacted) and the end of the service log.

## The browser part waits forever

`chipai status` shows `browser  no rules yet` and the log repeats
`127.0.0.1:53 is busy`.

Something else owns the DNS port. Find it:

```sh
sudo lsof -nP -iUDP:53
```

Common owners are another bypass tool, a DNS filter or a VPN client. Stop that tool. chipai
retries every 30 seconds and writes its rules as soon as the port is free; nothing needs to
be restarted.

## The resolver answers a private address

`chipai doctor` prints

```
[fail] dns substituted  the resolver answered 10.10.34.5 for gemini.google.com: ...
```

A public name cannot resolve to a private address. A filtering resolver answers with one on
purpose, and the client then tries to connect to a dead address; every relay probe fails at
the next step with an error that names nothing. `10.10.34.x` is the signature some national
filters use, `0.0.0.0` is a sinkhole, and `198.18.x.x` belongs to a fake-IP tunnel.

Ask the same name twice and compare:

```sh
nslookup gemini.google.com          # what the machine sees
nslookup gemini.google.com 1.1.1.1  # what an unfiltered resolver answers
```

If the first answer is private and the second is public, the substitution is local: turn off
the DNS filter, the stub resolver or the VPN's DNS interception, then run `chipai doctor`
again. chipai itself never answers a routed name with a private address.

## The proxy port is taken

The default is `8899`. If another program owns it, the service logs
`cannot bind 127.0.0.1:8899`. Change `proxy_port` in
`/usr/local/etc/chipai/config.conf` (macOS), `/etc/chipai/config.conf` (Linux) or
`%ProgramData%\chipai\config.conf` (Windows), then:

```sh
chipai service restart
```

The shell block in `~/.zshenv` still exports the old port; run `chipai install` again to
rewrite it.

## WSL has no network after installing

Every HTTPS tool in the distribution fails at once (`ECONNREFUSED`, a timeout, or
`opencode update` cannot reach the version server), while the same URL works on Windows.
Check what the shell exports and how the distribution sees the host:

```sh
echo "$HTTPS_PROXY"
wslinfo --networking-mode
ip route show default
```

- In `mirrored` mode the host is `127.0.0.1`; the default gateway is the LAN router.
- In `NAT` mode the host is the default gateway; `127.0.0.1` is the distribution itself.

Then ask the proxy itself:

```sh
curl -x "$HTTPS_PROXY" -sS -o /dev/null -w '%{http_code}\n' https://github.com/
```

`000` with `Could not connect` means nothing listens on that address. Run `chipai wsl install`
to rewrite the block for the current networking mode; it probes the proxy and falls back to
the other host, and leaves the shell direct when neither answers. Open a new shell
afterwards. Blocks written by releases before 0.17.2 always used the default gateway and
need this one-time rewrite.

If the block is current but the proxy is down, `chipai service start` brings it back; the
block deliberately leaves the shell direct while nothing answers, so a new terminal is
enough once the service is up.

## `chipai status` says the model never answered

Rows that are green only prove that the service and the relay are alive. The
`model` row is the only one backed by a real request: `chipai check` runs
`agy models` through the proxy and records the result.

```sh
chipai check          # runs the real request and updates the row
chipai status         # model  answered 5 min ago · 12 models
```

The check also prints the relay that carried the request and, in `--json`, adds
`"relay":"45.91.138.24"` next to the failure class. That is the one line a
support report needs to separate "the account is fine, this address is not".

When the row is missing after a successful check, the state directory is not
writable or the service runs under another account. `chipai doctor` prints the
config and state paths it uses.

## Two `agy` builds are installed

`chipai doctor` lists them as `agy installs` when it finds more than one. The
first one in `PATH` is the one that runs and the one a patch would touch; the
other is invisible until a check runs it. Remove the extra copy or put the
wanted directory first in `PATH`. `chipai status --verbose` shows the full path of
the build in effect.

## The server rejects the relay's region

`chipai check` reports `the server rejected the region; this relay cannot be used`, or the
JSON has `"class":"region"`. That relay passes every TLS test but leaves from a country the
API does not serve, so Google answers its traffic with
`400 User location is not supported` (`FAILED_PRECONDITION`).

chipai sets the addresses that carried the request aside for 30 minutes. `chipai check`
retries once by itself with the next address, so a single rejection usually ends with a
working attempt. The next `chipai check`, plan or service start uses the remaining ones:

```sh
chipai relay list          # the set-aside addresses are marked
chipai check               # uses the next relay
chipai relay clear         # forget the marks and try them again
```

The mark is state, not a ban: it expires on its own, and `chipai uninstall` removes the file
together with everything else.

`chipai check --json` also names the failure class: `region`, `quota`, `auth`, `timeout`,
`unpatched` or `http`. A support bundle built from it separates a wrong relay from a wrong
local build without reading the raw answer.

## The provider rejects the request body

A request ends with HTTP 400 and a body like
`{"error":{"code":"content-blocked","message":"content-blocked (request id: ...)"}}`, or with
HTTP 500 and `sensitive_words_detected`. The `request id` belongs to the provider, not to
chipai.

Those answers come from the provider's own content filter or WAF, inside TLS and before the
model runs. chipai only opens the TCP path and never sees the body, so no relay address and no
retry changes this answer. It is the provider refusing the payload, not the network refusing
the provider.

A raw tool result is the usual trigger: a list of URLs, a base64 blob, a minified file. What
helps is to summarize or drop that output before it enters the context, or to switch the
model or the provider. Repeating the identical request is deterministic and only spends
time.

To separate "the path is broken" from "the server answered", probe the host:

```sh
chipai probe https://example.com/v1/models
chipai probe https://example.com/v1/models --json
```

Any HTTP status proves the path: a 401 or a 403 is the server's answer, not a relay failure.
`chipai probe` prints the status, time and size, discards the body, and drops the userinfo and
the query from the URL before it shows it. A local adapter that terminates TLS can log the
rejected request and its `request id`; chipai deliberately does not terminate TLS, which is
why it names the boundary instead.

## `agy` says the account is not available in this location

That message comes from the client after `loadCodeAssist` returns an ineligible flag. It is
an account-level check, not DNS. `chipai patch apply` flips that one client-side flag, keeps
a backup of the original binary and re-signs it; `chipai patch restore --yes` puts the
original bytes back. `agy` updates replace the binary, so re-apply after a major update and
check with `chipai patch status`.

## The Antigravity app says "this account is not eligible"

The sign-in worked and Google answered `ineligible` from `loadCodeAssist`; the app then shows
"not currently available in your location". This is not a network or relay problem:
eligibility is decided by the country on the Google account, not by the IP the request came
from.

- `chipai patch apply` (also run by `chipai install`) removes the client-side gate in every
  Antigravity language server it finds, including the one inside WSL, so the onboarding
  continues with the same account. Restart the app after the patch. If it still refuses,
  the restriction is server-side and only a different account helps.
- The Antigravity FAQ lists the supported countries and territories. Russia is not on it;
  Kazakhstan, Armenia, Georgia, Ukraine (supported territories) and the rest of the list are.
- Open the Google Terms of Service page while signed in: the country version shown there is
  the one Antigravity checks. If it is wrong, use the region-change request linked from the
  same FAQ page.
- A relay in a supported country does not help while the account still says Russia. Moving
  the account, or using an account created in a supported country, is the fix.
- `chipai` routes `cloudcode-pa.googleapis.com`, so the request itself succeeds; that is why
  the error changed from a TLS timeout to this clear answer.

## `agy` fails with the service installed

Check the order of events:

```sh
chipai status
chipai check          # live: runs agy models through the proxy
chipai doctor --fix   # restarts a stopped service and rewrites the WSL block
```

`chipai doctor --fix` also clears the set-aside relay list, puts back the last
configuration that produced a successful `chipai check` when the current file has
no relay path at all, and comments out foreign hosts pins while removing foreign
DNS rules. The hosts file is backed up in the journal, so `chipai revert` undoes
that.

- `proxy  not listening on 127.0.0.1:8899` means the service is installed but the proxy
  is down: `chipai service restart`.
- `relay` failing means the network or the relay is down; the service retries and rebuilds
  the routing table every five minutes, and sooner when live connections report a failure
  or when a routed browser surface stops answering the watchdog (checked every half
  minute). A relay that accepts TCP and then never answers the TLS hello is dropped for
  that connection and the next candidate is tried, so one silent address does not stall a
  request.
- On Linux the browser rules need `systemd-resolved`; `systemctl status systemd-resolved`
  shows whether it runs. Without it chipai refuses to edit `/etc/resolv.conf` and says so.
- `chipai install --dry-run` repeats the installer's own measurement without touching the
  system, which is the quickest way to see whether the relay is the problem.
- `chipai check --matrix` shows which protocol each domain answers on each relay. `n/a` means
  the local curl build has no flag for that protocol, not that the relay refused it. With
  `smart_dns = yes` the grid probes the configured relays only, so a Google name can fail
  there while the plan serves it through a provider relay; `chipai install --dry-run` prints
  the path the plan actually uses, and the installer measures that path, not the relay.
  `chipai doctor` adds an `uplink` row when every relay
  fails: if it says the network works, the relay address is probably blocked, not broken.
- A relay that answers and then stops mid-transfer is throttling, not a DNS problem. The
  log and `chipai doctor` report how many bytes arrived before the stall.
- `chipai relay scan` asks the Smart DNS providers now and prints a verified `relay =` line;
  `chipai relay check <ip>...` tests an address from any other list. [`relays.md`](relays.md)
  explains where those addresses come from and what a healthy answer looks like.
- To rule the service out entirely, run `chipai run -- models`. It starts its own proxy in
  the foreground and touches nothing.

## A VPN is on and the sites stop working

- chipai does not touch the VPN handshake. A VPN that cannot connect is its own problem; chipai
  only reports the consequence, because its relay path runs through the tunnel.
- `chipai status` shows `uplink down · holding the last good rules for N min` while the
  network is missing: chipai keeps the last working rules and retries every few seconds.
- `502 Bad Gateway` in the client log means the loopback proxy could not open any relay. It
  retries the whole set for five seconds first, so a short reconnect usually passes; a
  longer outage surfaces as `502`.
- With a full tunnel everything works as before: the relay still hides the exit address from
  Google. With a split tunnel keep the relay addresses out of the tunnel
  (`chipai relay list`, `chipai web --dry-run`).
- After connecting or disconnecting a VPN the upstream DNS is re-read within half a minute;
  `chipai service restart` forces it at once.
- A kill switch that blocks traffic outside the tunnel must allow the relay, or the tunnel
  must carry everything.

## The browser opens but a site is broken

- Turn off secure DNS (DNS over HTTPS) in the browser. With it on, the browser ignores the
  system resolver and chipai cannot steer anything.
- Check what the system thinks:

  ```sh
  scutil --dns | grep -A3 gemini.google.com   # macOS
  ```

  The nameserver must be `127.0.0.1`.
- A domain that the relay cannot serve is deliberately left on the normal resolver, so it
  may still be blocked. `chipai web --dry-run --verbose` lists those names.
- `claude.ai` can answer `HTTP 403` with a Cloudflare challenge through a relay. chipai still
  routes it: a browser can solve the challenge, while the direct path is a hard region
  block.

## Another tool still routes chipai domains

- `chipai doctor` reports `hosts` when the system hosts file pins a name chipai routes, and
  `dns rules` when a DNS rule written by another tool covers one of them. Both are
  consulted before the resolver chipai configures, so the name keeps going to the other
  tool's server, including a relay address that is no longer current.
- Ownership is the rule comment, not the address: another bypass tool can point its own
  rule at `127.0.0.1` too, and such a rule still shadows the resolver chipai writes.
- `chipai install` asks once whether to comment those hosts lines out and remove those DNS
  rules; `chipai install --force` does it without asking. The hosts file is backed up in the
  journal, so `chipai revert` restores it. DNS rules are removed outright.
- On Windows the rules are NRPT rules: `Get-DnsClientNrptRule` lists them and the `Comment`
  column names the tool that wrote each one. chipai writes only rules marked `chipai`.

## Gemini asks for a captcha

- A relay can pass every TLS check and still be sent to `google.com/sorry`. The page
  shows two addresses: the one the sorry page itself came from and the one Google put in
  its token, which is the relay. `chipai check --google` reports the relay-level answer.
- The block is temporary and tied to the address. Fix it with a different relay, a clean
  egress (WARP, a residential or mobile proxy), or by waiting it out. Restarting the
  browser or clearing cookies does not help.
- A browser challenge can survive `curl`: Google fingerprints TLS, so `chipai check --google`
  may report the relay as reachable while a browser still gets the captcha page.
- With `smart_dns = yes` chipai also asks public Smart DNS providers for their relay
  addresses and uses one for the surfaces a provider serves when it verifies. Providers are
  third-party, so an address can disappear; the relay path stays as the fallback.
- Gemini checks the signed-in session at `accounts.google.com`. chipai routes that domain
  through the same kind of provider as Gemini; if only Gemini is proxied, the account
  request still leaks the real region and the page says "not supported in your country"
  even though the IP check passes.
- When the check finds the captcha page, `chipai install` leaves the Gemini domains direct
  instead of routing them through a relay Google rejects.

## Copilot says "forbidden: access denied"

- `github.com/copilot` loads, but the chat cannot fetch models or threads: the calls to
  `api.githubcopilot.com` and `api.individual.githubcopilot.com` get `403 forbidden:
  access denied`. The same request through a relay answers with a normal `400` or `404`,
  which makes it a region block on the API, not an account problem.
- chipai routes both endpoints through the relay. `chipai web --dry-run` shows a `Copilot`
  row; `left direct` there means no relay can carry the name right now and the page stays
  blocked. A relay that answers with the wrong certificate for a GitHub name is rejected,
  so the row can be healthy on one address and not on another.

## Copilot inside WSL: `tunnel error ... Connection refused`

- The VS Code server was started with an old proxy address. In
  `~/.vscode-server/data/logs/*/agenthost.log` it looks like this:

  ```
  [Copilot] Failed to refresh models ... api.individual.githubcopilot.com/meta
    tunnel error: ... tcp connect error: Connection refused (ECONNREFUSED)
  ```

  and the process environment (`tr '\0' '\n' < /proc/<pid>/environ`) holds
  `HTTPS_PROXY=http://192.168.0.1:8899` instead of `127.0.0.1:8899`.
- chipai writes the correct host into `~/.profile` (loopback for mirrored WSL, the gateway
  for NAT, and nothing when the proxy does not answer), but a server that is already
  running keeps the environment it was born with. Close VS Code, run `wsl --shutdown`,
  open it again. `chipai doctor` reports a stale proxy block; `chipai doctor --fix` rewrites
  it.
- Even with a clean environment the IDE needs one more host: it exchanges its GitHub token
  for a Copilot token on `api.github.com`, and GitHub answers `403 At this time, Copilot is
  not available in your location` when that request leaves from a blocked country. The web
  chat uses its own token endpoint and keeps working, which is why `github.com/copilot`
  loads while the extension does not. chipai routes `api.github.com` with the Copilot group;
  the relay that serves it must exit in a supported country, and a relay with the wrong
  certificate for the name is skipped.

## Grok says "This service is not available in your region"

- Directly from a blocked region `grok.com`, `accounts.x.ai` and `api.x.ai` answer with
  that page, while the same request through a relay gets the normal site. chipai routes
  `grok.com`, its CDN (`cdn.grok.com`, `assets.grok.com`), the account and API hosts.
- `x.com` is not routed: the relay network drops that name during the TLS handshake, so
  "Sign in with X" cannot work. Use Google or an xAI account; `accounts.google.com` is
  already routed.
- `chipai web --dry-run` shows a `Grok` row. `left direct` means no relay serves `grok.com`
  right now; `chipai relay check <ip>` tells which address does.

## Flow says it is not available in your country

- The page itself loads from a blocked region, but the app talks to
  `aisandbox-pa.googleapis.com` and `aisandbox-pa-webchannel.clients6.google.com`. chipai
  routes the whole Gemini group, including Flow (`flow.google.com`, `labs.google`) and the
  webchannel, and `accounts.google.com` so the session keeps the relay region.
- Flow also checks the country of the Google account. Routing fixes the IP check; the
  account country is changed in the Google account settings, not by chipai.

## `chipai install` failed

The installer needs administrator rights and writes:

- the binary in `/usr/local/bin/chipai`
- the config in `/usr/local/etc/chipai/config.conf`
- the unit in `/Library/LaunchDaemons` (macOS) or `/etc/systemd/system` (Linux)

Check the unit state:

```sh
sudo launchctl print system/dev.chipai.daemon     # macOS
systemctl status chipai                           # Linux
schtasks /Query /TN chipai /V                     # Windows (elevated shell)
```

On Windows the command asks for administrator rights through UAC (the same for `chipai
uninstall`, `chipai update` and `chipai service start|stop|restart`), so an elevated terminal
is not needed; the output of the elevated copy is replayed in the current window.

## An update broke the service

Every `chipai update` keeps the binary it replaces next to the installed one, so the previous
version is one command away:

```sh
chipai update --rollback      # puts the kept binary back and restarts the service
chipai service status         # check that it is running again
```

The backup is one file, not a history: the next update replaces it. `chipai doctor --fix`
mentions this command when the service is installed but not running and a backup exists.

## `chipai` is not recognized (Windows)

The installer adds `%LOCALAPPDATA%\chipai\bin` to the user PATH and to the window that ran
it. If another terminal still cannot find the command, it was opened before the change:
open a new one, or sign out and back in. Check what the shell sees:

```powershell
$env:Path -split ';' | Select-String chipai
```

Inside WSL, `chipai` is a wrapper around the Windows binary; it is written by `chipai install`
(and `chipai wsl install`) into `~/.bashrc`, `~/.zshrc`, `~/.profile` and the fish config. A
native Linux `chipai` in WSL takes precedence.

## Something is left behind

```sh
chipai revert        # restores journaled files
chipai uninstall     # removes the service, rules, shell block, binary, config, logs
```

`chipai doctor` lists foreign launch agents and `/etc/hosts` pins that chipai did not create;
chipai never removes another tool's configuration by itself.

## Where the logs are

| Platform | Log |
| --- | --- |
| macOS | `/usr/local/var/log/chipai.log` |
| Linux | `journalctl -u chipai` |
| Windows | `%ProgramData%\chipai\data\chipai.log` (`chipai support` appends its tail) |

The log is truncated at service start once it passes 1 MB. On Windows the service appends
to `chipai.log` itself, because the scheduled task has no console to keep its output.
