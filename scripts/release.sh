#!/usr/bin/env bash
# make release [PART=patch|minor|major]: bump the version, commit, tag vX.Y.Z
# and push. The tag starts .github/workflows/release.yml, which builds,
# publishes the GitHub release and updates the Homebrew tap: the only way any
# of that happens. Checks everything before changing anything.
set -euo pipefail

fail() { echo "release: $*" >&2; exit 1; }

part="${PART:-patch}"
branch="master"

[[ "$(git rev-parse --abbrev-ref HEAD)" == "$branch" ]] ||
  fail "releases are made from $branch; switch to it first"
[[ -z "$(git status --porcelain)" ]] ||
  fail "there are uncommitted changes; commit or stash them first"
git fetch --quiet origin "$branch" --tags
[[ "$(git rev-parse HEAD)" == "$(git rev-parse "origin/$branch")" ]] ||
  fail "$branch isn't up to date with origin; pull or push first"

current="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[[ "$current" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)$ ]] ||
  fail "can't read the version in Cargo.toml (\"$current\")"
major="${BASH_REMATCH[1]}" minor="${BASH_REMATCH[2]}" patch="${BASH_REMATCH[3]}"
case "$part" in
  patch) next="$major.$minor.$((patch + 1))" ;;
  minor) next="$major.$((minor + 1)).0" ;;
  major) next="$((major + 1)).0.0" ;;
  *) fail "PART must be patch, minor or major, not \"$part\"" ;;
esac
tag="v$next"
if git rev-parse --quiet --verify "refs/tags/$tag" >/dev/null ||
  [[ -n "$(git ls-remote --tags origin "refs/tags/$tag")" ]]; then
  fail "$tag already exists"
fi

# The package's own version: the first one in Cargo.toml, and its entry in
# Cargo.lock.
perl -0pi -e "s/^version = \"\Q$current\E\"/version = \"$next\"/m" Cargo.toml
perl -0pi -e "s/(name = \"ackydevelop\"\nversion = )\"\Q$current\E\"/\${1}\"$next\"/" Cargo.lock
[[ "$(git diff --numstat | wc -l | tr -d ' ')" == 2 ]] ||
  { git checkout -- Cargo.toml Cargo.lock; fail "couldn't change the version in both Cargo files"; }

git commit --quiet -am "Release $tag"
git tag -a "$tag" -m "ackyDevelop $next"
git push --quiet --atomic origin "$branch" "$tag"
echo "Released $tag: GitHub Actions builds it, publishes it and updates Homebrew."
echo "Follow it: gh run watch \$(gh run list --workflow Release --limit 1 --json databaseId -q '.[0].databaseId')"
