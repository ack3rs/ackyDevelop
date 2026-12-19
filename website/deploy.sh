#!/usr/bin/env bash
# website/deploy.sh [-y] [--force]: put the ackyDevelop page live at
# https://www.acky.com/ackydevelop.
#
# Copies website/public into the site's repo (ACKY_SITE in the environment),
# runs that repo's deploy.sh, then commits the copied files there, so the
# site's repo always matches what is live.
#
#   -y       don't ask before deploying
#   --force  deploy even when the page there is already up to date
set -euo pipefail

[ -n "${ACKY_SITE:-}" ] || { echo "deploy: set ACKY_SITE to the site's repo first" >&2; exit 1; }
ACKY_COM="$ACKY_SITE"
HERE="$(cd "$(dirname "$0")" && pwd)"
SRC="$HERE/public"
REPO="$(cd "$HERE/.." && pwd)"

yes=0
force=0
for arg in "$@"; do
	case "$arg" in
		-y|--yes) yes=1 ;;
		--force) force=1 ;;
		-h|--help) sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
		*) echo "Unknown option: $arg (try --help)" >&2; exit 2 ;;
	esac
done

die() { echo "deploy: $*" >&2; exit 1; }

[ -x "$ACKY_COM/deploy.sh" ] || die "no deploy.sh in ACKY_SITE"
git -C "$ACKY_COM" rev-parse --git-dir >/dev/null 2>&1 || die "ACKY_SITE is not a git repo"

# Where each file goes in the site's public/. The page is extensionless on the
# live site (the site's _headers gives /ackydevelop its Content-Type); every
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
			*) die "$rel has no extension: add a Content-Type for it to the site's public/_headers first, then allow it here" ;;
		esac
		dests+=("$rel")
	fi
done < <(find "$SRC" -type f -print0 | sort -z)
[ "${#dests[@]}" -gt 0 ] || die "nothing in $SRC"

paths=()
for d in "${dests[@]}"; do paths+=("public/$d"); done

# The whole of the site's public/ is deployed, so any other uncommitted
# change there would go live too. Refuse rather than deploy it by accident.
excludes=()
for p in "${paths[@]}"; do excludes+=(":(exclude)$p"); done
other="$(git -C "$ACKY_COM" status --porcelain -- . "${excludes[@]}")"
if [ -n "$other" ]; then
	echo "$other" >&2
	die "the site has uncommitted changes outside the ackyDevelop page (above): commit or discard them first"
fi

# Copy.
for d in "${dests[@]}"; do
	if [ "$d" = "ackydevelop" ]; then from="$SRC/ackydevelop.html"; else from="$SRC/$d"; fi
	mkdir -p "$(dirname "$ACKY_COM/public/$d")"
	cp "$from" "$ACKY_COM/public/$d"
done

changes="$(git -C "$ACKY_COM" status --porcelain -- "${paths[@]}")"
if [ -z "$changes" ] && [ "$force" -eq 0 ]; then
	echo "The ackyDevelop page is already up to date: nothing to deploy (--force to deploy anyway)."
	exit 0
fi

if [ -n "$changes" ]; then
	echo "Changes to the ackyDevelop page:"
	git -C "$ACKY_COM" add -N -- "${paths[@]}"
	git -C "$ACKY_COM" diff --stat -- "${paths[@]}"
fi

if [ "$yes" -eq 0 ]; then
	read -r -p "Deploy www.acky.com now? [y/N] " answer
	case "$answer" in
		y|Y|yes) ;;
		*) echo "Not deployed. The copied files are left in the site's public/."; exit 1 ;;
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
	echo "Committed in the site's repo: $(git -C "$ACKY_COM" log -1 --format='%h %s')"
fi

echo "Live: https://www.acky.com/ackydevelop"
