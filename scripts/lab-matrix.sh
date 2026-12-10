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
CHAI="${CHAI:-}"
if [ -z "$CHAI" ]; then
    if [ -x target/release/chai ]; then
        CHAI=target/release/chai
    elif [ -x target/debug/chai ]; then
        CHAI=target/debug/chai
    else
        CHAI=chai
    fi
fi
if ! command -v "$CHAI" >/dev/null 2>&1; then
    echo "lab-matrix: $CHAI is not executable; build it or set CHAI=path/to/chai" >&2
    exit 2
fi

{
    echo "# chai lab matrix"
    echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "host: $(uname -a)"
    echo "binary: $CHAI"
    echo
    echo "## version"
    "$CHAI" --version
    echo
    echo "## status"
    "$CHAI" status --json
    echo
    echo "## doctor"
    "$CHAI" doctor --json
    echo
    echo "## live check"
    "$CHAI" check --json
    echo
    echo "## relays"
    "$CHAI" relay list
    echo
    echo "## browser dry run"
    "$CHAI" web --dry-run
} > "$OUT" 2>&1

echo "lab-matrix: wrote $OUT"
echo "lab-matrix: the pass is good when status has a model row with an age,"
echo "lab-matrix: doctor has no failed rows, and the live check says \"ok\":true"
