# Troubleshooting

English · [Russian](ru/troubleshooting.md)

Start with two commands; between them they answer most questions.

```sh
chai status     # service, proxy socket, browser rules, agy, relay
chai doctor     # deeper, read-only; also reports foreign tools
```

If something is still wrong, `chai support` writes `chai-support.txt` with the status, the
doctor output, the environment (proxy values redacted) and the end of the service log.

## The browser part waits forever

`chai status` shows `browser  no rules yet` and the log repeats
`127.0.0.1:53 is busy`.

Something else owns the DNS port. Find it:

```sh
sudo lsof -nP -iUDP:53
```

Common owners are another bypass tool, a DNS filter or a VPN client. Stop that tool. chai
retries every 30 seconds and writes its rules as soon as the port is free; nothing needs to
be restarted.

## The resolver answers a private address

`chai doctor` prints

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
the DNS filter, the stub resolver or the VPN's DNS interception, then run `chai doctor`
again. chai itself never answers a routed name with a private address.

## The proxy port is taken

The default is `8899`. If another program owns it, the service logs
`cannot bind 127.0.0.1:8899`. Change `proxy_port` in
`/usr/local/etc/chai/config.conf` (macOS), `/etc/chai/config.conf` (Linux) or
`%ProgramData%\chai\config.conf` (Windows), then:

```sh
chai service restart
```

The shell block in `~/.zshenv` still exports the old port; run `chai install` again to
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

`000` with `Could not connect` means nothing listens on that address. Run `chai wsl install`
to rewrite the block for the current networking mode; it probes the proxy and falls back to
the other host, and leaves the shell direct when neither answers. Open a new shell
afterwards. Blocks written by releases before 0.17.2 always used the default gateway and
need this one-time rewrite.

If the block is current but the proxy is down, `chai service start` brings it back; the
block deliberately leaves the shell direct while nothing answers, so a new terminal is
enough once the service is up.

A shell that gets `407 Proxy Authentication Required` reached the service but not with the
token: the block was written before 0.25.0, or the system config lost `wsl_token`. Run
`chai install` once (it writes the token) and then `chai wsl install`; the proxy refuses
every interface connection that cannot prove it belongs to this machine.

## `chai status` says the model never answered

Rows that are green only prove that the service and the relay are alive. The
`model` row is the only one backed by a real request: `chai check` runs
`agy models` through the proxy and records the result.

```sh
chai check          # runs the real request and updates the row
chai status         # model  answered 5 min ago · 12 models
```

The check also prints the relay that carried the request and, in `--json`, adds
`"relay":"45.91.138.24"` next to the failure class. That is the one line a
support report needs to separate "the account is fine, this address is not".

When the row is missing after a successful check, the state directory is not
writable or the service runs under another account. `chai doctor` prints the
config and state paths it uses.

## `agy` fails with `plan model not specified` after an update

The daily auto-update replaces the service binary and restarts the service. While the new
service starts, an already running client can see `TLS handshake timeout` or `context
deadline exceeded` on `daily-cloudcode-pa.googleapis.com`. The model catalog then stays
empty and `/plan` fails with `failed to construct executor: plan model not specified; you
must specify a valid model`. `chai doctor` now names such a fresh log as `network-timeout`
or `model-catalog` instead of reporting no refusal.

Wait until `chai doctor` shows the relays and the `model` row as ok (`chai check` proves
the path), then retry the message. `Post "https://play.googleapis.com/log": EOF` lines are
only telemetry retries and do not affect the session. Launching `agy` from a new PowerShell
window after `chai install` or `chai update` exports the proxy variables and
`ANTIGRAVITY_DISABLE_TELEMETRY=1`, which stops that telemetry noise.

## Two `agy` builds are installed

`chai doctor` lists them as `agy installs` when it finds more than one and warns when their
versions differ. The first one in `PATH` is the one that runs; `chai patch apply` patches every
copy it finds, and the `patch` row is green only when all of them are patched. Remove the stale
copy or put the wanted directory first in `PATH`. `chai status --verbose` shows the full path
of the build in effect.

## The server rejects the relay's region

`chai check` reports `the server rejected the region; this relay cannot be used`, or the
JSON has `"class":"region"`. That relay passes every TLS test but leaves from a country the
API does not serve, so Google answers its traffic with
`400 User location is not supported` (`FAILED_PRECONDITION`).

chai sets the addresses that carried the request aside for 30 minutes. `chai check`
retries once by itself with the next address, so a single rejection usually ends with a
working attempt. The next `chai check`, plan or service start uses the remaining ones:

