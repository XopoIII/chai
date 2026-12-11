---
title: "No models available: relay, account or build?"
description: "An empty model list has three different causes. One real request tells them apart faster than any log."
date: 2026-12-10
order: 5
---

The CLI or the app shows a short line and stops:

```text
No models available
```

The list is empty because the model request did not return a usable answer. That can be the
relay, the account or the local build, and the three need different fixes. A green status
screen does not narrow it down: rows that only prove the service and the relay are alive are
not proof that a model answered.

## Ask for a real request

```sh
chipai check        # runs `agy models` through the proxy and records the result
chipai status       # model  answered 5 min ago - 12 models
```

`chipai check` is the only check backed by a real request. It also prints the relay that carried
it, and `--json` adds the failure class next to the relay:

| `class` | What it means |
| --- | --- |
| `region` | the relay exits in a country the API does not serve |
| `quota` | the account or the address hit a rate or usage limit |
| `auth` | the token or the account was rejected |
| `timeout` | the handshake or the answer did not finish in time |
| `unpatched` | the local binary still carries the client-side gate |
| `http` | an unexpected status that none of the above explains |

That row is exactly what a support report needs: it separates "the account is fine, this
address is not" from "this build cannot ask at all".

## Three paths from the same message

**The relay.** A `region` or `timeout` class, or a relay that answers TLS and then never
answers the API. `chipai relay check <ip>` probes the address against every surface, and
`chipai relay list` shows which addresses are set aside. A relay that was set aside after a
region rejection is not used again for 30 minutes.

**The account.** The client-side gate shows up as "not eligible" before any model list is
requested. `chipai patch status` prints one row per copy: `stock` means that copy still carries
the gate. Note that a server-side block is different: the patch removes a local check, not a
decision made on Google's side.

**The build.** Two `agy` installations are a classic. `chipai doctor` lists them as `agy
installs`; the first one in `PATH` is the one that runs. The other is invisible until a check
runs it. `chipai status --verbose` shows the full path of the build in effect.

## What not to do

- Reinstalling chipai: the message comes from the request, not from the installation.
- Restarting the browser: `agy` does not use it.
- Waiting for the list to refill: it refills when a request succeeds, not with time.

## When the row stays empty

If `chipai check` succeeds and `chipai status` still has no `model` row, the state directory is
not writable or the service runs under another account. `chipai doctor` prints the config and
state paths it uses, which is enough to see which of the two it is.

The failure classes, the set-aside list and the relay counters are described in
[the relay documentation](../relays.md).
