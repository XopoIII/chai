---
title: "Mobile carriers and the region block"
description: "Why the same relay behaves differently on LTE, which phone settings send traffic around the system resolver, and what to check before blaming the tool."
date: 2026-12-10
order: 15
---

The same laptop and the same relay can work on Wi-Fi and fail on a phone hotspot. Mobile
networks add three layers that a home connection does not have, and only one of them is about
the relay's country.

## 1. The phone's DNS is not the laptop's DNS

Android has a Private DNS setting (DNS over HTTPS). When it is on, the phone resolves names
through its own encrypted resolver and the system resolver is bypassed. A tethered laptop may
inherit that path, and chipai's scoped rules are written for the system resolver, not for a
phone-side DoH service.

Turn Private DNS off on the phone, then reconnect the hotspot. On iOS, iCloud Private Relay can
carry Safari traffic outside the system path in the same way; if the browser is the failing
surface, check that setting before the relay.

## 2. Shared addresses have shared reputation

A mobile carrier puts many subscribers behind one egress address (CGNAT). The relay is still
yours, but the API sees an address that thousands of people used this hour. Two consequences:

- A relay that answers `200` can still lead to a captcha page. `chipai check --google` reports
  the relay-level answer; the captcha is tied to the relay address, not to the browser.
- A different relay, a residential or mobile egress, or simply time is the fix. Clearing
  cookies does nothing, because the block is not in the browser.

## 3. The carrier can block the relay itself

A carrier may drop the address, the port or the protocol independent of the region block. The
symptom is a timeout for every surface, not a `400`. `chipai doctor` adds an `uplink` row when
the network itself fails; if that row says the network works, the relay address is probably
blocked by the carrier, and another address is the next thing to try.

## What to check, in order

```sh
chipai status                    # service, proxy, relay, model
chipai check                     # real request; names the class and the relay
chipai web --dry-run --verbose   # browser surfaces, including names left direct
chipai relay check <ip>          # the address against every surface
```

If `chipai check` reports `region`, the carrier is irrelevant: the relay exits in the wrong
country. If it reports `timeout`, test the same relay on Wi-Fi before changing anything. If it
succeeds and only the browser fails, look at Private DNS and Private Relay.

## What does not help

- Setting the proxy on the phone: chipai runs on the computer, not on the phone.
- Waiting for the carrier to "unblock" a relay: use another address.
- Adding many relays at once: you will not know which address the carrier dropped.

The browser path, the resolver rules and the captcha notes are in
[the browser documentation](../browser-web.md).
