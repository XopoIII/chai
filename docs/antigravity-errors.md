# The error index

English · [Russian](ru/antigravity-errors.md)

Every message below comes from a different layer. The layer decides who can fix it:
a network path, a local build, an account, or a quota. Fixing the wrong layer is why
people reinstall Antigravity, change a relay and still see the same line.

| Message | Layer | First move |
| --- | --- | --- |
| `400 User location is not supported for the API use` | network / account | the relay leaves from a country the API does not serve; if several relays from supported countries return the same `400`, check the account's country: [read](blog/user-location-not-supported.md) |
| `Your location is not eligible for this service`, `Detected location: RU` | network / account | the refusal arrived inside the TLS tunnel from the relay's exit country; `chai check` reports `region` and the service sets the relay aside |
| `Your current account is not eligible` | account | the account's country is the decision: [read](blog/account-not-eligible.md) |
| `#3501`, `You do not have a valid license`, `SUBSCRIPTION_REQUIRED` | account / licence | check the subscription or the account's access: [read](blog/antigravity-3501.md) |
| `eligible paid billing account in a supported region`, `disallowed by organization policy` | account / project | the Google Cloud project behind this session has no active billing or its policy blocks the model; switch accounts or projects, or change the project policy in Google Cloud |
| `The requested model is not available for this account`, `MODEL_NOT_AVAILABLE_FOR_ACCOUNT` | account / plan | the account or workspace plan does not include this model; pick another model or change the plan, and `chai check` reports `account` |
| `Your organization's prepaid balance is insufficient`, `Organization prepaid wallet is empty` | account / billing | the organization's prepaid AI credits are empty; ask the administrator to add funds, and `chai check` reports `account` |
| `The request timed out waiting for a response from the server` | network / transient | retry the request; the CLI marks this timeout retryable and `chai check` reports `timeout` |
| `Unable to establish a secure connection due to a TLS certificate error` | network / local trust | the client rejected the certificate; check the system clock, a corporate intercepting proxy and the OS certificate store; `chai check` reports `tls`, and chai never terminates TLS |
| `Verification Required`, `not eligible for Gemini Code Assist` | account | verify the Google account, or use another one |
| `Quota exceeded`, `Rate limit exceeded`, `Quota limit reached`, `You've reached your quota limit`, `You've reached your <plan> <limit>`, `Out of AI credits`, `Your AI credits balance is too low to continue`, `Upgrade to keep going`, `Upgrade to a Google AI plan for higher usage limits` | quota | wait for the limit to reset, pick another model, or open `/upgrade` for the account plan; a relay or patch cannot change the account plan |
| `The message size (N bytes) exceeds L MB limit` | limits / request | start a new chat or trim the conversation; the path works, and `chai check` reports `message-size` |
| `NOT_FOUND (code 404)`, `Requested entity was not found`, `The requested model was not found` | server / transient | retry once or pick another model; a shard, cache or model miss is not a relay failure (`not-found`) |
| `LoadCodeAssist response has no paid tier`, `plans of the unified session: 0 listed` | account / plan | the account has no plan or paid tier for this surface; use the right account or change the plan |
| `Agent execution terminated due to error` | client | find the step that failed: [read](blog/agent-execution-terminated.md) |
| `No models available` | mixed | three causes, one symptom: [read](blog/no-models-available.md) |
| The model list is empty after an update | client build | [read](blog/no-models-after-update.md) |
| `The file was not modified` | client | [read](blog/antigravity-file-not-modified.md) |
| `TLS` verification timeout | network | [read](blog/tls-verification-timeout.md) |
| `502 Bad Gateway` from `127.0.0.1:8899` | network, local | the proxy could not open a relay: [read](blog/agent-execution-terminated.md) |
| A browser page does not load while the CLI works | network, browser | [read](blog/relay-no-browser-answer.md) |
| `No DoH provider answered` | network | [read](blog/no-doh-provider-answered.md) |
| WiFi works, a mobile carrier does not | network | [read](blog/mobile-carriers.md) |
| Everything fails in WSL but works in Windows | network, WSL | [read](blog/antigravity-wsl2.md) |

## Three questions that identify the layer

1. **Does `chai check` pass?** It makes a real `agy models` request through the
   proxy. If it passes, the network path and the model request work, and the failure
   in the client is a tool call or a local step.
2. **What is `class`?** `region` means the address was refused and set aside (or the
   service runs `relay_rotate =` to replace the VPS egress), `unpatched` means the local
   build still carries the gate, `quota` means the relay is fine and the account hit a
   limit.
3. **Does the same account work from another network?** If it does, the layer is the
   network. If it does not, the layer is the account, and no local tool moves it.

## What a reinstall does not fix

Uninstalling and installing Antigravity again restores the same client-side gate and
signs in the same account. It is a reasonable move for a corrupted build and a waste
of time for a message that names a country, a licence or a quota.

## Collecting a report

`chai support --report` writes `chai-support.json`: service state, relay counters, the
model stamp and the environment with proxy values reduced to `set` or `unset`. It
contains no tokens, no prompts and no logs, so it is safe to attach to an issue. For
the shapes of every JSON field, see [JSON output](json.md).
