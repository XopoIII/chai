#!/usr/bin/env sh
# Every relative link in the documentation points at a file that exists.
#
# Absolute URLs, mail links and pure anchors are skipped: they are somebody
# else's problem or stay inside one page. A link that points at a renamed file
# is exactly the kind of breakage a reader hits and a reviewer does not.
#
# Usage: check-links.sh
set -e

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

failures=0
tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT

for file in README.md README.*.md docs/*.md docs/*/*.md; do
    [ -f "$file" ] || continue
    dir=$(dirname "$file")
    grep -o '](\([^)]*\))' "$file" 2>/dev/null | sed 's/^](//; s/)$//' > "$tmp" || true
    while IFS= read -r target; do
        case "$target" in
            http://* | https://* | mailto:* | '#'*) continue ;;
        esac
        path=${target%%#*}
        [ -n "$path" ] || continue
        if [ ! -e "$dir/$path" ]; then
            echo "check-links: $file -> $target" >&2
            failures=$((failures + 1))
        fi
    done < "$tmp"
done

if [ "$failures" -ne 0 ]; then
    echo "" >&2
    echo "$failures relative link(s) point at a missing file." >&2
    exit 1
fi
