---
title: "TLS: the overall verification timeout expired"
description: "Why a TLS handshake through a relay times out, how to tell a silent relay from a blocked path, and which checks answer it in one minute."
date: 2026-12-10
order: 2
---

The message arrives from the client, not from chipai:

```text
TLS: the overall verification timeout expired
```

It means the TLS handshake did not finish inside the client's total budget. The certificate
was never judged good or bad: the conversation stopped earlier, while waiting for bytes.

## Three different failures look the same

A TLS timeout through a relay has three common causes, and they need different answers:

- **A silent relay.** The address accepts TCP and then never answers the TLS hello. The
  connection looks alive, which is why a port check is misleading. chipai drops such an address
  for that connection and tries the next candidate, so a single silent relay does not stall
  the request.
- **A blocked path.** The relay is fine, but the network between you and it drops the
  handshake, or a VPN kill switch does. With a split tunnel, the relay address must stay
  outside the tunnel or be carried by it; anything in between can black-hole the handshake.
- **Throttling.** The relay answers and then stops mid-transfer. The log and `chipai doctor`
  report how many bytes arrived before the stall; that number is the difference between
  "never answered" and "answered and gave up".

## What to run

```sh
chipai relay check 45.91.138.24   # probe one address against every routed surface
chipai check                      # a real agy models request through the current plan
chipai install --dry-run          # the installer's measurement, without touching the system
chipai doctor                     # an uplink row appears when every relay fails
```

`chipai relay check` prints an HTTP code per surface. A `000`, a timeout or `Could not connect`
means that address does not serve that name right now. `chipai check --matrix` shows which
protocol answers on which relay; `n/a` there means the local curl build has no flag for that
protocol, not that the relay refused it.

If every address times out, stop looking at the relays. `chipai doctor` adds an `uplink` row
when the network itself fails; if it says the network works, the relay addresses are probably
blocked rather than broken, and a different address or a VPN that carries the relay is the
next thing to try.

## What not to do

Disabling certificate verification turns a timeout into a worse problem: it hides a broken
path and still does not make the handshake finish. chipai never terminates TLS and never
replaces a certificate, so there is nothing to "accept anyway".

## When the timeout is expected

- A relay that has just been set aside after a region rejection is not used again for 30
  minutes; the next candidate is tried instead.
- A relay that accepts TCP but not TLS is dropped for the connection, and the service tries
  the next one; a request can therefore succeed after one timeout in the log.
- After a VPN reconnect, the upstream DNS is re-read within half a minute. `chipai service
  restart` forces it immediately.

The relay model and the meaning of each probe result are in
[the relay documentation](../relays.md).
