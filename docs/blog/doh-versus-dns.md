---
title: "DoH versus system DNS: what actually gets routed"
description: "Secure DNS changes who resolves the name, not where the connection goes. Why that is enough to send a browser around chipai, and how to check it in one command."
date: 2026-12-10
order: 16
---

Two different hops are easy to confuse:

1. **Resolution.** The client asks a resolver which address belongs to a name.
2. **Connection.** The client opens TCP to that address and starts TLS.

Secure DNS (DNS over HTTPS) changes the first hop. It encrypts the query and sends it to a
resolver of the browser's choosing. It does not change the second hop: the connection still
goes to whatever address the answer contained. For chipai that is the whole problem.

## Where chipai's rules live

chipai steers traffic by writing scoped resolver rules into the operating system:

- `/etc/resolver` on macOS;
- NRPT rules on Windows;
- split DNS through `systemd-resolved` on Linux.

Those rules answer a routed name with a relay address. A browser that uses its own DoH server
never asks the system resolver, so it never sees the rules, resolves the real address and
connects straight into the region block. The page waits, and the service log may repeat
`relay_no_browser_answer`.

## The check

```sh
scutil --dns | grep -A3 gemini.google.com   # macOS: the nameserver must be 127.0.0.1
chipai web --dry-run                          # which names the plan routes
```

On Windows, `chipai install` sets `EnableAutoDoh=0` for the DNS client and `DnsOverHttpsMode=off`
for Chrome and Edge. A browser profile, an enterprise policy or an extension can still turn DoH
back on, so check the browser's own settings page as well.

On Android the same setting is called Private DNS; in Firefox it is `network.trr.mode`; in
Edge it is "Use secure DNS". Each of them has to be off for the system rules to matter.

## "Turn off secure DNS" is not "turn off TLS"

The connection stays TLS end to end. Turning off DoH only returns the *name lookup* to the
system resolver, where chipai can answer it with a relay address. Certificates are still the
target site's, and chipai still never terminates TLS.

## Where DoH is still used, on purpose

chipai itself asks public Smart DNS providers over DoH for their relay answers. That is a
different hop: chipai is the client of the provider, and the answer becomes a relay address in
the plan. Some providers return `0.0.0.0` for a blocked name over plain DNS and only give the
real address over DoH, which is why that path exists.

So the rule is not "DoH is bad". The rule is: the browser must not resolve around the system
resolver that chipai configured.

## What it looks like when it goes wrong

- The CLI works and the browser does not: the CLI uses the system resolver, the browser does
  not.
- One browser is broken and another is fine: the per-browser setting differs.
- Turning DoH off fixes it instantly, with no restart of the service: the rules were already
  correct.

The domain groups, the resolver caveats and the Windows policies are described in
[the browser documentation](../browser-web.md).
