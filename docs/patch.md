# Patch: the account gate in `agy`, the language server and the IDE

English · [Russian](ru/patch.md)

After sign-in, Google answers `loadCodeAssist` with an `ineligibleTiers` field when the
account is registered in a country Antigravity does not serve. The client reads that field
and shows "this account is not eligible". The check is client-side, so `chai patch` removes
it from every binary that carries it. The original bytes are backed up first, and the change
is reversible.

Before a stock binary is rewritten, chai verifies that it is an official build: Google's
team identifier in the macOS signature, a valid Google LLC Authenticode signer on Windows,
or an ELF Go binary carrying Go build info on Linux. A file that fails the check is left
untouched and reported.

```
chai patch status     # every copy, its version and state
chai patch apply      # patch every copy found, no questions
chai patch restore    # put the originals back (--yes)
```

Before a stock copy is rewritten, chai stops the process that holds it: `agy` for the CLI,
`language_server` for the app (the Windows process, or the one in each WSL distribution) and
the Antigravity app itself when the IDE gate `main.js` or `app.asar` is replaced. When the
IDE is running, `chai patch apply` closes it after a confirmation unless `--yes` is passed;
the menu, `chai install` and `chai doctor --fix` close it directly. The app starts a new
server from the patched file, so no old build keeps running from memory.
Every copy is named with its size before the check, and a spinner runs while it is patched.

`chai install`, `chai update` and `chai doctor --fix` run `apply` themselves, so an update
of Antigravity or of chai does not leave a stock binary behind for long.

## Three kinds of gate

| Target | Where it lives | Method |
| --- | --- | --- |
| `agy` / `agy.exe` | every installation on `PATH`, `AGY_CLI_BIN`, `~/.local/bin`, `~/.gemini/bin`, `~/.antigravity/antigravity/bin`, `~/.antigravity/bin`, `Programs\*\bin`, `/opt/homebrew/bin`, `/usr/local/bin`, `/usr/bin`, `/snap/bin`, IDE extension folders; Homebrew and shell wrappers and a `<name>.real` sibling are resolved to the native binary | the known login and consumer-plan branch signatures, the semantic `gopclntab` login and consumer-plan gate analyzers, the adaptive free-tier branch decoder, and on 2.40+/1.6+ the `authclient.unifiedLoginEnabled` entry forced to return false and every inlined `env.IsOnOrDefault("AGY_UNIFIED_LOGIN", true)` site flipped to false |
| `language_server` / `language_server.exe` and the extension backend `~/.gemini/bin/agy` (`--hub`) | `Programs\*\resources\bin`, `~/.antigravity-server/bin/<version>/`, `~/.antigravity-server-insiders/bin/<version>/`, `~/.antigravity-hub-server/bin/<version>/`, VS Code-family extension folders, Remote-SSH server pins, inside the macOS bundle, `/opt`, `/snap/antigravity/current`, `/var/lib/snapd/snap/antigravity/current` and `~/Applications` on Linux, `~/.gemini/bin/agy`; a wrapper's `.bin` sibling is preferred | every `ineligible` literal renamed to `inexigible`; on 2.40+ also `license_required` / `licenseRequired`; on 2.40+/1.6+ the `authclient.unifiedLoginEnabled` entry forced to return false |
| IDE `main.js` / `app.asar` | `resources/app/out/.../main.js`, `app.asar` with IDE entries, extension `extension.js` | the expression after `resetIsTierGCPTos()` is replaced with `true` and space padding, keeping the file and archive length |

After the IDE gate is patched or restored, chai removes the VS Code bytecode caches
`CachedData` and `Code Cache/js` from the Antigravity user-data folders, so the next start
does not serve compiled bytecode of the old tier expression. Only those two cache paths are
removed; they are regenerated on start.

For the language server, the version label is the version directory when one exists;
otherwise chai reads `package.json` from the header of the app's `app.asar`.

The language-server patch keeps the string length: `ineligible` and `inexigible` are both
ten bytes, and so are `license_required` / `licenxe_required` and `licenseRequired` /
`licenxeRequired`. Offsets, relocations, the Go symbol table and the file size stay
untouched, so the inverse rename is exact and a stored backup is optional. Renaming the
literal also renames the protobuf field name the client decodes, which is why the field the
server sends is simply not read.

