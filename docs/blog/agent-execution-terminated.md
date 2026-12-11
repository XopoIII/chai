---
title: "Agent execution terminated due to error: where to look first"
description: "A generic client message hides the real cause in the log. The order of three commands that find it, and the codes that mean different things."
date: 2026-12-10
order: 7
---

The client stops a run and shows a line that names nothing:

```text
Agent execution terminated due to error
```

The message means a step of the run failed. It does not say which step, and it is not specific
to chipai: a failed model request, a tool call or a write can all end a run this way. The useful
question is which of them failed, and for a network tool the answer is in the log.

## Three commands, in this order

```sh
chipai status        # service, proxy socket, browser rules, agy, model, relay
chipai check         # a real `agy models` request, names the relay and the failure class
chipai doctor        # read-only, also reports foreign tools and the uplink
```

`chipai check` is the one that separates a network failure from everything else. If it succeeds,
the relay path and the model request work, and the terminated run was probably a tool call or
a local step. If it fails, the `class` in `chipai check --json` names the reason: `region`,
`quota`, `auth`, `timeout`, `unpatched` or `http`.

## The three failure shapes that look identical in the client

- **No answer at all.** The run stops after a pause. `chipai status` shows the relay row failing
  or the proxy not listening. `chipai service restart` is the first move when the proxy is down.
- **`502 Bad Gateway`.** The loopback proxy could not open any relay. It retries the whole set
  for five seconds first, so a short reconnect usually passes; a longer outage surfaces as
  `502`. A VPN that was just connected or disconnected is the usual trigger.
- **An answer that stops mid-transfer.** The relay throttles. The log and `chipai doctor` report
  how many bytes arrived before the stall; that number distinguishes throttling from a refusal.

Each has a different fix: restart the service, wait out the reconnect, or change the relay.
Treating all three as "the model is broken" leads to reinstalling, which fixes none.

## Find the log

| Platform | Log |
| --- | --- |
| macOS | `/usr/local/var/log/chipai.log` |
| Linux | `journalctl -u chipai` |
| Windows | `%ProgramData%\chipai\data\chipai.log` (`chipai support` appends its tail) |

`chipai support` writes `chipai-support.txt` with the status, the doctor output, the environment
(proxy values redacted) and the end of the service log. That file is what a report needs; the
raw client message alone is not.

## What the run may also be telling you

A terminated run is not always the network. A tool call that writes a file can fail on
permissions, and a malformed request can fail on the client side. The difference is
reproducibility: if the same step fails at the same point every time, look at that step; if it
fails at random points with pauses before it, look at the relay and the service.

## What not to do

- Reinstall everything after the first message: you lose the state that explains it.
- Send a screenshot of the message without `chipai support`: nobody can tell a region refusal
  from a throttle by the text.
- Paste a token or a cookie into a report to "show the request": the report needs the failure
  class and the relay, not credentials.

The full troubleshooting list, including WSL and the browser surfaces, is in
[the troubleshooting documentation](../troubleshooting.md).
