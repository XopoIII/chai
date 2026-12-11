---
title: "relay_no_browser_answer: the relay never answered the browser"
description: "What the log event means, why the browser ignores the system resolver, and how to find the one setting that sends the page around chipai."
date: 2026-12-10
order: 3
---

The service log repeats a short event while the page in the browser spins:

```text
relay_no_browser_answer
```

It means the browser surface stopped answering through the relay. The name is resolved, the
request leaves, and no answer comes back. Three different things produce it, and only one of
them is a dead relay.

## 1. The browser has its own DNS

A browser with secure DNS (DNS over HTTPS) enabled ignores the system resolver and talks to
its own DoH server. chipai writes scoped resolver rules; a browser that bypasses them never sees
them. The request goes straight, meets the region block, and the page waits.

Turn secure DNS off in the browser and check what the system answers:

```sh
scutil --dns | grep -A3 gemini.google.com   # macOS: the nameserver must be 127.0.0.1
```

On Windows, `chipai install` sets `EnableAutoDoh=0` and the Chrome/Edge
`DnsOverHttpsMode=off` policies, but a browser profile or an extension can still turn DoH
back on. Check the browser's own settings page, not only the operating system.

## 2. Something else owns port 53

`chipai status` shows `browser  no rules yet` and the log repeats `127.0.0.1:53 is busy`. Find
the owner:

```sh
sudo lsof -nP -iUDP:53
```

Another bypass tool, a DNS filter or a VPN client is the usual answer. Stop it; chipai retries
every 30 seconds and writes its rules as soon as the port is free. Nothing needs a restart.

## 3. The relay genuinely cannot serve that name

Not every relay serves every surface. A domain that the relay cannot carry is deliberately
left on the normal resolver, so it may stay blocked. The dry run lists those names:

```sh
chipai web --dry-run --verbose
chipai relay check 45.91.138.24
```

`left direct` in the dry run means exactly that: no relay currently serves the name, and the
browser is not the problem.

One code is not a failure: `claude.ai` can answer `403` with a Cloudflare challenge through a
relay. chipai still routes it, because a browser can solve the challenge while the direct path
is a hard block.

## What the watchdog does

The service checks a routed browser surface every half minute. When one stops answering it
rebuilds the routing table with the next candidate, which is why the event can appear once and
then stop. A repeated event means the next candidate fails too.

## What not to do

- Restarting the browser without changing secure DNS: the same bypass happens again.
- Clearing cookies: the block is not a cookie problem.
- Adding more relays blindly: if the name is `left direct`, the dry run already says no relay
  carries it, and `chipai relay check` names the address that does.

The browser path, the domain groups and the resolver caveats are in
[the browser documentation](../browser-web.md).
