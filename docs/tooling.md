# Tooling

English · [Russian](ru/tooling.md)

Strict settings for the languages this project uses or may add. The principle: the
toolchain is always current, the tree is at zero findings, and every suppression carries a
reason.

## Rust

- Latest stable, pinned through `rust-toolchain.toml` (`channel = "stable"`).
- Edition 2024.
- Zero external crates by default; a new dependency must remove more code than it adds and
  pass `cargo deny`.
- Lints live in `Cargo.toml` (`[lints.rust]`, `[lints.clippy]`): clippy `all = deny`,
  `pedantic = warn`, and restriction lints for `unwrap`, `expect`, `panic`, `dbg!`, `todo`,
  `unimplemented`, `float_cmp`, `get_unwrap`.
- `rustfmt.toml`: edition 2024, `max_width = 100`, LF.
- `clippy.toml`: complexity thresholds, `BTreeMap` instead of `HashMap` for deterministic
  output, no `std::env::set_var` or `remove_var`.
- `deny.toml`: advisories, licenses, sources; unknown registries and git sources rejected.
- `cargo machete` for unused dependencies.
- Files are capped at 500 lines (`scripts/check-file-size.sh`).
- Gaps that CI fills:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo deny check
cargo machete
```

## Acceptance pass

`scripts/lab-matrix.sh` writes one report per machine: version, `chai status --json`,
`chai doctor --json`, a live `chai check --json`, the relay list and a browser dry run. Run it
before a release on Windows, macOS and Linux, from at least two ISP networks, and compare the
reports. The pass is good when the status has a `model` row with an age, the doctor has no
failed rows and the live check says `"ok":true`.

The pass is deliberately not a CI job: it needs a real network, a signed-in `agy` and a
machine per operating system. CI keeps the scheduled `network.yml` job for the part that can
run anywhere: it asks the public providers and keeps the doctor report as an artefact, and it
never fails a pull request.

## Upstream checks

`tests/upstream-versions.json` pins the official Linux x64 App and CLI archives with their
versions and checksums. `tests/verify_upstream_versions.py` compares the pins with Google's
download page, the CLI manifest service and the VS Code extension registries; the scheduled
`upstream.yml` workflow opens or updates an issue when they drift. `tests/verify_upstream_artifacts.py`
downloads the pinned archives, verifies their hashes and runs the ignored `official_*` Rust
tests against disposable copies:

```sh
python3 tests/verify_upstream_versions.py --self-test
python3 tests/verify_upstream_artifacts.py --current-only
```

The fixture tests never execute the downloaded App or CLI binaries.

## Go (if a Go tool is added)

- **Latest Go release, currently 1.27.4.** The `go` directive in `go.mod` matches it.
- Formatting and imports: `gofumpt` and `goimports`, grouped by `gci`.
- Static analysis: `staticcheck`, `go vet` with `shadow`, `govulncheck`.
- Linting: `golangci-lint` v2 with a strict baseline:

```yaml
version: "2"
run:
  timeout: 5m
linters:
  default: none
  enable:
    - errcheck
    - govet
    - ineffassign
    - staticcheck
    - unused
    - bodyclose
    - copyloopvar
    - errorlint
    - exhaustive
    - gci
    - gofumpt
    - gosec
    - misspell
    - musttag
    - nilerr
    - noctx
    - prealloc
    - revive
    - rowserrcheck
    - sqlclosecheck
    - usestdlibvars
    - wastedassign
  settings:
    govet:
      enable-all: true
      disable:
        - fieldalignment
    revive:
      rules:
        - name: exported
        - name: package-comments
  exclusions:
    generated: strict
formatters:
  enable:
    - gofumpt
    - gci
```

- Commands:

```sh
gofumpt -w .
go vet ./...
staticcheck ./...
govulncheck ./...
go test -race -shuffle=on -cover ./...
golangci-lint run
```

- Tools are declared with the `tool` directive in `go.mod` (Go 1.24+) so versions travel
  with the module.
