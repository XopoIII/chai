# Copilot is not available in your location

English · [Russian](ru/copilot-not-available-in-your-location.md)

GitHub Copilot answers `403 forbidden: access denied` on `api.githubcopilot.com`, or
`Copilot is not available in your location` when the IDE exchanges its token on
`api.github.com`. Both are 403s from a network GitHub does not serve. The GitHub website
itself keeps working, which is why the failure looks like a Copilot bug and is not one.

## Which layer owns the message

| What you see | Layer | Who can fix it |
| --- | --- | --- |
| `403 forbidden: access denied` from the chat API | the country the request leaves from | a relay in a supported country |
| `Copilot is not available in your location` during sign-in | the same | the same |
| `Copilot is not enabled for this account` | the plan | the GitHub plan or the organisation |
| A rate limit or a seat message | the plan | the plan, or time |

`github.com` stays direct: only the API hosts are routed, so browsing and git are unaffected.

## Confirm the layer

```sh
chipai probe https://api.githubcopilot.com     # the proxied status
chipai doctor                                  # relay, uplink, DNS, service
```

A page that works on `github.com` and a `403` from the Copilot API is the exact shape of a
location block: one host is served and the other is not.

## What chipai does

- Routes the Copilot API only: `api.github.com`, `api.githubcopilot.com`,
  `api.individual.githubcopilot.com` and `copilot-proxy.githubusercontent.com`.
- Keeps `github.com` on the direct path, so the site, git and the token exchange that
  already works are untouched.
- Leaves TLS end to end: the client completes the handshake with the real hostname, and no
  certificate is installed.

## What it cannot do

- Enable Copilot on an account or an organisation that does not have it.
- Change the country stored in the GitHub account.
- Bypass a seat, a payment or an organisation policy.

## Install

```sh
curl -fsSL https://github.com/XopoIII/chipai/releases/latest/download/install.sh | sh
```

`chipai install` writes the service and the DNS rules, then makes one live request and names
the layer that refused. See [the comparison](comparison.md) and [relays](relays.md).
