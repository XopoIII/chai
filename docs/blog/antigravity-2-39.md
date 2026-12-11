---
title: "Antigravity 2.39 replaced the language server: patch again"
description: "The version moved the gate into a new file in a new directory. What chipai discovers, what the patch does, and the check that proves it worked."
date: 2026-12-10
order: 13
---

Antigravity 2.39 is not a network change. It replaces the language server, which is the file
that carries the client-side account gate. An installation that was patched before the update
is stock after it, and the app shows the eligibility refusal again.

## What moved

- The new language server is a new binary with a new version, in a new versioned directory. In
  WSL the directory moves too, so a fix that hard-codes the old path stops finding it.
- The gate still lives in the language server, not in the Electron bundle. That is why the app
  can look unchanged while its behaviour changes: the checked file is elsewhere.
- A write through `\\wsl.localhost` drops the executable bit. The app checks `test -x` before
  re-downloading the server, so a patched copy that lost the bit looks broken; chipai restores
  `chmod 755` through `wsl.exe`.

## What the patch does with the new file

`chipai patch` finds every copy it can see: the CLI, the Windows app bundle, the macOS bundle, a
Linux install, and each WSL distribution. For the language server it renames the `ineligible`
literal to `inexigible`. The string keeps its length, so the file size and every offset stay
the same and the inverse rename is exact. The CLI keeps its own verified four-byte signature.

Discovery follows the version directory, so 2.39's new location is found without a new chipai
release.

## The sequence after updating

1. Quit the app, including the tray process.
2. `chipai update` (or install the new app first, then run `chipai patch apply`).
3. `chipai patch status`: one row per copy, with `stock` or `patched`.
4. `chipai patch apply` if any row says `stock`.
5. Start the app, then `chipai patch status` again.
6. `chipai check` for a real model request.

`chipai install`, `chipai update` and `chipai doctor --fix` run the patch pass automatically; the
manual step is only needed when the app updated on its own. `--no-patch` skips it on purpose.

## When the patch is not the answer

- The class in `chipai check` is `region` or `timeout`: the update was a coincidence; the relay
  is the problem.
- `chipai patch status` says `patched` and the app still refuses: the remaining refusal is
  server-side. The account's country is the thing to change; the patch removes a local check,
  not Google's decision. The difference between the two location errors is described in
  [the eligibility article](account-not-eligible.md).
- The app still runs the old process: restart it. A running process keeps the binary it
  started with.

## Known limits

Each app update is a new binary and needs the patch again. The Electron bundle is not patched,
because the gate is not there. And a server-side block stays a server-side block: no local
patch moves an account to another country.

The command table, the restore path and the discovery details are in
[the patch documentation](../patch.md).
