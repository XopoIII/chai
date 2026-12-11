---
title: "#3501: an issue number is not a diagnosis"
description: "Why a thread's number does not transfer to your machine, and the five facts that let you compare your case with it."
date: 2026-12-10
order: 9
---

A search for an error often lands on a thread with a number: `#3501`, `#3488`, `#3512`. The
number is memorable, and that is the trap: it identifies a conversation about one machine, one
version and one moment, not a rule about your installation.

## What a thread actually contains

An issue is a report plus a discussion. The report has a version, an operating system, an exact
error and whatever the author tried. The discussion has guesses, partial reproductions and
sometimes a fix that applied to one environment. When you match only the last line of the
error, you are matching the least specific part of the whole thread.

## The five facts to compare

Before assuming a thread is about you, line up these five:

1. **The exact message and the step.** "Terminated due to error" at login is not the same as
   at a model request or at a file write.
2. **The version.** An app or CLI version, and separately the language-server version: they
   update independently.
3. **The platform.** macOS, Windows, a Linux install, or Windows with WSL2 are different code
   paths; a WSL fix does not apply to a native install.
4. **The network path.** Direct, a VPN, or a relay. A thread that never used a relay cannot
   confirm or deny a relay problem.
5. **The outcome.** Whether the author resolved it, and what exactly changed. A closed thread
   is not a solved thread.

## How to collect your own five

```sh
chipai status           # service, proxy, browser rules, agy, model, relay
chipai check --json     # real request, failure class, relay that carried it
chipai doctor           # installs, foreign tools, uplink
chipai support          # a bundle with the status, doctor output and the log tail
```

With those four, the comparison takes a minute: either your version, platform and failure class
match the thread, or they do not. If they do not, the thread is background, not a fix.

## What a number cannot tell you

- Whether the reporter had two `agy` installations and patched the wrong one.
- Whether the refusal was the account's country or the relay's exit country. The two errors
  about "location" have different fixes.
- Whether the fix was a reinstall that also changed the version, which hides the real cause.
- Whether the thread predates the version you run.

## If nothing matches

Write the case down with the five facts and the `chipai support` bundle. A report that names the
version, the failure class and the relay is useful to everyone; a report that repeats an issue
number is useful to nobody. And if you maintain a tool, publish the case on your own
documentation instead of adding a "me too" to somebody else's tracker: the next reader will
find it there.

The failure classes and the commands that produce them are in
[the troubleshooting documentation](../troubleshooting.md).
