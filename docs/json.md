# JSON output

Five commands speak JSON: `chai status --json`, `chai doctor --json`,
`chai check --json`, `chai probe --json` and `chai support --report` (which writes
`chai-support.json`).
They exist for scripts, monitoring and support reports, and they never contain
tokens, prompts, account names or raw logs.

## Stability

Every object carries `"schema": 1`. A new field may be added at any time and a
consumer must ignore what it does not know; the schema number changes only when
an existing field changes meaning or is removed. Ordering inside arrays follows
what the screen shows and is not part of the contract, except where a field is
documented as ordered.

## `chai status --json`

```json
{"schema":1,"chai":"0.18.0","service":{"installed":true,"active":true},
 "rows":[{"section":"NOW","level":"ok","name":"service","detail":"running · starts at boot"}]}
```

| Field | Meaning |
| --- | --- |
| `chai` | version of the binary that produced the answer |
| `service.installed` | the service unit exists |
| `service.active` | the service is running now |
| `rows[].section` | `NOW`, `TOOLS` or `FILES`, as on screen |
| `rows[].level` | `ok`, `warn` or `info`; the same mark the screen draws |
| `rows[].name` | short label: `service`, `proxy`, `browser`, `model`, `relay`, ... |
| `rows[].detail` | the human sentence shown beside the label |

## `chai doctor --json`

```json
{"schema":1,"checks":[{"name":"relay 45.91.138.24","code":"relay_probe","zone":"network",
 "severity":"ok","ok":true,"detail":"TLS ok · HTTP 404 · 846 ms"},
 {"name":"fake-ip tun","code":"fake_ip_tun","zone":"environment","severity":"critical",
  "ok":false,"detail":"the resolver answered 198.18.0.1 for a public name","advice":"exclude 198.18.0.0/15 from the tunnel's fake-ip pool, or pause the tunnel"}]}
```

| Field | Meaning |
| --- | --- |
| `checks[].name` | the row label; relay rows carry the address |
| `checks[].code` | stable identifier, for branching: `relay_probe`, `relay_region_refused`, `service`, `proxy`, `dns_rules`, `dns_udp_delivery`, `tun_route`, `fake_ip_tun`, `smart_dns`, `bundle_signature`, `config_perms`, `hosts_encoding`, `foreign_proxy`, `system_proxy`, `client_build`, `client_patch`, `model_access`, ... |
| `checks[].zone` | who can fix it: `network`, `environment`, `service`, `client`, `account`, `setup` or `unknown` |
| `checks[].severity` | `ok`, `warning`, or `critical` for a dead proxy, a stopped service and a TUN that owns DNS |
| `checks[].ok` | false when the row needs attention; the exit code is 1 if any is false |
| `checks[].detail` | what was measured, in words |
| `checks[].advice` | present only on a failed row: the one action that moves it |

`code` is the field to branch on. A sentence may be rewritten between releases and a relay
address is part of `name`, so neither is stable enough for a script.

The doctor exits with 1 when at least one row is `false`, so it can gate a script
without parsing the text.

`chai doctor --from <file>` reads this document back and replays it: no probe, no network,
the same rows, the same exit code. A report attached to an issue can be read on another
machine, and a broken report is refused with a sentence instead of being half-read.

## `chai check --json`

```json
{"schema":1,"ok":true,"models":20,"code":0,"timed_out":false,
 "class":"ok","relay":"45.91.138.24","detail":"ok","error_id":null}
```

| Field | Meaning |
| --- | --- |
| `ok` | the request succeeded and listed at least one model |
| `models` | number of models the CLI listed |
| `code` | the `agy` exit code, `-1` when it never exited |
| `timed_out` | the command was killed after 90 seconds |
| `class` | `ok`, `region`, `quota`, `auth`, `timeout`, `tls`, `unpatched`, `message-size`, `not-found`, `plans`, `account`, `verification` or `http` |
| `relay` | the address that carried the request; empty when no proxy was used |
| `detail` | one sentence naming the same class |
| `error_id` | the `Error ID` printed by a verification refusal, `null` otherwise |

`class` is the field to branch on: `region` means the relay is wrong and was set
aside, `unpatched` means the local build still has the eligibility gate, and
`quota` means the relay is fine and the account hit a quota, credit or plan limit.
`message-size` is a server 400 for an oversized conversation, `not-found` is a transient
Google `NOT_FOUND (code 404)` shard or model miss, `plans` covers the plans/no-paid-tier
gate, `account` covers the licence, billing, prepaid-balance, organization-policy and
model-availability refusals, `tls` means the client rejected a certificate (check the
clock, proxy and OS trust store), and `verification` belongs to the account layer:
complete the Google verification in the browser with the same account and retry.

## `chai probe --json`

```json
{"schema":1,"url":"https://example.com/v1/models","via":"relay","http":401,
 "milliseconds":412,"bytes":45,"ok":true,"error":null,"note":null,"note_level":null}
```

| Field | Meaning |
| --- | --- |
| `url` | the address that was checked, with userinfo and query removed |
| `via` | `relay` when the host is routed, `direct` otherwise |
| `http` | the status the server returned; `0` when nothing answered |
| `milliseconds` | total time of the request |
| `bytes` | size of the discarded body |
| `ok` | the server answered; any status counts, including 4xx and 5xx |
| `error` | why nothing answered, `null` when the server did |
| `note` | why the probe did not use the proxy, `null` when it did |
| `note_level` | `warn` when the proxy was down, `info` for an `http://` URL |

`ok` is not "the request succeeded": it means the path carried it and the server
answered. Inspect `http` for the decision, and do not retry a 4xx through another
relay.

## `chai support --report`

Writes `chai-support.json` in the current directory.

```json
{"schema":1,"chai":"0.18.0","os":"windows","arch":"x86_64",
 "service":{"installed":true,"active":true},
 "model":{"seconds_ago":120,"models":20},
 "config":{"relays":["45.91.138.24"],"hosts":["daily-cloudcode-pa.googleapis.com"],"smart_dns":true,"proxy_port":8899},
 "relays":[{"ip":"45.91.138.24","ok":2,"fail":0,"last_ms":829,"set_aside":false}],
 "quarantine":[],
 "environment":{"https_proxy":"unset","cloud_code_url":"https://daily-cloudcode-pa.googleapis.com"}}
```

| Field | Meaning |
| --- | --- |
| `model` | `null` until a live check succeeds; otherwise the age and the model count |
| `config.relays` | the addresses the config names, not the ones Smart DNS found |
| `relays[].ok` / `fail` | counters from real probes; one success cancels one failure |
| `relays[].last_ms` | last measured latency, `0` when it never answered |
| `relays[].set_aside` | the address is in the region quarantine |
| `quarantine[].seconds_left` | seconds until the address is tried again |
| `environment` | proxy variables are reported as `set` or `unset`, never with a value |

## Reading it

```sh
chai status --json | jq -r '.rows[] | select(.name=="model") | .detail'
chai doctor --json  | jq -e '[.checks[] | select(.ok|not)] | length == 0'
chai check --json   | jq -e '.ok'
chai probe https://example.com/ --json | jq -e '.ok'
```
