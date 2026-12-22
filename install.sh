#!/usr/bin/env sh
# chai installer: macOS / Linux
set -eu

REPO="${CHAI_REPO:-XopoIII/chai}"
INSTALL_DIR="${CHAI_INSTALL_DIR:-$HOME/.local/bin}"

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

printf '\n  chai installer\n'
printf '  %s\n\n' "----------------------------------------------"

name="chai-$os-$arch"
url="https://github.com/$REPO/releases/latest/download/$name.tar.gz"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

step 1 "downloading $url"
curl -fsSL "$url" -o "$tmp/chai.tar.gz"

step 2 "verifying sha256"
checksums_url="https://github.com/$REPO/releases/latest/download/checksums.txt"
expected=""
if curl -fsSL "$checksums_url" -o "$tmp/checksums.txt" 2>/dev/null; then
    expected=$(awk -v file="$name.tar.gz" '$2 == file { print $1 }' "$tmp/checksums.txt" | head -1)
fi
if [ -n "$expected" ]; then
    if command -v shasum >/dev/null 2>&1; then
        actual=$(shasum -a 256 "$tmp/chai.tar.gz" | awk '{print $1}')
    else
        actual=$(sha256sum "$tmp/chai.tar.gz" | awk '{print $1}')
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
tar -xzf "$tmp/chai.tar.gz" -C "$tmp"
bin="$(find "$tmp" -type f -name chai -perm -u+x | head -1)"
[ -n "$bin" ] || bin="$tmp/$name/chai"
[ -f "$bin" ] || { echo "binary not found in archive" >&2; exit 1; }

step 4 "installing to $INSTALL_DIR/chai"
mkdir -p "$INSTALL_DIR"
install -m 0755 "$bin" "$INSTALL_DIR/chai"

step 5 "checking PATH"
case ":$PATH:" in
  *":$INSTALL_DIR:"*) echo "        already present" ;;
  *) echo "        add to PATH: export PATH=\"$INSTALL_DIR:\$PATH\"" ;;
esac

echo
echo "  installed: $INSTALL_DIR/chai"
"$INSTALL_DIR/chai" --version || true
echo

# `curl | sh` leaves stdin on the script, so the installed command reads the
# terminal directly when one is attached. chai asks its own questions (service,
# updates, free relays) exactly once, so the installer does not ask them again.
if [ -t 1 ] && [ -r /dev/tty ]; then
    if ! "$INSTALL_DIR/chai" install < /dev/tty; then
        echo "next: run \`chai\` for the menu, or \`chai install\` to keep it running at boot"
    fi
else
    echo "next: run \`chai\` for the menu, or \`chai install\` to keep it running at boot"
fi
