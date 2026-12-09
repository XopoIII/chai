#!/usr/bin/env sh
# Publish Formula/chai.rb to the Homebrew tap for one release.
#
# Usage: scripts/update-tap.sh [tag]
#
# The tag defaults to the latest GitHub release. Every platform archive is
# pinned by the sha256 from checksums.txt, so the formula never installs an
# unverified binary.

set -eu

REPO="XopoIII/chai"
TAP="XopoIII/homebrew-chai"
TAG="${1:-}"

if [ -z "$TAG" ]; then
    TAG=$(gh release view -R "$REPO" --json tagName --jq .tagName)
fi
VERSION=${TAG#v}
echo "tap: $TAP · release: $TAG"

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

curl -fsSL --noproxy '*' -o "$WORK/checksums.txt" \
    "https://github.com/$REPO/releases/download/$TAG/checksums.txt"

hash() {
    awk -v name="$1" '$2 == name { print $1 }' "$WORK/checksums.txt"
}

for asset in chai-darwin-arm64.tar.gz chai-darwin-x86_64.tar.gz \
    chai-linux-arm64.tar.gz chai-linux-x86_64.tar.gz; do
    if [ -z "$(hash "$asset")" ]; then
        echo "missing $asset in checksums.txt" >&2
        exit 1
    fi
done

if ! gh repo view "$TAP" >/dev/null 2>&1; then
    gh repo create "$TAP" --public \
        --description "Homebrew tap for chai: Antigravity CLI and AI websites in a locked region"
fi

git -c credential.helper='!gh auth git-credential' clone --depth 1 \
    "https://github.com/$TAP.git" "$WORK/tap" >/dev/null

mkdir -p "$WORK/tap/Formula"
cat > "$WORK/tap/Formula/chai.rb" <<FORMULA
# typed: false
# frozen_string_literal: true

class Chai < Formula
  desc "Menu, background service and proxy for Antigravity CLI and AI websites"
  homepage "https://github.com/XopoIII/chai"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/XopoIII/chai/releases/download/$TAG/chai-darwin-arm64.tar.gz"
      sha256 "$(hash chai-darwin-arm64.tar.gz)"
    end

    on_intel do
      url "https://github.com/XopoIII/chai/releases/download/$TAG/chai-darwin-x86_64.tar.gz"
      sha256 "$(hash chai-darwin-x86_64.tar.gz)"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/XopoIII/chai/releases/download/$TAG/chai-linux-arm64.tar.gz"
      sha256 "$(hash chai-linux-arm64.tar.gz)"
    end

    on_intel do
      url "https://github.com/XopoIII/chai/releases/download/$TAG/chai-linux-x86_64.tar.gz"
      sha256 "$(hash chai-linux-x86_64.tar.gz)"
    end
  end

  def install
    bin.install "chai"
  end

  test do
    assert_match "chai", shell_output("#{bin}/chai --version")
  end
end
FORMULA

cd "$WORK/tap"
if git ls-files --error-unmatch Formula/chai.rb >/dev/null 2>&1 \
    && git diff --quiet -- Formula/chai.rb; then
    echo "formula is already at $TAG"
    exit 0
fi
git add Formula/chai.rb
git -c user.name="chai release" -c user.email="release@chai.local" \
    commit -m "chai $VERSION"
git -c credential.helper='!gh auth git-credential' push origin HEAD
echo "published: brew install $TAP/chai"
