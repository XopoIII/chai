# Verify the setup

English · [Russian](ru/verify.md)

A green screen is not evidence. Antigravity can be patched, the service running and
the browser rules installed while the model request still fails, because the failure
is one layer further out. Five commands, in this order, answer the question with a
name instead of a guess.

## Steps

1. **Read the current state.** `chai status` prints one row per part: `service`,
   `proxy`, `browser`, `agy`, `model`, `relay`. A row that says `stale` or `down` is
   the first thing to fix, because every later check depends on it.
2. **Make one real request.** `chai check` runs `agy models` through the proxy and
   prints the relay that carried it and a `class`. `ok` means the path works and the
   model list is not empty; `region` means the exit address was refused and set
   aside; `unpatched` means the local build still has the client-side gate.
3. **Check for conflicts.** `chai doctor` is read-only. It reports relay probes,
   the uplink, hosts pins left by another tool, a stale proxy variable, a foreign
   resolver rule, an unfinished journal and the local DNS answer.
4. **Probe one URL when a single surface fails.** `chai probe <url>` opens the same
   path and prints `via` (`relay` or `direct`) and the HTTP status. A `401`, `403` or
   `404` is the server's answer: the path works, and another relay will not change
   the status.
5. **Keep the evidence.** `chai support --report` writes `chai-support.json` with the
   same facts and no secrets, and `chai doctor --json` gives the raw rows for a
   script. Attach the first one to an issue.

## What a healthy run looks like

| Row | Good | Bad, and what it means |
| --- | --- | --- |
| `service` | `running · starts at boot` | `installed but stopped`: `chai service restart` |
| `proxy` | `127.0.0.1:8899 · listening` | `cannot bind`: another process owns the port |
| `browser` | `N domains · rules written` | `no rules yet`: `chai web`, or port 53 is busy |
| `agy` | a version and a path | `not found`: install the CLI or fix `PATH` |
| `model` | `answered <age> ago · N models` | `no successful check yet`: run `chai check` |
| `relay` | an address with latency | `no relay answered`: the uplink or the addresses |

## Reading `class`

`class` in `chai check --json` is the field to branch on, not the exit code alone:

| `class` | Meaning | Next move |
| --- | --- | --- |
| `ok` | the request succeeded and listed models | nothing |
| `region` | the relay leaves from an unsupported country | rotate it with `relay_rotate =`, add another relay, or wait for the quarantine to expire |
| `quota` | the account hit a limit | wait, or choose another model |
| `auth` | the sign-in is not valid | sign in again |
| `timeout` | nothing answered in time | check the uplink and the relay |
| `unpatched` | the local build still has the gate | `chai patch apply` |
| `http` | the server answered with an error status | read the status; a relay will not fix it |

## For scripts and monitoring

```sh
chai doctor --json | jq -e '[.checks[] | select(.ok|not)] | length == 0'
chai check --json  | jq -e '.ok'
```

`chai doctor` exits with `1` when a row is false, so it can gate a job without parsing
text. The JSON shapes are documented in [JSON output](json.md) and are stable per
schema version.

## When the answer is the account

If `chai check` says `region` and a second relay in a supported country also says
`region`, the account is the layer that is left. That is the point to stop changing
the network and read [the error index](antigravity-errors.md) instead. For a configured
VPS relay, `relay_rotate =` can rotate the server egress automatically after a refusal or
two connection failures; see [Running your own relay server](relay-server.md).
