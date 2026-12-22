# Relays

English · [Russian](ru/relays.md)

A `relay` is not a VPN and not a proxy subscription. It is a public TLS
passthrough (SNI) proxy: chai opens a TCP connection to that address, sends the
TLS handshake for the real hostname, and the relay forwards the bytes without
decrypting them. The certificate still belongs to the target site, so the relay
cannot read or change traffic.

That is why `relay =` expects a bare public IPv4 address, not a `vless://` or
`ss://` link, and why a Chinese "airport" subscription or an API relay station
cannot be used: those speak a different protocol.

## Quick start

```sh
chai relay                         # open the visual relay manager
chai relay scan                    # ask Smart DNS providers and verify now
chai relay check 45.91.138.24      # test an address found anywhere
chai relay list                    # configured, cached and set-aside addresses
chai relay add 45.91.138.24        # add one address, write the config and apply it
chai relay remove 45.91.138.24     # drop it again and apply
chai relay clear                   # forget the set-aside marks
chai relay update                  # refresh relay_list from its URL or file
```

`scan` prints a ready `relay =` line; `check` probes the addresses against every
routed surface (Gemini, Antigravity, Accounts, ChatGPT, Claude, Copilot, Grok) and
prints HTTP codes. Add the result with `chai relay add` or the interactive screen:

```ini
relay = 45.91.138.24, 91.218.247.249
```

`--write` saves the verified result in the `relay_list` format:

```sh
chai relay scan --write relays.txt
```

## Adding and removing an address

```sh
chai relay add 45.91.138.24
chai relay remove 45.91.138.24
```

`add` validates the value as a public IPv4 address, skips an address that is
already configured, and rewrites the `relay` line in the config the service
reads. `remove` drops one address; when the list becomes empty the line is
removed and only Smart DNS is left. Both write the effective config and, when the
service is installed, restart it under one administrator prompt. A configured
address stays in the candidate list, but while it is set aside Smart DNS takes
its place and the configured address is tried again only when no live or
provider relay answered.

In a terminal, `chai relay` (or `chai relay manage`, or the **Relays** item in
`chai`) opens a full-screen manager over the configured addresses. It shows the
service state, each relay's counters and any set-aside mark, and lets you:

- `enter` or `c` — check the selected relay on every routed surface;
- `e` — edit the selected IPv4 address in place;
- `d` — delete it after `y`/`n` confirmation;
- `a` — add a new public IPv4 address;
- `q`, `Esc` or the left arrow — go back.

Saving closes the screen while the config is written and the service restarts,
then reopens with the refreshed list. `chai relay list` stays the plain,
script-friendly output; `chai relay` without a terminal falls back to it.

## relay_list

`relay_list` points at an HTTPS URL or a local file. The format is one public
IPv4 address per line; `#` starts a comment.

```ini
relay_list = https://raw.githubusercontent.com/XopoIII/chai/main/relays.txt
```

The repository publishes a generated list at `relays.txt`. It is a snapshot:
providers rotate their addresses, so regenerate it before a release with
`sh scripts/refresh-relays.sh`. chai always re-probes the addresses and drops a
dead one, so a stale list is a fallback problem, not a broken configuration.

## One catalog for both lists

`relays.txt` and the provider list describe two kinds of address and used to
travel separately. `catalog =` points at one versioned file that names both:

```text
# chai catalog v1
relay = 45.91.138.24
provider = 153.80.200.170
```

A bare address counts as a relay, so a plain list still works. At install time
the catalog wins over `relay_list` and `providers_list` and fills both cached
lists; a broken catalog leaves the cached ones in place. The repository publishes
[`catalog.txt`](../catalog.txt) generated from `relays.txt` and the built-in
providers.

## Built-in Smart DNS providers

`smart_dns = yes` asks these public DNS servers for their relay answers. It is
off by default; a fresh install asks before enabling it, while an existing
configuration is kept as it is. The first
value is the name shown by `chai relay scan`; a provider that does not serve a
surface is skipped after the TLS check.

Configured addresses come first, ordered by measured latency; a verified
provider relay is the fallback for a surface no configured relay served, and
takes over when the configured addresses are set aside after a region refusal.
`smart_dns_fallback = yes` allows that rescue even when `smart_dns = no`; it is
also off by default, and setting both to `no` disables provider queries completely.

| Provider | DNS servers |
| --- | --- |
| Pereval (US) | `153.80.200.170` |
| GeoHide EU | `143.20.64.192`, `5.175.161.40` |
| GeoHide US | `192.255.159.240`, `107.175.76.134` |
| GeoHide | `193.233.112.88` |
| Malw.link | `179.254.166.171`, `95.216.204.218` |
| Comss.one | `212.109.195.93` |
| Dagami | `48.102.213.179` |
| DNS-AI | `45.151.102.219` |
| MagicDNS | `217.144.190.216` |

