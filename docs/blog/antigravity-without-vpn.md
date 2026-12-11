---
title: "Antigravity without a VPN: what actually works"
description: "A scoped DNS path and a TLS relay are not a system-wide tunnel. What they fix, what they cannot, and the honest list of things that still need an account or a VPN."
date: 2026-12-10
order: 20
---

"Without a VPN" is a promise that deserves a precise list. chipai does not create a tunnel for
all traffic. It answers specific names with relay addresses and forwards their TLS bytes, so
those connections leave from a different country while everything else stays on your normal
path.

## What the setup needs

1. **A relay in a supported country.** A TLS passthrough address that serves the hostnames you
   use. It is verified with a real handshake, not a ping.
2. **Scoped DNS rules.** chipai writes them for the routed domains: `/etc/resolver` on macOS,
   NRPT on Windows, split DNS on Linux.
3. **The patch, when the client gates locally.** The eligibility check lives in the client and
   is removed locally; a server-side decision stays.
4. **An account that the service accepts.** Country of the account, not the IP, decides
   eligibility; a relay does not move an account.

## What works

- `agy` and the CLI tools that honor the proxy, through the relay.
- Gemini, AI Studio, Flow, ChatGPT, Claude, Copilot and Grok in a browser, when `chipai web` runs
  and the browser does not use its own secure DNS.
- Diagnosis that names the failure: `chipai check` runs a real model request and prints the
  relay and the class.

## What does not

- **An account outside the supported countries.** The patch removes a client-side gate; the
  server-side decision is out of reach.
- **Payments and sign-in flows outside the routed names.** `x.com` is not routed: the relay
  network drops that name, so "Sign in with X" cannot work. Google and xAI accounts do.
- **A relay whose address collects captchas.** The page is about the address, not the browser.
  Another relay or a clean egress helps; clearing cookies does not.
- **Everything else on the machine.** Traffic outside the routed names stays direct; that is
  the design, not a bug.
- **Server-side blocks.** No local patch and no relay changes a decision made on the server.

## When a VPN is still the right tool

- You need all traffic from a different country, not a list of names.
- You need to change the account's country, which is an account setting, not a network one.
- Your carrier or network blocks the relay addresses themselves.

A VPN can also carry the relay: with a full tunnel everything works as before, and with a split
tunnel the relay addresses must stay outside the tunnel or be carried by it entirely.

## The honest disclaimer

chipai is an interoperability project, not a way around authentication or payment. It does not
touch accounts or credentials, does not replace certificates and does not promise that a
service will accept a given account. Use it within the terms of the services you use and the
laws that apply to you.

Start with the [overview](../../README.md), then verify one relay against the surfaces you
actually use: [the relay documentation](../relays.md) lists the commands and the expected
answers.
