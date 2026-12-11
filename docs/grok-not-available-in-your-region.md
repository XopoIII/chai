# Grok is not available in your region

English · [Russian](ru/grok-not-available-in-your-region.md)

`grok.com` answers `403 This service is not available in your region` when the request
leaves from a network xAI does not serve. The API behind the page answers the same way, so
a client that authenticates fine can still get a 403 on the first message.

## Which layer owns the message

| What you see | Layer | Who can fix it |
| --- | --- | --- |
| `403 This service is not available in your region` | the country the request leaves from | a relay in a supported country |
| A sign-in that completes and a chat that still fails | the same | the same |
| A message about the plan or the quota | the plan | the plan, or time |
| A verification step on the X account | the account | the account |

## Confirm the layer

```sh
chipai probe https://grok.com     # the status the proxied path receives
chipai doctor                     # relay, uplink, DNS, service, conflicts
```

A `403` with the region sentence is the server's answer, not a dead relay. `chipai doctor`
shows a relay that never answered separately, so the two are not confused.

## What chipai does

- Routes `grok.com`, `grok.x.ai`, `api.x.ai`, `console.x.ai`, `accounts.x.ai`,
  `docs.x.ai` and the CDN hosts through a verified relay with scoped DNS.
- `chipai exec <cmd>` starts an xAI-backed CLI on the same path, with the proxy set for
  that command only.
- Leaves TLS end to end: the client completes the handshake with the real hostname, and no
  certificate is installed.

## What it cannot do

- Change the country stored in the account.
- Pass a verification step or a ban.
- Make xAI accept a request its own filter rejects.

## Install

```sh
curl -fsSL https://github.com/XopoIII/chipai/releases/latest/download/install.sh | sh
```

`chipai install` writes the service and the DNS rules, then makes one live request and names
the layer that refused. See [the comparison](comparison.md) and [browser access](browser-web.md).
