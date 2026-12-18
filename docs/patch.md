# Patch: the account gate in `agy` and in the language server

English · [Russian](ru/patch.md)

After sign-in, Google answers `loadCodeAssist` with an `ineligibleTiers` field when the
account is registered in a country Antigravity does not serve. The client reads that field
and shows "this account is not eligible". The check is client-side, so `chai patch` removes
it from every binary that carries it. The original bytes are backed up first, and the change
is reversible.

```
chai patch status     # every copy, its version and state
chai patch apply      # patch every copy found, no questions
chai patch restore    # put the originals back (--yes)
```

Before a stock copy is rewritten, chai stops the process that holds it: `agy` for the CLI and
`language_server` for the app (the Windows process, or the one in each WSL distribution). The
app starts a new server from the patched file, so no old build keeps running from memory.
Every copy is named with its size before the check, and a spinner runs while it is patched.

`chai install`, `chai update` and `chai doctor --fix` run `apply` themselves, so an update
of Antigravity or of chai does not leave a stock binary behind for long.

## Two kinds of gate

| Target | Where it lives | Method |
| --- | --- | --- |
| `agy` / `agy.exe` | every installation on `PATH`, `~/.antigravity/bin`, `Programs\*\bin`, IDE extension folders | the known login and consumer-plan branch signatures, plus the adaptive free-tier branch decoder |
| `language_server` / `language_server.exe` | `Programs\*\resources\bin`, `~/.antigravity-server/bin/<version>/`, `~/.antigravity-server-insiders/bin/<version>/`, inside the macOS bundle, `/opt` on Linux | every `ineligible` literal renamed to `inexigible`; on 2.40+ also `license_required` / `licenseRequired` |

The language-server patch keeps the string length: `ineligible` and `inexigible` are both
ten bytes, and so are `license_required` / `licenxe_required` and `licenseRequired` /
`licenxeRequired`. Offsets, relocations, the Go symbol table and the file size stay
untouched, so the inverse rename is exact and a stored backup is optional. Renaming the
literal also renames the protobuf field name the client decodes, which is why the field the
server sends is simply not read.

The CLI patch first applies the fixed byte signatures, then decodes the free-tier branch
inside the `checkFreeTierEligibility` and `ValidateAndOnboardAccount` functions named by the
Go symbol table. A build that rearranges those instructions still patches; an ambiguous or
partially patched shape is reported and left untouched. The symbol-table reader handles Go
1.26 binaries whose pcHeader leaves `textStart` zero and keeps it in
`runtime.firstmoduledata`, and PE builds where the table is folded into `.rdata` instead of
its own section. After a Windows patch the PE checksum is recalculated, the stale
Authenticode directory and `FORCE_INTEGRITY` flag are cleared, and a trailing certificate
table is dropped.

A copy with neither the literal nor its replacement is left alone: that is an unknown build,
and chai reports it instead of writing a guess into a 200 MB binary.

## What is found automatically

- Windows: `%LOCALAPPDATA%\Programs\*\resources\bin\language_server.exe`.
- The WSL side of a Windows install: `~/.antigravity-server/bin/<version>/language_server`
  for every distribution and for the root and ordinary home directories, reached through
  `\\wsl.localhost`.
- macOS: `/Applications/Antigravity.app/Contents/Resources/bin/language_server` and the
  user's own `Applications` folder.
- Linux: `/opt/antigravity`, `/opt/Antigravity` and `/usr/share/antigravity`.

Every copy is patched, not only the one in `PATH`: the Windows app starts the Windows
server, and a WSL workspace starts the Linux one inside the distribution.

## The macOS bundle signature

An `.app` is sealed by `Contents/_CodeSignature/CodeResources`, which records a hash of every
resource inside it — including `Contents/Resources/bin/language_server`. Rewriting that file
therefore breaks the seal even when macOS reports the binary itself as signed, and Gatekeeper
answers with "the application is damaged" instead of the usual warning.

chai signs the patched binary ad hoc and then re-signs the enclosing bundle, which rewrites
the seal over the new bytes. If the bundle cannot be signed, the original binary is put back:
it still carries the signature Google shipped, so the untouched seal is valid again.
`chai doctor` verifies the seal and names the bundle when it does not hold.

## After an Antigravity update

The app replaces its language server, and the CLI can update `agy` in the background on its
own. A replaced binary is stock again until it is patched. While the service runs it watches
the known `agy` and language-server files, notices a new fingerprint and re-patches the
changed build right away; the service log says `updated on its own; re-patched`. A build with
no known signature is reported and left untouched, and `chai update` may bring the signature.
Backups written by the service under the system state root are read by `chai patch status`
and `chai patch restore` together with the user's own backups.

On Windows the service runs as SYSTEM, so discovery also looks inside the local user profiles
for `agy` (including WinGet's `Links` directory), the app's language server and the
Antigravity logs; without that the service would only see the SYSTEM profile. `chai doctor`
lists every `agy` copy and warns when two installed versions differ.

On Windows the app checks only `test -x` before it decides to download the WSL server, so a
file written from Windows must keep the executable bit. chai sets it with `chmod 755`
through `wsl.exe`; without that the app sees a non-executable file and downloads a fresh,
stock server over the patched one.

## Reverting

`chai patch restore --yes` restores every recorded backup. A copy whose backup was deleted
still has an exact inverse: `chai patch restore` falls back to the reverse rename. `chai
uninstall` restores everything it patched before it removes the files.

## Limits

- The patch removes a client-side check. Google still decides what to serve: Claude and
  GPT-OSS answer from a blocked region, Gemini needs the relay path (`chai web`), and an
  account blocked server-side stays blocked.
- Antigravity CLI 1.5.28+ carries a second gate, `checkConsumerPlanEligibility`, next to the
  sign-in gate, and `checkFreeTierEligibility` checks the free tier. chai patches all of them,
  together with the language-server literals for 2.40+.
- Antigravity's terms do not allow modifying the client. The change is local, reversible
  and made by the person who runs the command; `--no-patch` skips it during install.
- Each app update is a new binary: patch it again.
