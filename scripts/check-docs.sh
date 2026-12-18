#!/usr/bin/env sh
# Every English document has a Russian mirror, and the other way round.
#
# `docs/ru/<name>.md` must have `docs/<name>.md`, and every English document except the
# index must have a Russian translation. `CHANGELOG.ru.md` must have `CHANGELOG.md`. The
# check is about pairs, not about content: a translation can lag, but a missing file is a
# broken link for a reader.
#
# Usage: check-docs.sh
set -e

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

LANG_DIR="docs/ru"
status=0

for file in docs/*.md; do
    name=$(basename "$file")
    [ "$name" = "README.md" ] && continue
    if [ ! -f "$LANG_DIR/$name" ]; then
        echo "check-docs: $file has no Russian mirror at $LANG_DIR/$name" >&2
        status=1
    fi
done

for file in "$LANG_DIR"/*.md; do
    [ -e "$file" ] || continue
    name=$(basename "$file")
    [ "$name" = "README.md" ] && continue
    if [ ! -f "docs/$name" ]; then
        echo "check-docs: $file has no English original at docs/$name" >&2
        status=1
    fi
done

# The changelog is published in both languages as well.
for pair in "CHANGELOG.md CHANGELOG.ru.md" "CHANGELOG.ru.md CHANGELOG.md"; do
    file=${pair% *}
    mirror=${pair#* }
    if [ -f "$file" ] && [ ! -f "$mirror" ]; then
        echo "check-docs: $file has no mirror at $mirror" >&2
        status=1
    fi
done

# Release notes live one level deeper and follow the same rule.
for file in docs/releases/*.md; do
    [ -e "$file" ] || continue
    name=$(basename "$file")
    if [ ! -f "$LANG_DIR/releases/$name" ]; then
        echo "check-docs: $file has no Russian mirror at $LANG_DIR/releases/$name" >&2
        status=1
    fi
done

for file in "$LANG_DIR"/releases/*.md; do
    [ -e "$file" ] || continue
    name=$(basename "$file")
    if [ ! -f "docs/releases/$name" ]; then
        echo "check-docs: $file has no English original at docs/releases/$name" >&2
        status=1
    fi
done

# Blog posts are paired by slug, because the site's language switcher pairs the two pages.
for file in docs/blog/*.md; do
    [ -e "$file" ] || continue
    name=$(basename "$file")
    if [ ! -f "$LANG_DIR/blog/$name" ]; then
        echo "check-docs: $file has no Russian mirror at $LANG_DIR/blog/$name" >&2
        status=1
    fi
done

for file in "$LANG_DIR"/blog/*.md; do
    [ -e "$file" ] || continue
    name=$(basename "$file")
    if [ ! -f "docs/blog/$name" ]; then
        echo "check-docs: $file has no English original at docs/blog/$name" >&2
        status=1
    fi
done

if [ "$status" -ne 0 ]; then
    echo "" >&2
    echo "Documentation is published in both languages; add the missing file." >&2
fi

exit "$status"
