#!/bin/sh
# Regenerate the published relay list from the built-in Smart DNS providers.
#
# The list is a snapshot: providers rotate their addresses. Run this before a
# release, review the diff, and commit relays.txt.
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

cargo run --quiet -- relay scan --write relays.txt