`smart_dns_providers =` in the config replaces this list; entries are plain DNS
addresses. `chai relay scan` labels addresses from a custom list as `custom`.

The built-in list ships with the binary, and providers move between releases.
`providers_list =` points at an HTTPS URL or a local file that can be refreshed
without a new build:

```
# chai providers v1
153.80.200.170
193.233.112.88
```

The header names the format; a future `v2` is rejected instead of misread, and a
broken or empty list never removes the built-in providers. Entries are merged and
deduplicated, and `chai install` caches the list next to the service state.

### When plain DNS is filtered

A provider is asked on `udp/53` first: it is one datagram and answers instantly
where the network allows it. Some networks drop port 53 to a foreign address, and
then the provider looks dead while it is not. The same providers publish a DoH
endpoint, and chai asks it as a fallback:

| Provider | DoH endpoint | Pinned address |
| --- | --- | --- |
| Pereval | `https://free.pereval.top/dns-query` | `153.80.200.170` |
| MagicDNS | `https://dns.magicdns.ru/dns-query` | `217.144.190.216` |
| Comss.one | `https://dns.comss.one/dns-query` | `212.109.195.93` |

The hostname is pinned with `curl --resolve`, so the certificate is still
verified for the real name while the connection goes to the provider's own
address; no third-party resolver sees the name. An answer over DoH is not trusted
more than an answer over UDP: it is compared with independent resolvers and
verified with a real TLS request, like every other answer.

`smart_dns_doh = no` turns the fallback off. curl is required for it, and a custom
provider without a published endpoint keeps its plain-DNS path.

## Automatic egress rotation

A configured relay can keep the same address while its upstream exit changes. Set
`relay_rotate =` to a command the service runs when a fresh Antigravity log line reports
`User location is not supported` through the active configured relay, or after two failed
connections through it. The service runs the command with a 25 second limit and a 20 second
cooldown. On success it keeps the configured relay first and clears its set-aside mark; on
failure the normal Smart DNS fallback takes over.

A typical value is an SSH command with a dedicated key and a forced command on the relay
server that rotates the tunnel or provider egress. The command is run by the service, so
use absolute paths and a key readable by the service account. When the command reaches its
25-second limit, chai kills its whole process group, not only the shell that started it, so
the SSH client and the remote helper do not keep running behind the next attempt. The
complete VPS setup, forced command and rotation script are in
[Running your own relay server](relay-server.md).

## External sources

The relay addresses are the A records these services return for a covered
domain. Query the service for the domain you need, then verify the answer with
`chai relay check` or `curl`.

### Russian

