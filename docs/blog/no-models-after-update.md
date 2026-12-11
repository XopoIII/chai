---
title: "No models after an update: the language server was replaced"
description: "An Antigravity update installs a new language server, and the patch goes with the old file. The five-minute sequence that puts it back."
date: 2026-12-10
order: 10
---

The app worked before the update and now the model list is empty. Very often nothing about the
network changed: the update replaced the file that the patch had modified.

## Why the patch disappears

A byte patch changes a specific file. Antigravity ships its account gate inside the language
server, and an update writes a new language server with a new version and a new set of bytes.
The old file keeps the old patch; the new file is stock. Nothing is broken in the patch
process: it has nothing to patch until it is asked to patch the new file.

Two updates make this more visible:

- **A moved version directory.** Antigravity 2.39 puts the language server in a new versioned
  directory. Discovery follows the directory, so the new copy is found, but only when a patch
  pass actually runs.
- **A WSL copy.** A write through `\\wsl.localhost` drops the executable bit. The app checks
  `test -x` before it re-downloads the server, so a patched copy that lost the bit looks
  broken; chipai restores `chmod 755` through `wsl.exe`.

## The sequence

1. Close the app, including the tray process.
2. Update chipai and the app to the versions you intend to run.
3. `chipai patch status` to see the copies and their state.
4. `chipai patch apply`.
5. Start the app, then `chipai patch status` again: the row for the copy the app loads must say
   `patched`.
6. `chipai check` for a real model request.

`chipai install`, `chipai update` and `chipai doctor --fix` run the same pass automatically, so step 4
is only needed when the app was updated on its own. `--no-patch` skips the pass deliberately.

## If the list is still empty

`chipai check` now answers the question the update did not:

- `region` or `timeout`: the update was a coincidence; the relay is the problem.
- `unpatched`: the new build still carries the gate, which usually means the patch pass did not
  find it. `chipai update` and then `chipai patch apply` once more.
- `quota`, `auth`, `http`: neither the update nor the patch; the class names the next place to
  look.

`chipai doctor` lists every `agy` install when there is more than one. The first one in `PATH`
is the one that runs, so an old copy can keep winning after an update added a second one.

## What does not help

- Reinstalling the app: the new copy arrives with the same client-side gate.
- Restoring an old backup: `chipai patch restore --yes` puts the original bytes back; it does not
  move you forward.
- A new relay: the patch is about a local check, not about the exit country. If the class is
  `region`, the relay is the fix, but only then.
- Waiting: the list does not refill by itself after a new binary appears.

The patch commands, the WSL discovery and the limits of the client-side patch are described in
[the patch documentation](../patch.md).
