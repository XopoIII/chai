# chai plan

## Principle

One foreground command: preflight, proxy, `agy`, cleanup. No services, no system edits, no
leftovers. The product is trustworthy because it is reversible and observable.

## Shipped in 0.1

- Rust, edition 2024, latest stable toolchain, zero external crates.
- `chai` runs preflight, relay selection, loopback CONNECT proxy and `agy`.
- `chai doctor` and `--json` for read-only diagnostics.
- `chai revert` for journal-based restoration.
- `chai proxy` for isolated proxy debugging.
- Colours, symbols, `--plain`, `NO_COLOR`, ANSI on Windows.
- Install scripts for Unix and Windows; CI matrix on three operating systems.
- Strict gates: clippy pedantic, rustfmt, cargo-deny, cargo-machete, file-size, English-only.

## Next

1. Relay discovery through public unblock DNS (DoH), with health checks and rotation.
2. Optional `agy` patch manager: backup, idempotent apply, `--ephemeral`, revert.
3. Re-check and re-patch after `agy` self-updates.
4. Failure handling when a relay dies mid-session (retry and re-route).
5. Provider profiles: `chai claude`, `chai codex`, and others sharing the egress layer.
6. Releases: Homebrew tap, Scoop, winget; binary signing.

## Definition of done

- `chai` starts `agy` and the model answers.
- After exit there are no processes and no changed system files.
- `kill -9` followed by a restart restores state.
- `doctor` explains failures in plain language.
- One-command install on macOS, Linux and Windows.
