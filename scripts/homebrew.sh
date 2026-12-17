#!/usr/bin/env bash
# homebrew.sh cask|formula vX.Y.Z SHA256SUMS: the Homebrew Cask (macOS app)
# or Formula (Linux) for a release, written to standard output. Used by
# .github/workflows/release.yml to update ack3rs/homebrew-tap.
set -euo pipefail

kind="$1" tag="$2" sums="$3"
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
  arm="$(sum macos-arm64.zip)" intel="$(sum macos-x86_64.zip)"
  cat <<RUBY
# Written by scripts/homebrew.sh in $repo for each release; don't edit by hand.
cask "ackydevelop" do
  arch arm: "arm64", intel: "x86_64"

  version "$version"
  sha256 arm:   "$arm",
         intel: "$intel"

  url "$repo/releases/download/v#{version}/ackyDevelop-#{version}-macos-#{arch}.zip"
  name "ackyDevelop"
  desc "$desc"
  homepage "$repo"

  depends_on macos: ">= :big_sur"

  app "ackyDevelop.app"

  zap trash: [
    "~/Library/Application Support/ackyDevelop",
  ]
end
RUBY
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
