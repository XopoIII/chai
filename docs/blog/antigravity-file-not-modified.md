---
title: "Antigravity: the file was not modified"
description: "What a patch log means by 'the file was not modified', how to find the copy that is actually running, and why an app update brings the message back."
date: 2026-12-10
order: 1
---

The line appears at the end of a patch attempt:

```text
[x] Antigravity: file not modified
```

It is not a network error and not a region error. A patcher ran, looked for the bytes it
expected, and either did not find them or could not write them. Both cases end with the same
word: the file is unchanged.

## What the message really says

Every byte patch is three steps: find the file, find the pattern inside it, write the new
bytes. "Not modified" means one of the three did not happen:

- the file found is not the one the running app uses: an old copy in `PATH`, a per-user
  install next to a machine-wide one, or the copy inside a WSL distribution;
- the version is new enough that the pattern moved, shrank or disappeared;
- the file is locked by a running process, read-only, or owned by another account.

The third case is the most common on Windows. Antigravity keeps its language server open
while it runs, and a write fails with a sharing violation that a wrapper often reports as
"not modified".

## Find the copy that is actually in play

Do not guess from the folder you remember installing into. Ask the tools:

```sh
chipai doctor            # every agy install and every Antigravity language server it can see
chipai patch status      # version, size and stock/patched for each copy
chipai status --verbose  # the full path of the build that actually runs
```

Three outcomes are worth knowing:

- `patched` in `chipai patch status` and the app still refuses: the process is older than the
  patch. Quit the app completely and start it again; a running process keeps the binary it
  started with.
- `stock` after `chipai patch apply`: the copy was found but not written, usually because it
  was locked or not writable. Close the app and repeat, or run the command with the rights
  the install needs.
- two entries for `agy` in `chipai doctor`: the first one in `PATH` is the one that runs and
  the one a patch touches. Remove the extra copy or put the wanted directory first.

`chipai patch status` prints one row per copy, including the language server inside WSL. A
patch that reports success for one row can still leave another row `stock`.

## What an update does

Antigravity replaces its language server on update. A new file is a new set of bytes, so the
old patch is gone with the old file; this is expected, not a regression. `chipai install`,
`chipai update` and `chipai doctor --fix` run the patch pass again on every copy they find.
Antigravity 2.39 moved its language server to a new versioned directory, so discovery follows
the version directory instead of a fixed path.

If you install with `--no-patch`, the pass is skipped deliberately and `chipai patch status`
will keep saying `stock`.

## What does not help

- Reinstalling chipai: the patch does not depend on the installation.
- Restarting the relay or changing DNS: the message is about a local file, not about traffic.
- Running the patcher several times in a row: the second run finds the same lock or the same
  missing pattern.

## What actually helps

1. Close Antigravity, including its tray process.
2. `chipai patch status` to see which copy is `stock`.
3. `chipai patch apply`.
4. Start the app and check `chipai patch status` again; a fresh `patched` row and a restarted
   app is the only combination that proves the patch is in use.

When the row stays `stock` after a restart, the file is either not writable or not the one
the app loads. `chipai doctor` names the path and the account it runs under, which is enough to
tell those two cases apart.

The full list of commands, the rename used for the language server and the way back are in
[the patch documentation](../patch.md).
