#!/usr/bin/env bash
# make release [PART=patch|minor|major]: bump the version on a branch
# release/vX.Y.Z, open a pull request for it and merge it (as you: master
# takes changes only through pull requests), then tag the merged commit vX.Y.Z
# and push the tag. The tag starts .github/workflows/release.yml, which
# builds, publishes the GitHub release and updates the Homebrew tap: the only
# way any of that happens. Checks everything before changing anything.
#
# RELEASE_GH names the GitHub CLI (tests put a stand-in there).
set -euo pipefail

fail() { echo "release: $*" >&2; exit 1; }

part="${PART:-patch}"
branch="master"
gh="${RELEASE_GH:-gh}"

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
work="release/$tag"
if git rev-parse --quiet --verify "refs/heads/$work" >/dev/null ||
  [[ -n "$(git ls-remote --heads origin "refs/heads/$work")" ]]; then
  fail "the branch $work already exists"
fi
if git rev-parse --quiet --verify "refs/tags/$tag" >/dev/null ||
  [[ -n "$(git ls-remote --tags origin "refs/tags/$tag")" ]]; then
  fail "$tag already exists"
fi

# The package's own version: the first one in Cargo.toml, and its entry in
# Cargo.lock.
git switch --quiet -c "$work"
back() { git switch --quiet "$branch"; git branch --quiet -D "$work"; }
perl -0pi -e "s/^version = \"\Q$current\E\"/version = \"$next\"/m" Cargo.toml
perl -0pi -e "s/(name = \"ackydevelop\"\nversion = )\"\Q$current\E\"/\${1}\"$next\"/" Cargo.lock
[[ "$(git diff --numstat | wc -l | tr -d ' ')" == 2 ]] ||
  { git checkout -- Cargo.toml Cargo.lock; back; fail "couldn't change the version in both Cargo files"; }
git commit --quiet -am "Release $tag"
git push --quiet -u origin "$work"

# Through a pull request, as every change to master is.
url="$("$gh" pr create --base "$branch" --head "$work" --title "Release $tag" \
  --body "Bumps the version to $next. Made by \`make release\`; merging it tags $tag, which builds and publishes the release.")"
echo "Opened $url"
if ! "$gh" pr merge "$url" --merge --delete-branch; then
  git switch --quiet "$branch"
  fail "couldn't merge $url. Merge it on GitHub, then tag it: git pull && git tag -a $tag -m 'ackyDevelop $next' && git push origin $tag"
fi
git switch --quiet "$branch"
git branch --quiet -D "$work" 2>/dev/null || true
git pull --quiet --ff-only origin "$branch"
[[ "$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)" == "$next" ]] ||
  fail "$branch doesn't have version $next after merging $url; tag $tag by hand"

git tag -a "$tag" -m "ackyDevelop $next"
git push --quiet origin "$tag"
echo "Released $tag: GitHub Actions builds it, publishes it and updates Homebrew."
echo "Follow it: gh run watch \$(gh run list --workflow Release --limit 1 --json databaseId -q '.[0].databaseId')"
