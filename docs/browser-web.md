# Browser access: Gemini, ChatGPT, Claude and Copilot

English · [Russian](ru/browser-web.md)

One command, `chai web`, makes the AI websites open in a normal browser without a system
VPN. It validates relay support for each surface, asks for administrator rights itself,
writes scoped resolver rules, runs a DNS relay in the foreground and restores everything
when it stops.

```
chai web
```

`chai web --dry-run` performs the whole check and a live DNS self-test without touching
the system. `chai check --matrix` probes every domain on every relay over HTTP/1.1,
TLS 1.2 and TLS 1.3 and writes `matrix.tsv` to the state directory. `chai revert` also
removes web rules.

`chai web --persist` writes the same rules and exits instead of waiting for Ctrl-C. The
background service keeps answering on `127.0.0.1:53`, so the browser keeps working; this
is why it refuses when the service is not running — the rules would point at a port with
nothing behind it. `chai revert` or `chai uninstall` removes them.

## Linux

Linux has no per-domain resolver setting for the whole host. When `systemd-resolved` is
running, chai creates one dummy link (`chai0`), points it at `127.0.0.1` and gives it the
routed names as `~domain` routing domains. Queries for everything else keep using the normal
link, so the rest of the system is untouched.

```sh
systemctl is-active systemd-resolved   # must say active
sudo chai web                          # or: chai install
```

Without systemd-resolved chai stops with a clear message instead of touching
`/etc/resolv.conf`. Disable secure DNS in the browser here as well: a browser that uses its
own DoH server ignores the system resolver everywhere.

## Why the CLI proxy is not enough

`chai` sets `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` only for the `agy` child process.
A browser is not that child and ignores those variables. TLS must stay end to end, so a
transparent CONNECT proxy is only usable if the browser is told to use it, and pointing
the whole system at a proxy changes all traffic. DNS is the one layer a browser cannot
ignore when it does not use its own secure DNS.

## What it does

1. **Groups and anchors.** Three browser surfaces are checked independently:

   | Group | Anchor | Domains |
   | --- | --- | --- |
   | Gemini | `gemini.google.com` | Gemini, AI Studio, NotebookLM, Jules, DeepMind, `generativelanguage`, `aiplatform` |
   | Antigravity | `daily-cloudcode-pa.googleapis.com` | `daily-cloudcode-pa`, `aicode` (so `agy` also works without proxy variables) |
   | ChatGPT | `chatgpt.com` | `chatgpt.com`, `chat.openai.com`, `auth.openai.com`, `api.openai.com`, static and file hosts |
   | Claude | `claude.ai` | `claude.ai`, `claude.com`, `anthropic.com`, `api.anthropic.com`, `console.anthropic.com` |
   | Copilot | `api.individual.githubcopilot.com` | the Copilot chat API behind `github.com/copilot` |

   Static asset hosts (`*.gstatic.com`, `*.oaistatic.com`, `*.oaiusercontent.com`) are
   deliberately left on the normal resolver: they are reachable directly, and routing
   multi-megabyte bundles through another country only slows the page down.

   A group is enabled only when the relay passes a real TLS handshake for that anchor. Web
   anchors (Gemini, ChatGPT, Claude) must also load with an HTTP status below 400, because
   a relay that Cloudflare rejects would break a page that works directly. API anchors
   (Antigravity, Copilot) answer 404 or 400 for `/` and count as reachable: only a signed-in
   session gets data, so the status there says nothing about the route.

   After the anchor, **every domain is probed individually** on every healthy relay. Only
   the names a relay actually serves are routed; the rest are left on the normal resolver.
   Routing a name that works directly through a relay that cannot serve it would be a
   regression, not a fix.

   When more than one relay answers, its address is added to the same DNS answer, up to
   four. The answer carries a 60-second TTL, so a browser that cannot reach the first
   address retries the next one shortly after. The service repeats the whole check every
   five minutes and swaps the table in place.

