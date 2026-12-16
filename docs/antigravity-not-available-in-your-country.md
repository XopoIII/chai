# Antigravity is not available in your country

English · [Russian](ru/antigravity-not-available-in-your-country.md)

The message has more than one shape, and each shape has a different owner:

| What you see | Layer | Who can fix it |
| --- | --- | --- |
| `Antigravity is not available in your country yet` | the client gate plus the account's country | an eligible account, and a client that no longer asks |
| `400 User location is not supported for the API use` | the country the request leaves from | a relay in a supported country |
| `Your current account is not eligible` | the country stored in the Google account | an eligible account |
| `#3501`, `SUBSCRIPTION_REQUIRED` | the licence on the account | the account's subscription |

The first three look like one problem and are not. A relay changes the address a
request leaves from; it does not move the country Google keeps on the account. The
client-side copy of that check can be removed locally, and the server can still
refuse.

## Which one you have

```sh
chai check        # one real `agy models` request through the proxy
chai doctor       # read-only: relay, uplink, local build, conflicts
```

`chai check` names the class:

- `region` - the address was refused and set aside. The network is the layer.
- `unpatched` - the local build still carries the eligibility gate. The client is
  the layer.
- `quota` - the address is fine and the account hit a limit.
- `auth` - the sign-in is not valid.

If `chai check` passes and the app still refuses, the remaining layer is the
account.

## The order that works

1. **Open a path for the right names.** `chai install` writes the service, the
   proxy and the DNS rules, then makes one live request. A VPN does the same for
   all traffic; a relay does it for the names that need it.
2. **Remove the client-side gate, if the build carries it.** `chai patch apply`
   renames one same-length literal inside the Antigravity language server and keeps
   the original bytes. It survives until an app update replaces the server, which
   `chai install`, `chai update` and `chai doctor --fix` patch again.
3. **Use an account whose country is supported.** This is the only step that
   changes the answer when Google refuses on its side. The Antigravity FAQ lists
   the supported countries; a relay does not edit that list.
4. **Check the licence and the quota.** `#3501` and a quota message are about the
   account, not about the network.

## What does not help

- A different relay, port or protocol for the account message: the refusal does not
  depend on the address.
- Reinstalling Antigravity: the fresh copy arrives with the same gate and signs in
  the same account.
- Clearing cookies or changing the browser: the app's session is separate, and the
  check is on the server side.
- A hosts file alone: it pins an address, it does not open a path for the API the
  client actually calls.

## What a relay does fix

`400 User location is not supported` is a network answer. The request reached
Google and Google rejected the exit country. A verified relay in a supported
country, with TLS left end to end, is the fix; chai sets aside an address that
answers this way so the next plan starts elsewhere. For a configured VPS relay,
`relay_rotate =` rotates its egress first and keeps it active; the server setup is in
[Running your own relay server](relay-server.md).

For the per-surface view, see [Antigravity in Russia](antigravity-in-russia.md).
For the message-by-message index, see [the error index](antigravity-errors.md).
