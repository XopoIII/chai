# Gemini and AI Studio in the browser

`chai` today covers the CLI only. This document records what is required to make
`gemini.google.com` and `aistudio.google.com` open in a normal browser without a system
VPN, the way `vezlin1/antigravity-bypass-russia` does it.

The short version: browsers ignore the `HTTPS_PROXY` environment that `chai` gives to
`agy`, so the CLI approach does not apply. Browser traffic has to be steered at the
resolver level, which needs privileges and a foreground DNS relay.

## Why the current approach is not enough

- `chai` sets `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` only for the child process.
  A browser is not that child; it reads system settings or its own settings.
- TLS must stay end to end, so a transparent CONNECT proxy would work only if the
  browser is told to use it. Pointing the whole system at a proxy changes all traffic,
  which is exactly what this project avoids.
- DNS is the one layer a browser cannot ignore when it is not using its own secure DNS.

## What the reference implementation does

Verified in the sources of `vezlin1/antigravity-bypass-russia` (MIT):

1. It keeps a curated list of browser surfaces (`NRPT_STUDIO`):
   `gemini.google.com`, `.gemini.google`, `.gemini.gstatic.com`, `.bard.google.com`,
   `aistudio.google.com`, `ai.studio`, `ai.google.dev`, `makersuite.google.com`,
   `generativelanguage.googleapis.com`, `alkalicore-pa.clients6.google.com`,
   `alkalimakersuite-pa.clients6.google.com`, `alkalimakersuite-pa.googleapis.com`,
   `notebooklm*`, `jules.google.com`, `aisandbox-pa.googleapis.com`, `deepmind*`,
   `aiplatform.googleapis.com`.
   It deliberately excludes Cloud Code, OAuth and `www.googleapis.com`.
2. A local DNS relay listens on `127.0.0.1:53`. For those names it answers with relay
   addresses obtained from unblock DNS providers; every other name is forwarded to the
   original resolver.
3. On macOS it writes one `/etc/resolver/<domain>` file per name, with a marker:
   `nameserver 127.0.0.1`, `port 53`, `search_order 1`, `timeout 5`. Files are written
   through a journal with backups, and removed on rollback. It flushes the cache with
   `dscacheutil -flushcache` and `killall -HUP mDNSResponder`.
4. On Windows it uses NRPT rules; on Linux it uses the local relay for Gemini and AI
   Studio and `hosts` entries for the agent hosts.
5. Relay addresses are validated per hostname with a real TLS handshake and an HTTP
   request, not by latency alone. A second health port is used to check that the relay
   still answers before browser rules are enabled.
6. When a TUN VPN blocks the local DNS relay, the saved rules are rewritten without the
   relay so the browser falls back to the VPN, then rewritten again when the VPN is off.

## What `chai web` must implement

Opt-in command, because it needs privileges and changes system resolver files. It must be
foreground-only and revert on exit, like the rest of `chai`.

1. **Preflight**
   - Detect existing configuration for the target domains. On this machine
     `scutil --dns` already shows `gemini.google.com` pointed at `127.0.0.1:53` by the
     reference tool. Never overwrite a file that is not ours; refuse and explain.
   - Check that no other service owns port 53 (`lsof -iUDP:53`), and name it in the error.
   - Check that the relay passes TLS for `gemini.google.com` and `aistudio.google.com`
     with `curl --resolve host:443:relay`, not just for the agent hosts.

2. **Domain set**
   - Use the `NRPT_STUDIO` list above, not only the two obvious hostnames. Gemini pulls
     assets from `gemini.gstatic.com`, auth from `accounts.google.com` (leave to the
     normal path), and AI Studio from `alkalicore-pa` and `alkalimakersuite-pa` hosts.
   - Keep the agent list separate: `daily-cloudcode-pa`, `cloudcode-pa`,
     `generativelanguage`, `aicode`.

3. **DNS relay**
   - UDP and TCP on `127.0.0.1:53`.
   - Allowlist the studio domains; answer them from a relay address pool.
   - Forward every other query to the resolver that was active before the command started.
   - Refuse to start if the allowlist has no verified address for a required host.

4. **Resolver scoping, journaled**
   - macOS: `/etc/resolver/<domain>` files, mode 0644, marker line, backup of any previous
     content, restore on exit.
   - Windows: NRPT rules under one tag, removed on exit.
   - Linux: `systemd-resolved` per-link or `hosts` fallback, restored on exit.
   - Flush the DNS cache after applying and after reverting.

5. **Lifecycle**
   - Run in the foreground until Ctrl-C, then remove resolver files, stop the relay, flush
     the cache, and print a summary.
   - `kill -9` must be recoverable: keep the journal under
     `~/.local/share/chai/` and restore stale entries at the next start.
   - `chai revert` must also remove web rules.

6. **Address discovery**
   - DoH endpoint list configurable, with per-host substitution checks and TLS validation.
   - The providers used by the reference tool (`dns.dns-ai.ru`, `eu.geohide.ru`) were not
     reachable from this network during development, so a fixed relay entry must remain
     supported as a fallback.

## Browser caveats

- Chrome and Firefox secure DNS must be disabled while the resolver rules are active,
  otherwise the browser bypasses the system resolver.
- If the relay does not carry UDP 443, HTTP/3 must be disabled in the browser; otherwise
  Chrome may try QUIC to the relay address.
- IPv6 must not win over the substituted IPv4 address; prefer A records, or add AAAA
  handling explicitly.
- `accounts.google.com` should keep the normal path; only the AI surfaces are steered.
- A relay that serves the agent API does not automatically serve the web frontends. Each
  hostname must pass its own certificate and HTTP check.

## Acceptance criteria

- `gemini.google.com` and `aistudio.google.com` open and answer in a browser without a VPN.
- `chai check` still passes for the CLI after `chai web` is reverted.
- After Ctrl-C there are no resolver files, no relay process and no cache entries left.
- A hard kill followed by a restart restores the previous resolver state.
- Existing configurations written by other tools are detected, not overwritten.

## Risks

- Port 53 may be taken by a DNS filter or another VPN client.
- `mDNSResponder` caches answers beyond the file change; a flush is mandatory.
- Browsers with secure DNS or QUIC enabled can bypass the substitution.
- Writing under `/etc/resolver` needs root; the rest of `chai` deliberately does not, so
  this feature stays a separate command with its own confirmation.

## Implementation order

1. `chai web --dry-run`: validate relays for the studio hosts and print the plan.
2. DNS relay for the allowlist with forwarding, no system changes.
3. macOS resolver files with journal and revert, then Ctrl-C handling.
4. Cache flush, stale cleanup, `chai revert` integration.
5. Windows NRPT and Linux paths.
6. Browser troubleshooting section in the README.
