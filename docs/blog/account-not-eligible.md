---
title: "Your current account is not eligible"
description: "The sign-in worked and the gate is about the account's country, not the IP. What the patch removes, what it cannot, and how to check which copy is patched."
date: 2026-12-10
order: 8
---

The sign-in completes and then the app refuses:

```text
Your current account is not eligible
```

Google answered `loadCodeAssist` with an `ineligibleTiers` flag. The client reads that flag and
shows "not currently available in your location". It is an account-level check, not a network
one, which is why changing DNS or the relay does not move it.

## The gate is client-side, the decision is not

Two things are true at the same time:

- The flag is read by the client and enforced locally. `chipai patch` removes that client-side
  check from every binary that carries it: the CLI, the app's language server, the IDE and the
  copies inside each WSL distribution.
- The eligibility itself is decided by the country on the Google account. The patch does not
  and cannot change that decision.

So the patch gets you past a local refusal; if Google still refuses on the server side, only a
different account helps.

## Check which copy is actually patched

```sh
chipai patch status        # one row per copy: version, size, stock or patched
chipai patch apply         # patch every copy it finds
chipai patch restore --yes # put every original back
```

`stock` means that copy still carries the gate. The app keeps the binary it started with, so a
fresh `patched` row needs a restarted app to matter. `chipai install`, `chipai update` and
`chipai doctor --fix` run the same pass; `--no-patch` skips it on purpose.

The patch is a rename of the same length, so offsets and file size stay the same and the
inverse rename is exact. The CLI keeps its own verified four-byte signature.

## What the account's country actually depends on

- The Antigravity FAQ lists supported countries and territories. Russia is not on it;
  Kazakhstan, Armenia, Georgia and Ukraine are among those that are.
- Open the Google Terms of Service page while signed in: the country version shown there is
  the one Antigravity checks. If it is wrong, use the region-change request linked from the
  FAQ.
- A relay in a supported country changes the IP, not the account. While the account says
  Russia, the eligibility answer stays the same.

## What does not help

- A new relay, a different port or a VPN: the refusal is not about the address you leave from.
  (The *other* location error, `User location is not supported`, is about the address; this one
  is not.)
- Reinstalling Antigravity: the new copy arrives with the same client-side gate and the same
  account.
- Clearing the browser session: the app's sign-in state is separate.

## When it still refuses after the patch

Restart the app, run `chipai patch status` again, and confirm the row for the copy the app
actually loads is `patched`. If it is, the remaining refusal is server-side: the account's
country is the thing to change, or the account itself is not eligible.

The patch commands, the discovery across WSL and the exact rename are described in
[the patch documentation](../patch.md).