```sh
chai relay list          # the set-aside addresses are marked
chai check               # uses the next relay
chai relay clear         # forget the marks and try them again
```

The mark is state, not a ban: it expires on its own, and `chai uninstall` removes the file
together with everything else. While the service is running it also watches Antigravity
logs every five seconds: a fresh `User location is not supported` line sets the active
configured relay aside and rebuilds the CLI pins and DNS rules through Smart DNS without a
restart. `smart_dns_fallback = yes` keeps that fallback available even when
`smart_dns = no`; both are off by default. A fresh install asks before enabling them,
while an existing configuration is kept as it is.
After the 30-minute mark expires the configured relay is tried first
again. With `relay_rotate =` set, a fresh refusal or two failed connections run that command
first; a successful rotation keeps the configured relay active instead of setting it aside.
The VPS configuration and rotation helper are in
[Running your own relay server](relay-server.md).

`chai check --json` also names the failure class: `region`, `quota`, `auth`, `timeout`,
`tls`, `unpatched` or `http`. A support bundle built from it separates a wrong relay from a wrong
local build without reading the raw answer. If the same `400` returns through relays in
supported countries, or the account's own region is known to be unsupported, the remaining
limit is on the account side: see [the country note](blog/user-location-not-supported.md).

### Gemini 4 Neon/Carbon (AICode/Mendel) can be refused separately

The newer Gemini 4 models use `aicode.googleapis.com`, not only the daily
`daily-cloudcode-pa.googleapis.com` endpoint. The same relay can carry classic Gemini and
Claude while AICode answers `403 ... Detected location: RU` or `400 User location is not
supported`; on the same exit YouTube often reports `"GL":"RU"` even when the IP registry
places the address in another country.

`chai doctor` has a separate `aicode` row that probes this host through every relay, and the
service names a fresh `aicode_fallback`/`AICode request` refusal as `aicode-location` in the
log (it still sets the relay aside as a region failure). If daily models and Claude work but
Gemini 4 Neon/Carbon fails, switch the relay or enable Smart DNS: `chai check` alone only
proves the daily `agy models` path.

## The provider rejects the request body

A request ends with HTTP 400 and a body like
`{"error":{"code":"content-blocked","message":"content-blocked (request id: ...)"}}`, or with
HTTP 500 and `sensitive_words_detected`. The `request id` belongs to the provider, not to
chai.

Those answers come from the provider's own content filter or WAF, inside TLS and before the
model runs. chai only opens the TCP path and never sees the body, so no relay address and no
retry changes this answer. It is the provider refusing the payload, not the network refusing
the provider.

A raw tool result is the usual trigger: a list of URLs, a base64 blob, a minified file. What
helps is to summarize or drop that output before it enters the context, or to switch the
model or the provider. Repeating the identical request is deterministic and only spends
time.

To separate "the path is broken" from "the server answered", probe the host:

```sh
chai probe https://example.com/v1/models
chai probe https://example.com/v1/models --json
```

Any HTTP status proves the path: a 401 or a 403 is the server's answer, not a relay failure.
`chai probe` prints the status, time and size, discards the body, and drops the userinfo and
the query from the URL before it shows it. A local adapter that terminates TLS can log the
rejected request and its `request id`; chai deliberately does not terminate TLS, which is
why it names the boundary instead.

## `agy` says the account is not available in this location

That message comes from the client after `loadCodeAssist` returns an ineligible flag. It is
an account-level check, not DNS. `chai patch apply` flips that one client-side flag, keeps
a backup of the original binary and re-signs it; `chai patch restore --yes` puts the
original bytes back. `agy` updates replace the binary, but the running service notices the
new file and re-patches it; if the new build has no known signature yet, `chai patch apply`
says so and `chai update` may bring it. Antigravity CLI 1.6.2 also honors
`AGY_CLI_DISABLE_AUTO_UPDATE=1` (`on` or `true` work too) to skip its own background
updates while you keep a verified build in place. On Windows `setx AGY_CLI_DISABLE_AUTO_UPDATE 1`
only reaches processes started afterwards; if the IDE starts `agy`, set it as a user variable
and restart the IDE, because a shell export is not visible to a process the IDE launches.

## The Antigravity app says "this account is not eligible"

The sign-in worked and Google answered `ineligible` from `loadCodeAssist`; the app then shows
"not currently available in your location". This is not a network or relay problem:
eligibility is decided by the country on the Google account, not by the IP the request came
from.

- `chai patch apply` (also run by `chai install`) removes the client-side gate in every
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
- `chai` routes `cloudcode-pa.googleapis.com`, so the request itself succeeds; that is why
  the error changed from a TLS timeout to this clear answer.

