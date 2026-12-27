# FAQ

English · [Russian](ru/faq.md)

## Is chai a VPN?

No. A VPN moves all of your traffic through a tunnel and usually changes the exit
country for everything. chai opens a path for a short list of names: the Antigravity
CLI, the editor extensions and the AI websites, through a relay it verifies. Every
other connection stays direct, with the network you already have.

## Does chai read or decrypt my traffic?

No. The relay is an SNI passthrough: chai opens a TCP connection to the relay, sends
the TLS handshake for the real hostname, and the bytes are forwarded without being
decrypted. The certificate belongs to the target site, and chai installs no root
certificate. A tool that does install one is doing something different.

## Does it change the country of my Google account?

No. The account's country is stored by Google and a relay changes only the address a
request leaves from. The optional `chai patch` removes a client-side copy of the
eligibility check; if Google still refuses on the server side, only an eligible
account helps.

## Does it bypass payment or a subscription?

No. `#3501`, `SUBSCRIPTION_REQUIRED` and a quota error are answered by Google's
servers. chai names the class and stops there.

## Is it free?

Yes. MIT licence, no account, no paid tier, no telemetry and no analytics. The relays
are public addresses, and the Smart DNS providers are third-party services with their
own terms.

## Can I run my own relay?

Yes. A small VPS with nginx stream SNI passthrough and a public IPv4 address is enough;
`chai relay add <ip>` adds it. If the API rejects the VPS egress by region, route only
nginx's TCP 443 connections through a clean tunnel or configure `relay_rotate =` to rotate
the server egress automatically. See [Running your own relay server](relay-server.md).

## What does it change on my system?

Only `chai install` writes: a background service, scoped DNS rules, a block in
`~/.zshenv`, the binary and a configuration file. The menu, `chai run` and `chai check`
change nothing, and `chai uninstall` removes every file that was written.

## Will it survive an Antigravity update?

The network path survives: the relay, the DNS rules and the service do not depend on
the version. The patch does not survive a replaced language server, which is where the
gate lives. `chai install`, `chai update` and `chai doctor --fix` patch every copy they
find, so one command after an update is enough.

## Why does the browser still show the region error while the CLI works?

The CLI uses the proxy variable from the shell; a browser usually ignores it and may
run its own encrypted DNS. The browser needs the local DNS relay from `chai web` and
its secure DNS turned off. See [Gemini in Russia](gemini-in-russia.md).

## Does it work with VS Code, Cursor and Windsurf?

The extensions inherit the proxy block that `chai install` writes, and the language
server patch covers the copies it finds, including WSL. Editor-specific proxy settings
in `settings.json` are reported by `chai doctor` when they point at a dead proxy.

## Does chai patch the Gemini desktop app, or use resolver blackhole rules?

No. chai does not patch Gemini Desktop, and it never installs a rule such as
`--host-resolver-rules="MAP * ~NOTFOUND"`: blackholing name resolution stops Chromium from
finding a proxy too, which surfaces as `ERR_TUNNEL_CONNECTION_FAILED`, failed uploads and a
broken microphone. chai answers its own browser names with the relay address and leaves every
other name to the normal resolver, while the CLI uses the loopback proxy. If another tool
patches `Gemini.exe`, disable its background task rather than only its menu switch.

## Does it work on a phone?

No. chai is a desktop tool: macOS, Linux and Windows 11 with WSL2. A phone needs a VPN
or a network that does not need any of this.

## Can I use it together with a VPN?

Yes. chai routes only its own names and answers only its own DNS, so a full-tunnel VPN
simply carries the relay traffic. With a split tunnel, keep the relay addresses
outside the tunnel and re-check after a network change. `chai doctor` names an active
TUN in a `tun` row, and on Windows `tun_bypass = yes` keeps the relay and Smart DNS
endpoints outside it with `/32` routes through the physical gateway.

## Will my real IP leak if a relay fails?

Not through chai's own path when `fail_closed = yes` is set in the configuration. In that
mode the DNS table always keeps the relay-capable browser groups (Gemini, Antigravity,
OAuth, Accounts, ChatGPT, Claude) and the configured CLI hosts: a name previously routed
keeps its last relay when a fresh plan cannot verify another one, and a protected name
that has never had a relay is answered with no address (NODATA) instead of being
forwarded to the real resolver. The loopback proxy refuses a protected host marked
blocked with a 502 instead of dialling it directly; hosts outside chai's names still pass
through the proxy for other tools. The shell block keeps the proxy variables even when the
liveness probe fails, so a dead service becomes a refused connection rather than a silent
direct one. Copilot and Grok stay direct by design when no relay serves them, and traffic
that does not go through chai's names, proxy or DNS is still your normal network; only a
VPN or firewall block covers everything.

## Which language does the console use?

English by default. When the system locale is Russian (the Windows UI language or user
locale `ru-*`, or `LC_ALL`/`LC_MESSAGES`/`LANG`/`LANGUAGE` starting with `ru` on Unix),
console messages, the menu and `chai --help` switch to Russian. Set `CHAI_LANG=ru` or
`CHAI_LANG=en` to choose explicitly; JSON output, log fields and internal values stay
English so scripts and support reports keep working.

## What is the most common mistake?

Treating every refusal as a network problem. `User location is not supported` is about
the address; `Your current account is not eligible`, `#3501` and a quota are not.
[The error index](antigravity-errors.md) sorts the messages by the layer that owns
them.

## Where do I start?

[Antigravity in Russia](antigravity-in-russia.md) for the geography,
[verify the setup](verify.md) for the three commands, and
[troubleshooting](troubleshooting.md) when something is wrong right now.