The CLI patch first applies the fixed byte signatures, then locates the login and
consumer-plan gates semantically through the Go symbol table:
`backend.(*ServerBackend).handleAuthResult.func1` and
`backend.(*ServerBackend).checkConsumerPlanEligibility` must jump to the same eligible
branch from their nil and flag checks, and the failure path must call
`backend.IneligibilityFromResult` inside a bounded instruction window (the login gate calls
it directly; the consumer-plan gate runs a callback and one more check first). On x64 the
flag comparison becomes NOPs so the earlier `test reg,reg` keeps the eligible jump taken; on
arm64 the flag load becomes `mov wF,#1`. Registers and stack offsets are free to change.
Compiler alignment NOPs before a branch (such as x64 `66 90` or multi-byte `0F 1F` padding)
are skipped when locating the gate and left in place when the flag comparison is replaced.
The adaptive free-tier decoder then covers the branch inside `checkFreeTierEligibility` and
`ValidateAndOnboardAccount`. When a build moves the check into a forward-skip loop inside
`checkFreeTierEligibility`, the decoder locates the single loop, takes its smallest exit and
analyzes only the bounded window after it for the selected-tier gate; two such loops are
reported as ambiguous instead of guessed. On 2.40+ and CLI 1.6+ the patch also locates
`authclient.unifiedLoginEnabled` through the Go symbol table, verifies the
`AGY_UNIFIED_LOGIN` literal and the `os.Getenv` → `strings.TrimSpace` → `strings.ToLower`
call chain, and forces the entry to return false so the built-in sign-in uses the classic
path. A build without that symbol is an older client and is left on its existing gates; a
symbol with an unexpected shape is refused instead of guessed. On CLI 1.6+ builds the CLI
also inlines `cli/env/env.IsOnOrDefault("AGY_UNIFIED_LOGIN", true)` at each call site, so
the analyzer verifies the symbol, the 17-byte literal and every call, then flips all sites
together (`mov ecx,1` to `mov ecx,0` on x64; the `defaultVal` load to `mov x2,xzr` on
arm64, or the call itself to `mov w0,#0` when the compiler hoisted and shares `x2=1` with
an adjacent flag store). A mixed or unrecognized site refuses the CLI patch instead of
writing a partial state. A build that rearranges those instructions still patches; an
ambiguous or partially patched shape is reported and left untouched. The symbol-table
reader handles Go 1.26+ binaries whose pcHeader leaves
`textStart` zero and keeps it in `runtime.firstmoduledata`, Go 1.28 builds whose record
lives in `.go.module` (`__go_module` on macOS) with ELF relative relocations, and PE builds
where the table is folded into `.rdata` instead of its own section. On ELF arm64 the
moduledata slots can keep a relative offset in the file while `.rela.dyn` holds the absolute
address; the relocation is authoritative there, so the reader reaches the real `textStart`
and finds the same CLI gates on arm64 as on x64. After a Windows patch
the PE checksum is recalculated, the stale Authenticode directory and `FORCE_INTEGRITY`
flag are cleared, and a trailing certificate table is dropped.

A copy with neither the literal nor its replacement is left alone: that is an unknown build,
and chai reports it instead of writing a guess into a 200 MB binary.

A partially patched copy is reported as `partially patched` and `chai patch apply` finishes
the remaining literals. The IDE patch replaces the tier expression with `true` and spaces of
the same length, so the script and archive offsets stay fixed. Archives whose IDE script
entry carries `integrity` metadata are refused instead of rewritten.

## What is found automatically

- Windows: `%LOCALAPPDATA%\Programs\*\resources\bin\language_server.exe`.
- The WSL side of a Windows install, for every running distribution and for the root and
  ordinary home directories through `\\wsl.localhost`: server bins under
  `~/.antigravity-server/bin/<version>/`, the extension backend `~/.gemini/bin/agy`,
  VS Code-family extension folders under `~/.vscode*` / `~/.vscode-server*`, and the
  ordinary Linux prefixes `/opt`, `/usr/share` and snap mounts. Stopped distributions are
  not read, because touching their UNC path starts them.
- macOS: `/Applications/Antigravity.app/Contents/Resources/bin/language_server` and the
  user's own `Applications` folder. A Homebrew cask `agy` symlink is resolved through its
  `.homebrew-command-wrappers` script to the real binary beside it.
- Linux: `/opt/antigravity`, `/opt/Antigravity`, `/usr/share/antigravity`, the Snap mounts
  `/snap/antigravity/current` and `/var/lib/snapd/snap/antigravity/current`, the
  `~/Applications` installs (including the `antigravity-app` launcher) and install roots
  found through `PATH`. Snap mounts are read-only: they are listed for `chai patch status`,
  and `chai patch apply` refuses them with a clear message instead of a write error.
