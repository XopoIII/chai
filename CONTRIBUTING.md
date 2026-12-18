# Contributing

## Before a pull request

```sh
cargo fmt --all
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo deny check
cargo machete
sh scripts/check-file-size.sh
sh scripts/check-english.sh
```

All of them must be clean. The tree is at zero warnings and stays there.

## Sign-off

Every commit carries a Developer Certificate of Origin sign-off. There is no CLA.

```sh
git commit -s -m "proxy: try the next relay when one fails"
```

The sign-off certifies that you wrote the change or have the right to submit it under the
project license, per <https://developercertificate.org/>.

## Language

English is the canonical language of the repository: code, comments, documentation and
commit messages. The exceptions are mirrors kept next to the original: a translated
top-level README named `README.<lang>.md` (for example `README.ru.md`), a translated
changelog named `CHANGELOG.<lang>.md` (`CHANGELOG.ru.md`) and translated documentation under
`docs/<lang>/`. Update the original and the mirror in the same pull request;
`scripts/check-english.sh` rejects non-English text outside the mirrors and
`scripts/check-docs.sh` checks that every mirror has its original.

## Scope

- Keep the proxy transparent: no TLS interception, no certificate replacement.
- Do not write to system files. State belongs to the process tree or the journal.
- New behaviour needs a test; new CLI behaviour needs a line in `chai --help`.
