---
title: "What a useful bug report contains"
description: "The six facts that turn 'it does not work' into something reproducible, and the one command that collects most of them without leaking credentials."
date: 2026-12-10
order: 19
---

A report that says "Antigravity does not work" cannot be answered: the same words cover a
region block, a silent relay, an unpatched binary and a locked file. A report with six facts
can be answered without a second round of questions.

## The six facts

1. **The exact message and the step.** Copy the text, and say where it appeared: sign-in,
   model list, a run, the browser, the installer.
2. **Versions.** `chipai --version`, the Antigravity version, and the language-server version if
   the patch is involved.
3. **Platform.** macOS, Windows, Linux, or Windows with WSL2, including the networking mode
   (`wslinfo --networking-mode`) when WSL is in play.
4. **Network path.** Direct, a VPN, or a relay, and the relay address that carried the failing
   request. Public IPs are not secrets; they are the most useful part.
5. **What changed.** An app update, a `chipai update`, a new VPN, a new network. Most failures
   have a "before" that worked.
6. **Reproduction.** The shortest sequence that produces it, and whether it happens every time
   or at random.

## The command that collects the rest

```sh
chipai support
```

It writes `chipai-support.txt` with the status, the doctor output, the environment (proxy values
redacted) and the end of the service log. `chipai support --report` produces the same in the
project's JSON format. The JSON shapes of `status`, `doctor`, `check` and `support --report`
are described in [the JSON documentation](../json.md).

If you only want to point at one row, `chipai check --json` has the failure class and the relay
next to each other:

```json
{"class":"region","relay":"45.91.138.24"}
```

That single pair separates "this address is wrong" from "this build is wrong".

## Where the log is

| Platform | Log |
| --- | --- |
| macOS | `/usr/local/var/log/chipai.log` |
| Linux | `journalctl -u chipai` |
| Windows | `%ProgramData%\chipai\data\chipai.log` |

The log is truncated at service start once it passes 1 MB; if the failure is old, the log may
already be gone, which is why the `chipai support` bundle is worth attaching at the time.

## What to leave out

- Tokens, cookies, session identifiers, account email addresses. Nothing in a useful report
  needs them.
- Screenshots of the message alone: the text is searchable, the picture is not.
- Several unrelated problems in one report: they get one answer each and one thread cannot hold
  both.

## What to do with the report

Attach it to the project's own tracker or documentation discussion. Do not paste it into
another product's issues as a "me too": the maintainers there cannot see your machine, and the
next reader will not find the answer. If a thread helped, say what exactly helped and with
which version; that is the part that makes a report useful to strangers.

The failure classes and the order of checks are in
[the troubleshooting documentation](../troubleshooting.md).
