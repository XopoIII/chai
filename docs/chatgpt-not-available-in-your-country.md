# ChatGPT is not available in your country

English · [Russian](ru/chatgpt-not-available-in-your-country.md)

`chatgpt.com` answers `ChatGPT is not available in your country` when the request leaves
from a network OpenAI does not serve. The page may load and the sign-in may fail at
`auth.openai.com`, which is the same refusal one step later. It is a network decision,
not a cookie or a browser problem.

## Which layer owns the message

| What you see | Layer | Who can fix it |
| --- | --- | --- |
| `ChatGPT is not available in your country` | the country the request leaves from | a relay in a supported country |
| Sign-in loops on `auth.openai.com` | the same | the same |
| `Unusual activity has been detected`, or a verification step | the account | OpenAI support |
| A message about the plan or the usage limit | the plan | the plan, or time |

The first two are the network. The third is a risk decision made on the account, and the
fourth is the plan; neither depends on the address the request leaves from.

## Confirm the layer

```sh
chai probe https://chatgpt.com     # the status the proxied path receives
chai doctor                        # relay, uplink, DNS, service, conflicts
```

The sign-in flow uses its own host, so a page that loads is not proof: `chai web --group
chatgpt --dry-run` lists every name the group routes before anything is written.

## What chai does

- Routes `chatgpt.com`, `chat.openai.com`, `openai.com`, `auth.openai.com` and
  `api.openai.com` through a verified relay with scoped DNS, so the page, the sign-in and
  the API leave from the same country.
- `chai exec <cmd>` starts an OpenAI-backed CLI on the same path, with the proxy set for
  that command only.
- Routes the Codex CLI installer and package host `releases.openai.com` with the ChatGPT
  group, so `chai exec codex update` keeps its download on the verified relay path.
- Leaves TLS end to end: the client completes the handshake with the real hostname, and no
  certificate is installed.

## Codex CLI

The Codex CLI has no client-side country gate: after the network refusal there is nothing
to patch in its binary, and region eligibility is decided by OpenAI on the server. Use
`chai exec codex` for requests and `chai exec codex update` for updates; both inherit the
ChatGPT route. With `--strict` on [telemetry](telemetry.md), Statsig feature gates are
off, which can hide gated features; it does not change account eligibility.

## What it cannot do

- Move the country stored in the OpenAI account.
- Pass a risk check, a verification step or a ban.
- Make OpenAI accept a request its own filter rejects, including moderation.

## Install

```sh
curl -fsSL https://github.com/XopoIII/chai/releases/latest/download/install.sh | sh
```

`chai install` writes the service and the DNS rules, then makes one live request and names
the layer that refused. See [the comparison](comparison.md) and [browser access](browser-web.md).
