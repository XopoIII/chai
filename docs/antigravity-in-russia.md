# Antigravity in Russia

English · [Russian](ru/antigravity-in-russia.md)

Antigravity is Google's agent-first development environment: a CLI (`agy`), an IDE,
a desktop app and a set of editor extensions. Russia is not on the list of
supported countries, so a fresh installation from a Russian network ends in one of
two refusals. They look similar and are not.

| Message | What decides it | What changes it |
| --- | --- | --- |
| `400 User location is not supported for the API use` | the country the request leaves from | a relay in a supported country |
| `Your current account is not eligible` | the country stored in the Google account | an account whose country is supported |

The first is a network problem and chipai exists for it. The second is an account
property: a relay changes the address, not the account, and no local tool can move
a country that Google keeps on its side. A client-side copy of that check can be
removed (`chipai patch`), but the server may still refuse.

## What works, surface by surface

| Surface | Through chipai | Still needs |
| --- | --- | --- |
| Antigravity CLI (`agy`) | yes, relay plus the optional patch | an account Google serves |
| Antigravity IDE | yes | the same |
| Antigravity app (`language_server`) | yes, the patch covers every copy | the same |
| Gemini and AI Studio in a browser | `chipai web` | an account Google serves the page to |
| Flow, NotebookLM, Jules | routed where the relay serves them | the same |
| ChatGPT, Claude, Copilot, Grok | yes, the same relay set | their own account rules |
| Extensions in VS Code, Cursor, Windsurf, VSCodium | inherit the shell block | the editor's own settings |
| A phone or a tablet | no, chipai is desktop only | a VPN, or nothing |

Nothing in that table is a guarantee about a particular account. It says where chipai
can open a path and where the decision belongs to someone else.

## The five-minute path

```sh
chipai install     # service, scoped DNS, shell block, one live request
chipai check       # a real `agy models` request, names the relay and the class
chipai doctor      # read-only; separates a dead relay from a bad local build
```

`chipai install` measures the network once, after the password, and prints what works:
which protocols survive, which relays answer, and which names stay on the normal
resolver. The first screen is the honest answer for that network, not a promise.

If the CLI works and the browser does not, the missing piece is `chipai web`: browser
domains use a local DNS relay on `127.0.0.1:53` instead of the shell proxy.

## What chipai does not change

- The country of a Google account. A new relay changes the exit address only.
- A decision made by Google's servers: moderation, a WAF, a quota, a licence check.
- Payment or entitlements. `#3501` is an account and subscription question.
- Auth. chipai never reads a token, a cookie or a password.

`chipai probe` shows exactly what a path can do: it opens the same route and prints the
HTTP status the server returned. A `403` is the server's answer and not a broken
path, so retrying it through another relay wastes time.

## When it still fails

Start from the message, not from the tool:

- [`User location is not supported`](blog/user-location-not-supported.md) - the relay
  leaves from a country the API does not serve.
- [`Your current account is not eligible`](blog/account-not-eligible.md) - the
  account, not the address.
- [`#3501`](blog/antigravity-3501.md) - a licence or access check on the account.
- [The error index](antigravity-errors.md) - every message in one table, with the
  layer it belongs to.
- [Verify the setup](verify.md) - three commands and how to read each row.

If a page has to explain a failure before the failure happens, the useful question is
which layer answered. `chipai check` names it: `region`, `quota`, `auth`, `timeout`,
`unpatched` or `http`.
