#!/usr/bin/env sh
# chipai installer: macOS / Linux
set -eu

REPO="${CHIPAI_REPO:-XopoIII/chipai}"
INSTALL_DIR="${CHIPAI_INSTALL_DIR:-$HOME/.local/bin}"

step() {
  printf '  [%s/5] %s\n' "$1" "$2"
}

os="$(uname -s | tr '[:upper:]' '[:lower:]')"
arch="$(uname -m)"
case "$arch" in
  arm64|aarch64) arch="arm64" ;;
  x86_64|amd64) arch="x86_64" ;;
  *) echo "unsupported architecture: $arch" >&2; exit 1 ;;
esac
case "$os" in
  darwin) ;; 
  linux) ;;
  *) echo "unsupported OS: $os (use install.ps1 on Windows)" >&2; exit 1 ;;
esac

printf '\n  chipai installer\n'
printf '  %s\n\n' "----------------------------------------------"

name="chipai-$os-$arch"
url="https://github.com/$REPO/releases/latest/download/$name.tar.gz"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

step 1 "downloading $url"
curl -fsSL "$url" -o "$tmp/chipai.tar.gz"

step 2 "verifying sha256"
checksums_url="https://github.com/$REPO/releases/latest/download/checksums.txt"
expected=""
if curl -fsSL "$checksums_url" -o "$tmp/checksums.txt" 2>/dev/null; then
    expected=$(awk -v file="$name.tar.gz" '$2 == file { print $1 }' "$tmp/checksums.txt" | head -1)
fi
if [ -n "$expected" ]; then
    if command -v shasum >/dev/null 2>&1; then
        actual=$(shasum -a 256 "$tmp/chipai.tar.gz" | awk '{print $1}')
    else
        actual=$(sha256sum "$tmp/chipai.tar.gz" | awk '{print $1}')
    fi
    if [ "$expected" != "$actual" ]; then
        echo "checksum mismatch for $name.tar.gz" >&2
        exit 1
    fi
    echo "        sha256 ok"
else
    echo "        checksums.txt unavailable, skipping verification"
fi

step 3 "unpacking"
tar -xzf "$tmp/chipai.tar.gz" -C "$tmp"
bin="$(find "$tmp" -type f -name chipai -perm -u+x | head -1)"
[ -n "$bin" ] || bin="$tmp/$name/chipai"
[ -f "$bin" ] || { echo "binary not found in archive" >&2; exit 1; }

step 4 "installing to $INSTALL_DIR/chipai"
mkdir -p "$INSTALL_DIR"
install -m 0755 "$bin" "$INSTALL_DIR/chipai"

step 5 "checking PATH"
case ":$PATH:" in
  *":$INSTALL_DIR:"*) echo "        already present" ;;
  *) echo "        add to PATH: export PATH=\"$INSTALL_DIR:\$PATH\"" ;;
esac

echo
echo "  installed: $INSTALL_DIR/chipai"
"$INSTALL_DIR/chipai" --version || true
echo

# `curl | sh` leaves stdin on the script, so the installed command reads the
# terminal directly when one is attached. chipai asks its own questions (service,
# updates) exactly once, so the installer does not ask them again.
if [ -t 1 ] && [ -r /dev/tty ]; then
    if ! "$INSTALL_DIR/chipai" install < /dev/tty; then
        echo "next: run \`chipai\` for the menu, or \`chipai install\` to keep it running at boot"
    fi
else
    echo "next: run \`chipai\` for the menu, or \`chipai install\` to keep it running at boot"
fi
