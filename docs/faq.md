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

## Does it work on a phone?

No. chai is a desktop tool: macOS, Linux and Windows 11 with WSL2. A phone needs a VPN
or a network that does not need any of this.

## Can I use it together with a VPN?

Yes. chai routes only its own names and answers only its own DNS, so a full-tunnel VPN
simply carries the relay traffic. With a split tunnel, keep the relay addresses
outside the tunnel and re-check after a network change.

## What is the most common mistake?

Treating every refusal as a network problem. `User location is not supported` is about
the address; `Your current account is not eligible`, `#3501` and a quota are not.
[The error index](antigravity-errors.md) sorts the messages by the layer that owns
them.

## Where do I start?

[Antigravity in Russia](antigravity-in-russia.md) for the geography,
[verify the setup](verify.md) for the three commands, and
[troubleshooting](troubleshooting.md) when something is wrong right now.
