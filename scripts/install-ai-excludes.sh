#!/usr/bin/env sh
# Install the AI-assistant patterns into a git exclude file.
#
# By default the patterns go into .git/info/exclude of this repository. With --global they
# go into the user's global core.excludesFile, which keeps agent working notes out of every
# repository on the machine.
set -e

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PATTERNS="$ROOT/.gitignore.ai"
[ -f "$PATTERNS" ] || { echo "missing $PATTERNS" >&2; exit 1; }

if [ "${1:-}" = "--global" ]; then
    target="$(git config --global --get core.excludesFile || true)"
    if [ -z "$target" ]; then
        target="$HOME/.config/git/ignore"
    fi
    mkdir -p "$(dirname "$target")"
else
    target="$ROOT/.git/info/exclude"
    mkdir -p "$ROOT/.git/info"
fi

marker="# chipai: AI assistant files"
if grep -qF "$marker" "$target" 2>/dev/null; then
    echo "AI patterns already installed in $target"
    exit 0
fi

{
    echo ""
    echo "$marker"
    cat "$PATTERNS"
} >> "$target"

echo "installed AI patterns into $target"
