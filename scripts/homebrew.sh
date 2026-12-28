#!/usr/bin/env bash
# homebrew.sh cask|formula vX.Y.Z SHA256SUMS [signed|unsigned]: the Homebrew
# Cask (macOS app) or Formula (Linux) for a release, written to standard
# output. Used by .github/workflows/release.yml to update ack3rs/homebrew-tap.
# An unsigned cask (the app ad-hoc signed, not notarised) takes the
# quarantine flag off the app after installing it, so Gatekeeper lets it open.
set -euo pipefail

kind="$1" tag="$2" sums="$3" signing="${4:-signed}"
case "$signing" in
signed | unsigned) ;;
*)
  echo "homebrew.sh: fourth argument is signed or unsigned" >&2
  exit 1
  ;;
esac
version="${tag#v}"
repo="https://github.com/ack3rs/ackyDevelop"
desc="Native code editor for Go, HTML and HTMX, with Git and a terminal"

sum() {
  local file="ackyDevelop-$version-$1"
  local line
  line="$(awk -v f="$file" '$2 == f || $2 == "*" f { print $1 }' "$sums")"
  [[ "$line" =~ ^[0-9a-f]{64}$ ]] || { echo "homebrew.sh: no checksum for $file" >&2; exit 1; }
  echo "$line"
}

case "$kind" in
cask)
  arm="$(sum macos-arm64.zip)"
  cat <<RUBY
# Written by scripts/homebrew.sh in $repo for each release; don't edit by hand.
cask "ackydevelop" do
  version "$version"
  sha256 "$arm"

  url "$repo/releases/download/v#{version}/ackyDevelop-#{version}-macos-arm64.zip"
  name "ackyDevelop"
  desc "$desc"
  homepage "$repo"

  # Apple silicon only: the AI features won't run on Intel Macs.
  depends_on arch: :arm64
  depends_on macos: :big_sur

  app "ackyDevelop.app"
RUBY
  if [[ "$signing" == unsigned ]]; then
    cat <<'RUBY'

  # Not notarised by Apple yet: without this, Gatekeeper won't open it.
  postflight_steps do
    run "/usr/bin/xattr", args: ["-dr", "com.apple.quarantine", "{{appdir}}/ackyDevelop.app"]
  end
RUBY
  fi
  cat <<RUBY

  zap trash: "~/Library/Application Support/ackyDevelop"
RUBY
  if [[ "$signing" == unsigned ]]; then
    cat <<'RUBY'

  caveats <<~EOS
    This build of ackyDevelop isn't notarised by Apple yet, so the cask
    took macOS's quarantine flag off it to let it open.
  EOS
RUBY
  fi
  echo end
  ;;
formula)
  x86="$(sum linux-x86_64.tar.gz)" arm="$(sum linux-aarch64.tar.gz)"
  cat <<RUBY
# Written by scripts/homebrew.sh in $repo for each release; don't edit by hand.
# On macOS, install the app instead: brew install --cask ack3rs/tap/ackydevelop
class Ackydevelop < Formula
  desc "$desc"
  homepage "$repo"
  version "$version"
  license "GPL-3.0-only"

  depends_on :linux

  on_intel do
    url "$repo/releases/download/$tag/ackyDevelop-$version-linux-x86_64.tar.gz"
    sha256 "$x86"
  end

  on_arm do
    url "$repo/releases/download/$tag/ackyDevelop-$version-linux-aarch64.tar.gz"
    sha256 "$arm"
  end

  def install
    bin.install "ackydevelop"
    doc.install Dir["docs/*"]
    # Ghostty's licence, the GPLv3 and the others that must go with it.
    pkgshare.install "licences"
  end

  test do
    assert_predicate bin/"ackydevelop", :executable?
  end
end
RUBY
  ;;
*)
  echo "homebrew.sh: first argument is cask or formula" >&2
  exit 1
  ;;
esac