## macOS says the Antigravity app is damaged

The language server lives inside the bundle, and an `.app` is sealed by
`Contents/_CodeSignature/CodeResources`, which records hashes of everything inside. Rewriting
that server without re-signing the bundle makes macOS report the app as damaged rather than
untrusted.

`chai patch apply` signs the patched binary and then the bundle, and `chai doctor` shows a
`signature` row per bundle. If the row is red, `chai patch restore --yes` puts the original
server back (the copy still carries Google's signature) and the app starts again. If macOS
still refuses, remove the app from quarantine once: open **System Settings → Privacy &
Security** and allow the app, or reinstall Antigravity and patch again.

## `agy` fails with the service installed

Check the order of events:

```sh
chai status
chai check          # live: runs agy models through the proxy
chai doctor --fix   # restarts a stopped service and rewrites the WSL block
```

`chai doctor --fix` also clears the set-aside relay list, puts back the last
configuration that produced a successful `chai check` when the current file has
no relay path at all, and comments out foreign hosts pins while removing foreign
DNS rules. The hosts file is backed up in the journal, so `chai revert` undoes
that.

- `proxy  not listening on 127.0.0.1:8899` means the service is installed but the proxy
  is down: `chai service restart`.
- `relay` failing means the network or the relay is down; the service retries and rebuilds
  the routing table every five minutes, and sooner when live connections report a failure
  or when a routed browser surface fails two consecutive watchdog probes (checked every
  half minute). The `watch` line names the anchor and the reason (`no answer` or `captcha
  redirect`). A relay that accepts TCP and then never answers the TLS hello is dropped
  for that connection and the next candidate is tried, so one silent address does not
  stall a request.
- On Linux the browser rules need `systemd-resolved`; `systemctl status systemd-resolved`
  shows whether it runs. Without it chai refuses to edit `/etc/resolv.conf` and says so.
- `chai install --dry-run` repeats the installer's own measurement without touching the
  system, which is the quickest way to see whether the relay is the problem.
- `chai check --matrix` shows which protocol each domain answers on each relay. `n/a` means
  the local curl build has no flag for that protocol, not that the relay refused it.
  `challenge` means the site answered that pinned protocol with its captcha page: the
  relay is up, and Google's bot check is not a TLS failure. With `smart_dns = yes` the
  grid probes the configured relays only, so a Google name can differ there while the
  plan serves it through a provider relay; `chai install --dry-run` prints the path the
  plan actually uses, and the installer measures that path, not the relay.
  `chai doctor` adds an `uplink` row when every relay
  fails: if it says the network works, the relay address is probably blocked, not broken.
- A relay that answers and then stops mid-transfer is throttling, not a DNS problem. The
  log and `chai doctor` report how many bytes arrived before the stall.
- `chai relay scan` asks the Smart DNS providers now and prints a verified `relay =` line;
  `chai relay check <ip>...` tests an address from any other list. [`relays.md`](relays.md)
  explains where those addresses come from and what a healthy answer looks like.
- To rule the service out entirely, run `chai run -- models`. It starts its own proxy in
  the foreground and touches nothing.

## A VPN is on and the sites stop working

- chai does not touch the VPN handshake. A VPN that cannot connect is its own problem; chai
  only reports the consequence, because its relay path runs through the tunnel.
- `chai status` shows `uplink down · holding the last good rules for N min` while the
  network is missing: chai keeps the last working rules and retries every few seconds.
- `502 Bad Gateway` in the client log means the loopback proxy could not open any relay. It
  retries the whole set for five seconds first, so a short reconnect usually passes; a
  longer outage surfaces as `502`. The body names the host and the last dial error, and the
  service log records a rate-limited `proxy 502` line with the same reason. If the first
  candidate has not connected after about 600 ms the next one is dialled in parallel, so a
  stalled relay no longer holds the request for the full timeout; a healthy first relay
  still opens a single connection.
- `chai doctor` adds a `tun` row when a virtual default route is active or a VPN adapter
  holds a low-prefix split route (`0.0.0.0/1` to `0.0.0.0/5`, the shape `sing-box` and
  `sing-tun` auto-route take). A TUN client can
  block loopback UDP/53 with a WFP filter (Happ/xray): the `local dns` row then says so
  instead of blaming the service, and while the service is running and gets no answer to
  its own control query the row is `dns delivery` (`code: dns_udp_delivery`). The relay
  also probes its own UDP listener after every bind and logs when replies stop and come
  back. Allow chai, `agy`, Antigravity and the language server in the client's split-tunnel
  or per-app direct list, or free loopback UDP/53 for them.
- With a SNI-sniffing TUN (`xray` `destOverride`), a relay address resolved by Smart DNS can
  still be routed through the VPN exit and rejected with `400` or `403 Detected location`.
  Keep `*.googleapis.com` (`daily-cloudcode-pa`, `aicode`, `generativelanguage`) out of any
  `directSites` list; they must reach the relay. On Windows `tun_bypass = yes` pins the
  active relay, Smart DNS provider and DoH bootstrap addresses outside the tunnel with
  `/32` routes through the physical gateway; the service tracks them and removes them when
  the tunnel, the option or the service stops. It is opt-in; a full tunnel stays the
  default.
- With a full tunnel everything works as before: the relay still hides the exit address from
  Google. With a split tunnel keep the relay addresses out of the tunnel
  (`chai relay list`, `chai web --dry-run`). For a manual Windows recipe use the current
  addresses and the physical gateway, for example
  `route -p ADD <relay-ip> MASK 255.255.255.255 <gateway> METRIC 1 IF <interface>`; remove
  the route when the address changes or chai stops, or let `tun_bypass = yes` manage it.
- After connecting or disconnecting a VPN the upstream DNS is re-read within half a minute;
  `chai service restart` forces it at once.
- A kill switch that blocks traffic outside the tunnel must allow the relay, or the tunnel
  must carry everything.

## The browser opens but a site is broken

- Turn off secure DNS (DNS over HTTPS) in the browser. With it on, the browser ignores the
  system resolver and chai cannot steer anything.
- Check what the system thinks:

  ```sh
  scutil --dns | grep -A3 gemini.google.com   # macOS
  ```

  The nameserver must be `127.0.0.1`.
- A domain that the relay cannot serve is deliberately left on the normal resolver, so it
  may still be blocked. `chai web --dry-run --verbose` lists those names.
- `claude.ai` can answer `HTTP 403` with a Cloudflare challenge through a relay. chai still
  routes it: a browser can solve the challenge, while the direct path is a hard region
  block.

## Another tool still routes chai domains

- `chai doctor` reports `hosts` when the system hosts file pins a name chai routes, and
  `dns rules` when a DNS rule written by another tool covers one of them. Both are
  consulted before the resolver chai configures, so the name keeps going to the other
  tool's server, including a relay address that is no longer current.
- Ownership is the rule comment, not the address: another bypass tool can point its own
  rule at `127.0.0.1` too, and such a rule still shadows the resolver chai writes.
- `chai install` asks once whether to comment those hosts lines out and remove those DNS
  rules; `chai install --force` does it without asking. The hosts file is backed up in the
  journal, so `chai revert` restores it. DNS rules are removed outright.
- On Windows the rules are NRPT rules: `Get-DnsClientNrptRule` lists them and the `Comment`
  column names the tool that wrote each one. chai writes only rules marked `chai`.
- On Windows `chai doctor` also reports `system proxy` when WinINET has an active
  `AutoConfigURL` PAC (for example Nova's `nova.pac`) or an enabled `ProxyServer`. Browsers
  follow that path instead of chai's scoped DNS rules, and Antigravity's Go backend reads the
  same registry values directly. chai reports it and never edits WinINET settings.

## Gemini asks for a captcha

- A relay can pass every TLS check and still be sent to `google.com/sorry`. The page
  shows two addresses: the one the sorry page itself came from and the one Google put in
  its token, which is the relay. `chai check --google` reports the relay-level answer.
- The block is temporary and tied to the address. Fix it with a different relay, a clean
  egress (WARP, a residential or mobile proxy), or by waiting it out. Restarting the
  browser or clearing cookies does not help.
- A browser challenge can survive `curl`: Google fingerprints TLS, so `chai check --google`
  may report the relay as reachable while a browser still gets the captcha page.
- With `smart_dns = yes` chai also asks public Smart DNS providers for their relay
  addresses and uses one for the surfaces a provider serves when it verifies. Providers are
  third-party, so an address can disappear; the relay path stays as the fallback.
- Gemini checks the signed-in session at `accounts.google.com`. chai routes that domain
  through the same kind of provider as Gemini; if only Gemini is proxied, the account
  request still leaks the real region and the page says "not supported in your country"
  even though the IP check passes.
- When the check finds the captcha page, `chai install` leaves the Gemini domains direct
  instead of routing them through a relay Google rejects.

## Copilot says "forbidden: access denied"

- `github.com/copilot` loads, but the chat cannot fetch models or threads: the calls to
  `api.githubcopilot.com` and `api.individual.githubcopilot.com` get `403 forbidden:
  access denied`. The same request through a relay answers with a normal `400` or `404`,
  which makes it a region block on the API, not an account problem.
- chai routes both endpoints through the relay. `chai web --dry-run` shows a `Copilot`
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
- chai writes the correct host into `~/.profile` (loopback for mirrored WSL, the gateway
  for NAT, and nothing when the proxy does not answer), but a server that is already
  running keeps the environment it was born with. Close VS Code, run `wsl --shutdown`,
  open it again. `chai doctor` reports a stale proxy block; `chai doctor --fix` rewrites
  it.
- Even with a clean environment the IDE needs one more host: it exchanges its GitHub token
  for a Copilot token on `api.github.com`, and GitHub answers `403 At this time, Copilot is
  not available in your location` when that request leaves from a blocked country. The web
  chat uses its own token endpoint and keeps working, which is why `github.com/copilot`
  loads while the extension does not. chai routes `api.github.com` with the Copilot group;
  the relay that serves it must exit in a supported country, and a relay with the wrong
  certificate for the name is skipped.

## Grok says "This service is not available in your region"

- Directly from a blocked region `grok.com`, `accounts.x.ai` and `api.x.ai` answer with
  that page, while the same request through a relay gets the normal site. chai routes
  `grok.com`, its CDN (`cdn.grok.com`, `assets.grok.com`), the account and API hosts.
- `x.com` is not routed: the relay network drops that name during the TLS handshake, so
  "Sign in with X" cannot work. Use Google or an xAI account; `accounts.google.com` is
  already routed.
- `chai web --dry-run` shows a `Grok` row. `left direct` means no relay serves `grok.com`
  right now; `chai relay check <ip>` tells which address does.

## Flow says it is not available in your country

- The page itself loads from a blocked region, but the app talks to
  `aisandbox-pa.googleapis.com` and `aisandbox-pa-webchannel.clients6.google.com`. chai
  routes the whole Gemini group, including Flow (`flow.google.com`, `labs.google`) and the
  webchannel, and `accounts.google.com` so the session keeps the relay region.
- Flow also checks the country of the Google account. Routing fixes the IP check; the
  account country is changed in the Google account settings, not by chai.
- A redirect to `https://flow.google.com/unsupported-country` means the exit address (or the
  account) is in a country Flow does not serve. chai's probes recognize that path and drop a
  relay that answers it for `flow.google.com`, trying the next address; if every relay lands
  there, add a relay with an exit in a supported country.

## `chai install` failed

The installer needs administrator rights and writes:

- the binary in `/usr/local/bin/chai`
- the config in `/usr/local/etc/chai/config.conf`
- the unit in `/Library/LaunchDaemons` (macOS) or `/etc/systemd/system` (Linux)

Check the unit state:

```sh
sudo launchctl print system/dev.chai.daemon     # macOS
systemctl status chai                           # Linux
schtasks /Query /TN chai /V                     # Windows (elevated shell)
```

On Windows the command asks for administrator rights through UAC (the same for `chai
uninstall`, `chai update` and `chai service start|stop|restart`), so an elevated terminal
is not needed; the output of the elevated copy is replayed in the current window.

## An update broke the service

Every `chai update` keeps the binary it replaces next to the installed one, so the previous
version is one command away:

```sh
chai update --rollback      # puts the kept binary back and restarts the service
chai service status         # check that it is running again
```

The backup is one file, not a history: the next update replaces it. `chai doctor --fix`
mentions this command when the service is installed but not running and a backup exists.

## `chai` is not recognized (Windows)

The installer adds `%LOCALAPPDATA%\chai\bin` to the user PATH and to the window that ran
it. If another terminal still cannot find the command, it was opened before the change:
open a new one, or sign out and back in. Check what the shell sees:

```powershell
$env:Path -split ';' | Select-String chai
```

Inside WSL, `chai` is a wrapper around the Windows binary; it is written by `chai install`
(and `chai wsl install`) into `~/.bashrc`, `~/.zshrc`, `~/.profile` and the fish config. A
native Linux `chai` in WSL takes precedence.

## Something is left behind

```sh
chai revert        # restores journaled files
chai uninstall     # removes the service, rules, shell block, binary, config, logs
```

`chai doctor` lists foreign launch agents and `/etc/hosts` pins that chai did not create;
chai never removes another tool's configuration by itself.

## Where the logs are

| Platform | Log |
| --- | --- |
| macOS | `/usr/local/var/log/chai.log` |
| Linux | `journalctl -u chai` |
| Windows | `%ProgramData%\chai\data\chai.log` (`chai support` appends its tail) |

The log is truncated at service start once it passes 1 MB. On Windows the service appends
to `chai.log` itself, because the scheduled task has no console to keep its output.
