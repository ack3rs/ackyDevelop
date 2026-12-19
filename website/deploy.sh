#!/usr/bin/env bash
# website/deploy.sh [-y] [--force]: put the ackyDevelop page live at
# https://www.acky.com/ackydevelop.
#
# The page is served by the acky-com Cloudflare Worker, which serves all of
# www.acky.com from the acky.com repo. This script copies website/public into
# that repo's public/ folder, runs its deploy.sh (wrangler deploy for the whole
# site) and then commits the copied files there, so the acky.com repo always
# matches what is live.
#
#   -y       don't ask before deploying
#   --force  deploy even when the page in acky.com is already up to date
#
# ACKY_COM overrides where the acky.com repo is.
set -euo pipefail

ACKY_COM="${ACKY_COM:-/Users/ackers/Dropbox/Projects/ack3rs/acky.com}"
HERE="$(cd "$(dirname "$0")" && pwd)"
SRC="$HERE/public"
REPO="$(cd "$HERE/.." && pwd)"

yes=0
force=0
for arg in "$@"; do
	case "$arg" in
		-y|--yes) yes=1 ;;
		--force) force=1 ;;
		-h|--help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
		*) echo "Unknown option: $arg (try --help)" >&2; exit 2 ;;
	esac
done

die() { echo "deploy: $*" >&2; exit 1; }

[ -x "$ACKY_COM/deploy.sh" ] || die "no deploy.sh in $ACKY_COM (set ACKY_COM to the acky.com repo)"
git -C "$ACKY_COM" rev-parse --git-dir >/dev/null 2>&1 || die "$ACKY_COM is not a git repo"

# Where each file goes in acky.com/public. The page is extensionless on the
# live site (acky.com's _headers gives /ackydevelop its Content-Type); every
# other file keeps its name.
dests=()
while IFS= read -r -d '' file; do
	rel="${file#"$SRC"/}"
	[ "$(basename "$rel")" = ".DS_Store" ] && continue
	if [ "$rel" = "ackydevelop.html" ]; then
		dests+=("ackydevelop")
	else
		case "$(basename "$rel")" in
			*.*) ;;
			*) die "$rel has no extension: add a Content-Type for it to $ACKY_COM/public/_headers first, then allow it here" ;;
		esac
		dests+=("$rel")
	fi
done < <(find "$SRC" -type f -print0 | sort -z)
[ "${#dests[@]}" -gt 0 ] || die "nothing in $SRC"

paths=()
for d in "${dests[@]}"; do paths+=("public/$d"); done

# wrangler uploads the whole of acky.com/public, so any other uncommitted
# change there would go live too. Refuse rather than deploy it by accident.
excludes=()
for p in "${paths[@]}"; do excludes+=(":(exclude)$p"); done
other="$(git -C "$ACKY_COM" status --porcelain -- . "${excludes[@]}")"
if [ -n "$other" ]; then
	echo "$other" >&2
	die "acky.com has uncommitted changes outside the ackyDevelop page (above): commit or discard them first"
fi

# Copy.
for d in "${dests[@]}"; do
	if [ "$d" = "ackydevelop" ]; then from="$SRC/ackydevelop.html"; else from="$SRC/$d"; fi
	mkdir -p "$(dirname "$ACKY_COM/public/$d")"
	cp "$from" "$ACKY_COM/public/$d"
done

changes="$(git -C "$ACKY_COM" status --porcelain -- "${paths[@]}")"
if [ -z "$changes" ] && [ "$force" -eq 0 ]; then
	echo "The ackyDevelop page in acky.com is already up to date: nothing to deploy (--force to deploy anyway)."
	exit 0
fi

if [ -n "$changes" ]; then
	echo "Changes to the ackyDevelop page in $ACKY_COM:"
	git -C "$ACKY_COM" add -N -- "${paths[@]}"
	git -C "$ACKY_COM" diff --stat -- "${paths[@]}"
fi

if [ "$yes" -eq 0 ]; then
	read -r -p "Deploy all of www.acky.com (Worker acky-com) now? [y/N] " answer
	case "$answer" in
		y|Y|yes) ;;
		*) echo "Not deployed. The copied files are left in $ACKY_COM/public."; exit 1 ;;
	esac
fi

"$ACKY_COM/deploy.sh"

# Record what went live, with the ackyDevelop commit it came from.
if [ -n "$changes" ]; then
	sha="$(git -C "$REPO" rev-parse --short HEAD)"
	if [ -n "$(git -C "$REPO" status --porcelain -- website)" ]; then
		sha="$sha with uncommitted changes"
	fi
	git -C "$ACKY_COM" add -- "${paths[@]}"
	git -C "$ACKY_COM" commit -q -m "Update the ackyDevelop page (from ackyDevelop $sha)." -- "${paths[@]}"
	echo "Committed in $ACKY_COM: $(git -C "$ACKY_COM" log -1 --format='%h %s')"
fi

echo "Live: https://www.acky.com/ackydevelop"
