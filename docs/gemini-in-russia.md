# Gemini in Russia

English · [Russian](ru/gemini-in-russia.md)

Gemini is several products behind different endpoints, and they are not blocked in
the same way: the chat page, AI Studio, the Gemini API (`generativelanguage`), Flow
and NotebookLM each answer independently. A page that opens does not mean the API
behind it works, and the other way round.

## The browser is a different path from the CLI

The CLI and the editor read a proxy variable from the shell. Browsers mostly ignore
it, and some of them run their own encrypted DNS, which resolves a name before any
system rule is consulted.

`chipai web` covers the browser without a proxy variable:

```sh
chipai web              # rules for this session, restored on Ctrl-C
chipai web --persist    # keep them; needs the installed service
chipai web --dry-run    # print the plan, change nothing
```

It starts a local DNS relay on `127.0.0.1:53` that answers only the names in the
plan, forwards everything else to the resolver that was active before, and installs
scoped rules (`/etc/resolver` on macOS, NRPT on Windows, split DNS through
systemd-resolved on Linux). The addresses in the answer come from the relay that was
verified for that name, so the browser benefits from the same pool as the CLI.

## If the page still says the region is wrong

In this order:

1. Turn off the browser's own secure DNS: Chrome and Edge call it "Use secure DNS",
   Firefox has "DNS over HTTPS". A DoH resolver answers from its own location and
   ignores the local rule.
2. Check that the rules are the ones chipai wrote: `chipai status` has a `browser` row,
   and `chipai doctor` reports a local DNS address that does not answer.
3. Confirm the sign-in domain is routed with the rest. Google ties a browser session
   to the region it sees on `accounts.google.com`, so leaving it direct can keep the
   "not supported in your country" answer while the chat itself is proxied.
4. Probe the exact endpoint instead of guessing: `chipai probe https://gemini.google.com/`
   prints the path (`relay` or `direct`) and the status.

## What each surface needs

| Surface | Path | What can still refuse |
| --- | --- | --- |
| `gemini.google.com` | browser rules | account country, sign-in region |
| `aistudio.google.com` | browser rules | account country |
| Gemini API (`generativelanguage.googleapis.com`) | proxy variable or browser rules | API key created in an unsupported country |
| Flow and NotebookLM | browser rules where the relay serves them | account eligibility |
| Gemini desktop app | not covered | the app has its own network stack |

An API key made for an unsupported country keeps answering
`User location is not supported` even when the request leaves from a supported one:
the key carries the decision. A new key from an eligible account is the only fix.

## What is not a fix

- A different port or a restart: if a rule exists and the answer is refused, the
  address is the thing to look at.
- Reinstalling the browser or clearing cookies: the page state is separate from the
  network path.
- A VPN for everything: it works, and it also moves every other connection. chipai
  exists for the case where that is too much.

For the mechanism behind the local relay, see [browser access](browser-web.md). For
the account layer, see [Antigravity in Russia](antigravity-in-russia.md).