- The Remote-SSH hub server: `~/.antigravity-hub-server/bin/<version>/language_server`.
- A language-server wrapper is skipped when a sibling `.bin` binary exists; the `.bin`
  file is patched instead.
- VS Code-family extension folders under `~/.vscode`, `~/.vscode-insiders`, `~/.cursor`,
  `~/.windsurf`, `~/.vscodium`, and Remote-SSH server directories under
  `~/.vscode-server` and `~/.vscode-server-insiders`: language servers named
  `language_server_linux_x64`, `language_server_darwin_arm64`, `language_server_windows_x64.exe`
  and their variants.
- The IDE gate: loose `main.js` and `extension.js` scripts and IDE `app.asar` archives in the
  application folders. A verified non-IDE `app.asar` from the separate app is skipped.
- The Antigravity extension backend: `~/.gemini/bin/agy` (`agy.exe` on Windows), the copy the
  extension downloads and runs with `--hub`. It carries the same gate literals as the
  language server; an unrecognised build stays untouched and is reported as unsupported.

Every copy is patched, not only the one in `PATH`: the Windows app starts the Windows
server, and a WSL workspace starts the Linux one inside the distribution.

## The macOS bundle signature

An `.app` is sealed by `Contents/_CodeSignature/CodeResources`, which records a hash of every
resource inside it — including `Contents/Resources/bin/language_server`. Rewriting that file
therefore breaks the seal even when macOS reports the binary itself as signed, and Gatekeeper
answers with "the application is damaged" instead of the usual warning.

Before any write inside a bundle, chai reads the signature of the app's main executable.
When Library Validation is enabled without an exception, ad-hoc signing would drop the Team
ID and the app may stop launching, so the patch stops unless
`--macos-disable-library-validation` is passed. With the flag, only
`com.apple.security.cs.disable-library-validation=true` is added to the main executable's
entitlements; the other entitlements, identifier, signing flags and Hardened Runtime are
passed back to `codesign` and read back afterwards. A failure rolls the resource back.

chai signs the patched binary ad hoc and then re-signs the enclosing bundle with those
preserved flags and entitlements, which rewrites the seal over the new bytes. A bundle
whose seal is already valid is not re-signed. An IDE `app.asar` or script inside the bundle
is rewritten in place and the enclosing bundle is re-signed the same way. If signing or
verification fails, the original resource is put back: it still carries the signature
Google shipped, so the untouched seal is valid again. Language servers are patched before
the IDE gate, so the last bundle signing covers every resource changed in one run.

Right before a patched file replaces the target, chai confirms the target is still
byte-identical to the buffer it analyzed and backed up. If a background update replaced the
binary in between, the patch aborts without writing, and a fresh backup is checked against
the same bytes before it is trusted.

`codesign --verify --deep --strict` runs after every re-sign and in `chai doctor`; the
doctor row quotes the first `codesign` reason (`invalid Info.plist`, a modified sealed
resource) and names the bundle when the seal does not hold.

## After an Antigravity update

The app replaces its language server, and the CLI can update `agy` in the background on its
own. A replaced binary is stock again until it is patched. While the service runs it watches
the known `agy`, language-server and IDE script/archive files, notices a new fingerprint and
re-patches the changed build right away; the service log says `updated on its own;
re-patched`. A build with no known signature is reported and left untouched, and `chai
update` may bring the signature. On Windows the service also re-checks the WSL copies of
running distributions every five minutes, so a Remote-WSL server updated inside the
distribution is re-patched without waiting for a manual `chai patch apply`.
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

`chai patch restore --yes` restores every recorded backup. A language-server copy whose
backup was deleted still has an exact inverse: `chai patch restore` falls back to the
reverse rename. The IDE gate needs its stock backup because the original identifier chain was
replaced; `chai uninstall` restores everything it patched before it removes the files.

## Limits

- The patch removes a client-side check. Google still decides what to serve: Claude and
  GPT-OSS answer from a blocked region, Gemini needs the relay path (`chai web`), and an
  account blocked server-side stays blocked.
- Antigravity CLI 1.5.28+ carries a second gate, `checkConsumerPlanEligibility`, next to the
  sign-in gate, and `checkFreeTierEligibility` checks the free tier. chai patches all of them,
  together with the language-server literals for 2.40+ and the IDE tier gate. The semantic
  gate analyzers need the Go symbol table and `IneligibilityFromResult` in the same build;
  stripped or unknown layouts are reported and left untouched.
- Antigravity's terms do not allow modifying the client. The change is local, reversible
  and made by the person who runs the command; `--no-patch` skips it during install.
- Each app update is a new binary: patch it again.
