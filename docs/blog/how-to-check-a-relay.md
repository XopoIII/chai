---
title: "How to check a relay before you use it"
description: "A relay that answers ping can still refuse every hostname. The probe that matters, the four codes it prints, and the manual check behind it."
date: 2026-12-10
order: 14
---

A relay is a TLS passthrough, not a ping target. An address can be up, answer ICMP and still
refuse the one hostname you need. That is why every useful check probes the real name.

## The command

```sh
chai relay check 45.91.138.24
```

It probes the address against every routed surface (Gemini, Antigravity, Accounts, ChatGPT,
Claude, Copilot, Grok) and prints an HTTP code per surface. Read the codes like this:

| Code | Meaning |
| --- | --- |
| `200` | the relay serves that name |
| `403` for `claude.ai` | a Cloudflare challenge for the relay address; chai still routes it |
| `404` for `api.individual.githubcopilot.com` | normal for the API root; the relay is reachable |
| `000`, timeout, `Could not connect` | the relay does not serve the name, is blocked, or is dead |

A relay can be alive for one name and refuse another. One `200` and one `000` in the same table
is a normal result, not a broken check.

## The manual version

If you found an address somewhere else and want to see the raw answer:

```sh
nslookup chatgpt.com 153.80.200.170
curl -sS -m 10 --resolve chatgpt.com:443:<IP> -o /dev/null -w '%{http_code}\n' https://chatgpt.com/
```

The second command performs a real handshake with the real hostname against that address.
`000`, a timeout or `Could not connect` is a refusal; the HTTP code that follows proves the
path.

One caveat on Windows: with chai installed, NRPT rules answer Google names locally, so
`nslookup gemini.google.com 1.1.1.1` returns the chai relay, not Google. Use `chai web
--dry-run` or `chai relay scan` for those names instead.

## Before adding the address

- Probe the surfaces you actually use. A relay bought for ChatGPT is not automatically good for
  Antigravity.
- Prefer addresses that answered recently. Provider relays are third-party and move without
  notice; a list is a snapshot, not a guarantee.
- Add one verified address, not ten unverified ones:

```sh
chai relay add 45.91.138.24
chai service restart
```

`chai relay list` shows the configured, cached and set-aside addresses with their counters. An
address that was set aside after a region rejection is marked and expires on its own; `chai
relay clear` forgets the marks.

## What not to do

- Hammer a provider with repeated scans: verified answers are cached for half an hour, and
  repeated scans answer worse.
- Judge a relay by latency alone: the fastest address can be the one the API rejects by region.
- Treat `403` for `claude.ai` as a dead relay: the browser can solve the challenge, the relay
  is doing its job.

The provider list, the set-aside rules and the counters are in
[the relay documentation](../relays.md); server setup and rotation are in
[Running your own relay server](../relay-server.md).
