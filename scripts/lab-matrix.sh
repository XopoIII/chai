#!/usr/bin/env sh
# One acceptance pass on one machine, written to a file a person can read.
#
# This is not a CI test: it needs a real network, a signed-in `agy` and one
# machine per operating system. Run it before a release on each platform and
# keep the reports together; the interesting differences are between Windows,
# macOS and Linux and between two ISP networks.
#
# Usage: lab-matrix.sh [report-file]
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT" || exit 2

OUT="${1:-lab-matrix.txt}"

# Prefer the build in this checkout: an installed binary can be older than the
# tree, and the pass has to describe what will ship.
CHIPAI="${CHIPAI:-}"
if [ -z "$CHIPAI" ]; then
    if [ -x target/release/chipai ]; then
        CHIPAI=target/release/chipai
    elif [ -x target/debug/chipai ]; then
        CHIPAI=target/debug/chipai
    else
        CHIPAI=chipai
    fi
fi
if ! command -v "$CHIPAI" >/dev/null 2>&1; then
    echo "lab-matrix: $CHIPAI is not executable; build it or set CHIPAI=path/to/chipai" >&2
    exit 2
fi

{
    echo "# chipai lab matrix"
    echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "host: $(uname -a)"
    echo "binary: $CHIPAI"
    echo
    echo "## version"
    "$CHIPAI" --version
    echo
    echo "## status"
    "$CHIPAI" status --json
    echo
    echo "## doctor"
    "$CHIPAI" doctor --json
    echo
    echo "## live check"
    "$CHIPAI" check --json
    echo
    echo "## relays"
    "$CHIPAI" relay list
    echo
    echo "## browser dry run"
    "$CHIPAI" web --dry-run
} > "$OUT" 2>&1

echo "lab-matrix: wrote $OUT"
echo "lab-matrix: the pass is good when status has a model row with an age,"
echo "lab-matrix: doctor has no failed rows, and the live check says \"ok\":true"
