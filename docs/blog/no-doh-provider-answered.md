---
title: "No DoH provider answered: reading the installer's partial result"
description: "What the counter 'N of M providers' means, why every provider can fail at once, and how to finish an install with one verified address."
date: 2026-12-10
order: 4
---

The installer ends with a line like this:

```text
No DoH provider answered: 0 of 9 providers
```

It is not a failure of the install itself. chipai asks public Smart DNS providers for the relay
addresses they return for a covered domain; when none of them answers, the automatic part of
the plan is empty. The rest of the install can still be fine.

## What the counter means

Each provider is asked for an A record of a real hostname, and the answer is then checked with
a TLS handshake against that hostname. The counter says how many providers produced an address
that survived that check, out of how many were asked.

- `3 of 9` is a working install. One verified address is enough; the installer continues and
  the service can carry requests.
- `0 of 9` means the automatic discovery found nothing usable. That is a starting point for
  diagnosis, not a verdict on your network.

A provider is skipped when it does not serve a particular surface, so a provider can answer for
Gemini and stay silent for ChatGPT. The counter is about the names the installer probed, not
about the provider being "down" in general.

## Why all of them can fail

- **The providers moved.** These are third-party Smart DNS services; addresses rotate and a
  provider can change policy without notice.
- **The plain DNS answer is a sinkhole.** Some services return `0.0.0.0` for a blocked name over
  plain DNS and only give real addresses over DoH. That is why chipai uses the DoH path where it
  can.
- **The path to the provider is broken.** A firewall, a VPN kill switch or a network that drops
  UDP/53 produces zero answers without any provider being at fault.
- **The names are blocked before the answer arrives.** A resolver that cannot be reached
  answers nothing, and the counter cannot tell that apart from a provider that refused.

`chipai doctor` adds an `uplink` row when the failure is the network rather than the providers.
If the network works, fewer providers answering is a normal, temporary state.

## What to do next

```sh
chipai relay scan                    # ask the providers now and verify the answers
chipai relay check 45.91.138.24      # test an address you found anywhere
chipai relay add 45.91.138.24        # put one verified address into the config
chipai service restart               # apply it to the running service
```

`chipai relay scan` prints a ready `relay =` line. `chipai relay add` writes the address into the
config the service reads and says which file it changed. One verified address is a complete
plan; the provider list is a convenience, not a requirement.

The provider list itself can be refreshed without a new build:

```ini
providers_list = https://raw.githubusercontent.com/XopoIII/chipai/main/providers.txt
```

A broken or empty list never removes the built-in providers, and a version header it does not
understand is rejected instead of misread.

## What not to do

- Reinstalling to "reset" the providers: the list ships with the binary, but the failure is
  usually the path to it, not the build.
- Scanning in a loop: a provider caches verified answers for half an hour. Repeated scans look
  like an attack and answer worse.
- Treating `0 of 9` as "chipai is broken": the same install works with one address added by hand.

The provider table, the list format and the manual checks are in
[the relay documentation](../relays.md).