- [xbox-dns.ru](https://xbox-dns.ru/) — Gemini, ChatGPT, Claude, Copilot.
  DoH `https://xbox-dns.ru/dns-query`; DNS `176.99.11.77`, `80.78.247.254`
  (also `111.88.96.54`, `111.88.96.55`). On our plain-DNS test it answered
  `0.0.0.0` for ChatGPT/Claude, so use its DoH path when the plain answer is a
  sinkhole.
- [Comss.one DNS](https://www.comss.ru/page.php?id=7315) — `212.109.195.93`,
  `83.220.169.155`, `195.133.25.16`; DoH `https://dns.comss.one/dns-query`.
  On our plain-DNS test it returned the real OpenAI addresses for
  `chatgpt.com`, so it was not acting as a relay for that name from here.
- [GeoHide](https://geohide.ru/) — the built-in `GeoHide*` entries. Its DNS
  returned a pool of relay addresses; the candidates we tested timed out on
  ChatGPT from our network, but they may work elsewhere.
- [aigide.me: DNS for Gemini](https://aigide.me/gemini/dns) — a periodic
  measurement of which DNS services still work for Gemini in Russia; a good
  place to discover current providers.
- [Habr: ChatGPT without a VPN](https://habr.com/ru/articles/870494/) describes
  the same Smart DNS model in Russian.

### Iranian

- [403.online](https://403.online/), [Shecan](https://shecan.ir/), Radar,
  Begzar and Electro are Smart DNS services with the same mechanism: ask their
  resolver for the blocked name and the A record is their relay.
- [SoroushMB/DNS-Master](https://github.com/SoroushMB/DNS-Master) keeps a
  catalog of Iranian DNS services in `assets/dns_catalog.json`. It lists DNS
  servers, not relays; their answers are the relays.

### Chinese

Chinese guides mostly route through VPN/TUN nodes or third-party API gateways,
not through SNI relays:

- [air-rem/antigravity-guide](https://github.com/air-rem/antigravity-guide)
  recommends a global/TUN proxy node for Antigravity.
- Chinese projects that bridge the CLI to an API relay station (AICodeMirror
  and similar) need an API key and replace the endpoint; they are not
  transparent relays and cannot be used in `relay =`.
- [confeden/Antigravity](https://github.com/confeden/Antigravity) uses its own
  paid relays under `*.relay-aiu.nova-app.eu`, discovered through their DNS
  service. They belong to that paid product, not to a free list.

### Your own relay

The most stable option is a small VPS outside the blocked region:

- [sniproxy](https://github.com/dlundquist/sniproxy) — classic TLS/SNI
  passthrough; one TCP port is enough.
- [getmeridian/meridian](https://github.com/getmeridian/meridian) — a relay/exit
  system built for AI services.

Add its public IPv4 address with `chai relay add <ip>`, put it in `relay =` by
hand, or publish a one-line list and point `relay_list` at it. TLS stays
end-to-end, so the VPS only sees encrypted bytes and the hostname. The complete
nginx stream configuration, egress-tunnel setup and `relay_rotate` recipe are in
[Running your own relay server](relay-server.md).

## Set-aside relays

A relay can pass the TLS check and still be useless. When the API answers
`400 User location is not supported`, the relay exits from a country Google does
not serve, and repeating the same request through it changes nothing.

`chai check` records that answer, sets the address that carried the request
aside for 30 minutes, and the next plan, check or service start uses another
one. The service also watches Antigravity logs every five seconds: a fresh
`User location is not supported` line runs `relay_rotate =` when set, or sets the
active configured relay aside and rebuilds the CLI pins and scoped DNS rules
through Smart DNS within seconds, without a restart. Copilot and Grok keep the configured relay. The mark expires
after 30 minutes, so the configured address is tried first again. `chai relay
list` marks it:

```
[!] relay  147.45.157.50 · set aside for 27 min · the API rejected the relay's region
```

The mark expires on its own; `chai relay clear` removes it from every address,
`chai relay clear <ip>` from one, and `chai doctor --fix` clears the list as part
of a repair. Quarantine is state, not a ban: it lives next to the Smart DNS cache
and `chai uninstall` removes it.

## Addresses known to refuse by region

Quarantine is learned after the fact, which costs one failed request and one
confusing `400`. A small built-in list names addresses that are already known to
answer `User location is not supported`, so they never win a candidate slot on
latency alone: a relay next door is often the fastest and the least useful.

The list is a hint, not a ban:

- An address named with `relay =` is tried first while live and stays a last
  resort when set aside and Smart DNS has no answer. `chai doctor` reports such
  an address instead of hiding it.
- Candidates from `relay_list`, a catalog or a Smart DNS answer are filtered
  before the first probe, and an answer that only resolves to a listed address
  leaves the group to the configured relays.
- The published catalog extends the built-in set with `deny =` lines, so the list
  can move without a release:

```text
# chai catalog v1
relay = 45.91.138.24
provider = 193.233.112.88
deny = 31.31.207.68
```

The same host may appear as a provider and as a denied exit: the line describes
the relay role only, and a provider is still asked for its DNS answer.

## Relay counters

Every probe updates `relay-stats` in the state directory: how many times an
address answered, how many times it did not, and the last latency it showed.
`chai relay list` prints them, and `relaylist::live` puts an address that failed
after the ones that answered. One success cancels one earlier failure, so a
relay recovers its place as soon as it works again. An address that was never
probed keeps the position the config gave it.

The counters are local and everything they influence is the order of the
candidates, never access: a relay that failed is still tried when nothing else
answers.

## Manual verification

```sh
nslookup chatgpt.com 153.80.200.170
curl -sS -m 10 --resolve chatgpt.com:443:<IP> -o /dev/null -w '%{http_code}\n' https://chatgpt.com/
```

Expected results:

- `200` — the relay serves the name.
- `403` for `claude.ai` — Cloudflare's challenge for the relay address. chai
  routes it anyway: the browser can solve the challenge, while the direct path
  is a hard region block.
- `404` for `api.individual.githubcopilot.com` — normal for the API root; the
  relay is reachable.
- `000`, a timeout or `Could not connect` — the relay does not serve that name,
  is blocked, or is dead. Try the next address.

`chai relay check` does the same for every surface at once and prints the codes.

Note: with chai installed, Windows NRPT rules answer Google names locally, so
`nslookup gemini.google.com 1.1.1.1` returns the chai relay, not Google. Use
`chai web --dry-run` or `chai relay scan` for those names.

## Caveats

- Provider relays are third-party and move without notice. Verify before adding
  and expect to refresh the list.
- A relay can be alive for one name and refuse another; that is why `scan` and
  `check` probe the real hostname instead of pinging the address.
- Do not hammer a provider with repeated scans. `smart_dns` caches verified
  answers for half an hour; use `scan` when you are actually choosing an
  address.
