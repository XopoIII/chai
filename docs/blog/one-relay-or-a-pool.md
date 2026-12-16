---
title: "One relay or a pool: how chai picks an address"
description: "Counters, set-aside marks and per-connection failover decide which address carries a request. What a pool buys, and when one address is enough."
date: 2026-12-10
order: 18
---

A configuration can name one relay or several:

```ini
relay = 45.91.138.24, 91.218.247.249
```

Several addresses do not turn chai into a load balancer. They give it a fallback order, and
the order is what decides which address carries a request.

## The order is not random

- Each probe updates local counters: how many times an address answered, how many times it did
  not, and the last latency it showed.
- One success cancels one earlier failure, so an address recovers its place as soon as it
  works again.
- An address that was never probed keeps the position the configuration gave it.
- `chai relay list` prints the counters, and the live list puts an address that failed after
  the ones that answered.

None of this changes access: a relay that failed is still tried when nothing else answers. The
counters only decide who goes first.

## The set-aside list is separate

A region rejection is not a timeout. When the API answers `400 User location is not supported`,
`chai check` sets aside the address that carried the request for 30 minutes. The next check,
plan or service start uses another one, and the check retries once by itself.

```sh
chai relay list          # set-aside addresses are marked with a reason
chai relay clear         # forget the marks and try them again
chai relay clear <ip>    # or just one address
```

The mark is state, not a ban: it expires on its own and `chai uninstall` removes it.

## One address versus a pool

One address is easier to reason about: one country, one reputation, one thing to replace when
it dies. It is also a single point of failure, and a shared address collects captcha challenges
faster.

A pool survives one dead or blocked address and lets the counters move a slow one down. But a
pool of addresses from different countries is worse than one address in a supported country:
the region rejection applies to all of them, one by one.

The practical middle ground is two or three verified addresses from the same supported country,
refreshed when they stop answering. A small VPS is the stable last resort; `chai relay add <ip>`
puts its address into the config the service reads. With a configured VPS, `relay_rotate =` can
rotate the server egress automatically when the API refuses it; see
[Running your own relay server](../relay-server.md).

## What not to do

- Fill the list with unverified addresses and hope: each one costs a failed attempt.
- Mix countries to "spread the load": the API rejects by country, not by load.
- Treat the set-aside mark as permanent: it expires, and clearing it on a still-bad address
  just repeats the rejection.
- Keep a stale list forever: provider addresses rotate, and `chai relay update` or
  `chai relay scan` exists for that.

The set-aside rules, the counters and the list format are in
[the relay documentation](../relays.md); the VPS side is in
[Running your own relay server](../relay-server.md).
