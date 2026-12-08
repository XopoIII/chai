#!/usr/bin/env sh
# chai installer: macOS / Linux
set -eu

REPO="${CHAI_REPO:-XopoIII/chai}"
INSTALL_DIR="${CHAI_INSTALL_DIR:-$HOME/.local/bin}"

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

name="chai-$os-$arch"
url="https://github.com/$REPO/releases/latest/download/$name.tar.gz"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "downloading $url"
curl -fsSL "$url" -o "$tmp/chai.tar.gz"
tar -xzf "$tmp/chai.tar.gz" -C "$tmp"
bin="$(find "$tmp" -type f -name chai -perm -u+x | head -1)"
[ -n "$bin" ] || bin="$tmp/$name/chai"
[ -f "$bin" ] || { echo "binary not found in archive" >&2; exit 1; }

mkdir -p "$INSTALL_DIR"
install -m 0755 "$bin" "$INSTALL_DIR/chai"
echo "installed: $INSTALL_DIR/chai"
"$INSTALL_DIR/chai" --version || true

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) echo "add to PATH: export PATH=\"$INSTALL_DIR:\$PATH\"" ;;
esac
