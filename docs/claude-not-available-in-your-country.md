# Claude is not available in your country

English · [Russian](ru/claude-not-available-in-your-country.md)

Claude refuses the session before it reads a prompt: the page says it is not available in
your country or region, and the API answers a refusal with no model response. That is the
country the request leaves from. Signing in again, clearing cookies or reinstalling the
browser does not change it.

## Which layer owns the message

| What you see | Layer | Who can fix it |
| --- | --- | --- |
| `Claude is not available in your region` on `claude.ai` | the country the request leaves from | a relay in a supported country |
| A refusal from `api.anthropic.com` with no answer | the same | the same |
| `Your account has been disabled`, or an identity check | the account | Anthropic support |
| A usage limit or a plan message | the plan | the plan, or time |

Only the first two are the network. The other two are answered after the request arrives,
and no local tool moves them.

## Confirm the layer

```sh
chipai probe https://claude.ai     # the status the proxied path receives
chipai doctor                      # relay, uplink, DNS, service, conflicts
```

A `403` from `chipai probe` is the server's answer to the address the request left from; it
is not a broken relay. `chipai doctor` reports a relay that never answered as a separate
row, so the two failures are not confused.

## What chipai does

- Routes `claude.ai`, `claude.com`, `anthropic.com`, `api.anthropic.com` and
  `console.anthropic.com` through a verified relay with scoped DNS, so the browser and the
  API leave from the relay's country.
- `chipai exec claude` starts the Claude CLI on the same path, with `HTTPS_PROXY` set for
  that command only.
- Leaves TLS end to end: the client completes the handshake with the real hostname, and no
  certificate is installed.

## What it cannot do

- Change the country stored in the Anthropic account.
- Bypass an identity check, a ban or a payment.
- Make Anthropic accept a request its own filter rejects. Moderation answers inside TLS,
  after chipai has opened the path.

## Install

```sh
curl -fsSL https://github.com/XopoIII/chipai/releases/latest/download/install.sh | sh
```

`chipai install` writes the service and the DNS rules, then makes one live request and names
the layer that refused. See [the comparison](comparison.md) for how this differs from a VPN,
and [relays](relays.md) for what a relay is and how to verify one.
