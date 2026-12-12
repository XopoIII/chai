# Homebrew

English · [Russian](ru/homebrew.md)

macOS users can install chai from the project tap:

```sh
brew trust XopoIII/chai
brew install XopoIII/chai/chai
brew upgrade chai
```

Homebrew 7 refuses to load formulas from a third-party tap until it is trusted;
`brew trust` is the one-time confirmation, and `brew install` may also ask.

The formula installs the prebuilt archive for the current architecture and verifies the
sha256 from the release `checksums.txt`. There is no build step and no dependency.

## Updates

Homebrew owns the copy in its cellar, so `chai update` refuses to replace it and points at
`brew upgrade chai` instead. The background service keeps its own copy in
`/usr/local/bin/chai`; after a `brew upgrade`, run `chai install --yes` once so the service
picks up the new binary.

## Publishing a release

`scripts/update-tap.sh [tag]` downloads `checksums.txt`, rewrites `Formula/chai.rb` in
`XopoIII/homebrew-chai` and pushes it. Without a tag it uses the latest release. Run it after
each tag; the tap is otherwise stale.

## Notarization

The macOS archives are ad-hoc signed, not notarized. Notarization needs an Apple Developer
ID and a paid membership, which the project does not have; without it macOS may ask for
confirmation the first time the downloaded binary runs. Homebrew downloads with `curl`, so
the quarantine attribute is usually absent and no prompt appears. If Gatekeeper still
blocks the binary:

```sh
xattr -d com.apple.quarantine "$(brew --prefix)/bin/chai"
```

or allow it once in System Settings → Privacy & Security.
