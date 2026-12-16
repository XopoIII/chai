---
title: "User location is not supported for the API use"
description: "The API answered, and it named the relay's exit country. How to tell this apart from an account gate and how chai avoids the address after it."
date: 2026-12-10
order: 6
---

The answer is a clean HTTP response, not a timeout:

```text
400 FAILED_PRECONDITION: User location is not supported for the API use
```

This is the server talking. The request arrived, the account may be fine, and the API refused
because the address it saw belongs to a country it does not serve. That is the relay's exit
country, not yours.

## Not the same as "account not eligible"

Two different refusals share the word "location", and mixing them wastes hours:

- **This one is server-side and IP-based.** The API sees the relay address and answers
  `400`. Changing DNS, clearing cookies or restarting the browser changes nothing.
- **"Your current account is not eligible" is client-side.** The client reads a flag from
  `loadCodeAssist` and shows the message before any model request. That is the flag `chai
  patch` removes.

A relay can fix the first. Only the account's country can fix the second; a relay does not
move the account.

## What chai does with the answer

When `chai check` sees this answer, it records the address that carried the request and sets it
aside for 30 minutes. The next check, plan or service start uses another one, and `chai check`
retries once by itself, so a single rejection usually ends with a working attempt.

The service also watches Antigravity logs every five seconds. A fresh `User location is not
supported` line runs `relay_rotate =` when configured; if that command succeeds, the configured
relay stays first and its set-aside mark is cleared. Otherwise the active address is set aside
and the CLI pins and browser DNS rules are rebuilt through Smart DNS without a restart. Two
failed connections through the active configured relay trigger the same rotation command.

```sh
chai relay list     # show the set-aside address and why
chai check          # use the next candidate
chai relay clear    # forget the marks and try the address again
```

The mark is state, not a ban: it expires on its own and `chai uninstall` removes it with the
rest. `chai doctor --fix` clears it as part of a repair.

## How to pick an address that works

The probe result tells you whether the relay serves a name, not where it exits. A relay can
answer `200` for Gemini and still be rejected by the Antigravity API. The practical checks are:

```sh
chai relay check 45.91.138.24     # every surface, real hostnames
chai check                        # the real `agy models` request
```

If several addresses answer TLS and all are rejected by region, the pool is in the wrong
countries. A small VPS in a clean supported-country network is the stable answer; `chai relay add
<ip>` puts its address into the config the service reads, and TLS stays end to end. Even a clean
TLS probe can hide a flagged datacenter ASN or prefix: test a real generation request, not only
`chai check`. The complete server setup, clean tunnel egress and `relay_rotate` recipe are in
[Running your own relay server](../relay-server.md).

## What does not help

- Adding more addresses from the same country: they will all be rejected the same way.
- The patch: it removes a local gate, not a server decision.
- A different browser: the CLI request never touches it.
- Waiting: the rejection is not a temporary rate limit; it is a policy answer about the exit
  country.

The supported-country list belongs to the Antigravity FAQ, and the account's own country is
changed in the Google account settings, not by chai.

The relay model, the set-aside list and the manual probes are in
[the relay documentation](../relays.md); the server side is in
[Running your own relay server](../relay-server.md).