2. **Status panel.** Before doing anything it prints what works:

   ```
   ╭── chai web ────────────────────────────────────────────────╮
   │ ✓ Gemini      18 of 24 domains · 45.131.64.204 · 3469 ms   │
   │ ✓ Antigravity  2 of 2 domains · 45.131.64.204 · 476 ms     │
   │ ✓ ChatGPT      6 of 6 domains · 45.131.64.204 · 1793 ms    │
   │ ✓ Claude       5 of 5 domains · 45.131.64.204 · 534 ms     │
   │ · domains     31                                           │
   ╰────────────────────────────────────────────────────────────╯
   ```

   Unsupported groups stay visible with the reason; their domains are not written.

3. **DNS relay.** `127.0.0.1:53` (UDP). Allowlisted names are answered with the validated
   relay address; every other nameserver query is forwarded to the resolver that was
   active before the command started. `AAAA` and `HTTPS` (SVCB) queries for allowlisted
   names get an empty NOERROR answer, so clients stay on the IPv4 relay instead of
   discovering the blocked native IPv6 address.

4. **System rules.**
   - macOS: one `/etc/resolver/<domain>` file per name, with a `# chai` marker,
     `nameserver 127.0.0.1`, `port 53`, `search_order 1`, `timeout 5`. Every file is
     journaled in `/var/tmp/chai-web`: a created file is removed on revert, a pre-existing
     file is backed up and restored. The cache is flushed with `dscacheutil` and
     `mDNSResponder`.
   - Windows: one NRPT rule per domain (`Add-DnsClientNrptRule -Namespace ".<domain>"
     -NameServers 127.0.0.1 -Comment chai`). Revert removes every rule with that comment,
     so no journal file is needed. The cache is flushed with `ipconfig /flushdns`.

5. **Lifecycle.** SIGINT and SIGTERM are handled, so Ctrl-C restores the resolver files,
   stops the relay and flushes the cache. A hard kill leaves the journal behind; the next
   `chai web` or `chai revert` restores it.

6. **Safety with foreign rules.** If a resolver file exists without the `# chai` marker,
   apply refuses and explains. `--force` backs the file up and replaces it, and revert
   restores it. This matters on machines where another tool already wrote
   `/etc/resolver/gemini.google.com`.

## Manual test on this machine

`chai web --dry-run` passed with relay `45.131.64.204`:

- TLS and HTTP for `gemini.google.com`, `chatgpt.com`, `claude.ai`;
- DNS relay answers `45.131.64.204` for every routed anchor;
- `AAAA` for those anchors comes back empty;
- 31 of 37 domains routed; the six the relay does not serve (`aiplatform`, `notebooklm`,
  `ai.studio`) stay direct and answer there, no system files changed.

Applying needs root and is expected to refuse while the reference tool owns
`/etc/resolver/gemini.google.com`; use `--force` to take over or remove the old rule first.

## CDNs that need a client subnet

Roblox serves thumbnails from `tr.rbxcdn.com`, a name that resolves only when the DNS
query carries an EDNS Client Subnet: without one the authoritative server returns a CNAME
to a name that itself has no address. chai resolves `rbxcdn.com` through a public resolver
and the zone authority with a European subnet, follows the CNAME chain and answers with the
final addresses. Nothing goes through the relay; only DNS is repaired, and if the chain
fails the query falls back to the normal resolver.

This is why `chai web --dry-run` also prints a `tr.rbxcdn.com` line.

## Browser caveats

- Disable secure DNS in the browser, otherwise it bypasses the system resolver.
- If the relay does not carry UDP 443, disable HTTP/3; otherwise the browser may try QUIC.
- `accounts.google.com` and payment pages keep the normal path; only AI surfaces are
  steered.
- Port 53 may be taken by a DNS filter or another VPN client; the command reports it.
  `chai web` binds the relay before writing resolver files, so a busy port changes
  nothing. An existing local DNS relay from another tool (for example `ag_dns`) must be
  stopped first.
- IPv6: only A records are answered and `AAAA` is suppressed, so there is nothing to
  prefer.

## Platform status

- **macOS**: scoped resolver files and a DNS relay; works in `chai web` and in the service.
- **Windows**: NRPT rules and a DNS relay; run `chai web` from an elevated terminal, or let
  the service (running as SYSTEM) apply and remove them. Windows 11 DNS over HTTPS must be
  off.
- **Linux**: not implemented yet. `systemd-resolved` has no per-domain API, and rewriting
  the global resolver is too invasive for a default; `--dry-run` still validates relays.
