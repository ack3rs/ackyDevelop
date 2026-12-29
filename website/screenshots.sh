#!/usr/bin/env bash
# website/screenshots.sh: copy the pictures the web page uses from
# docs/screenshots (made by `make screenshots`) into website/public. Stills
# become WebP at web sizes; the animated GIFs are copied as they are. Run it
# again after `make screenshots` to refresh the page's pictures.
set -euo pipefail
cd "$(dirname "$0")/.."
from=docs/screenshots
to=website/public

command -v cwebp >/dev/null || { echo "Needs cwebp (brew install webp)" >&2; exit 1; }

# name width: the hero is shown up to 1040px wide, so 2080 for 2x screens;
# the rest are shown at about half that.
while read -r name width; do
	cwebp -quiet -q 82 -resize "$width" 0 "$from/$name.png" -o "$to/ackydevelop-$name.webp"
done <<'EOF'
workspace 2080
plugin-editor 1600
welcome 1600
settings-appearance 1600
debug 1600
terminal 1600
settings-ai-profiles 1600
EOF

# Each GIF, plus a still from it (at the given second) for people who have
# asked their system for reduced motion.
command -v ffmpeg >/dev/null || { echo "Needs ffmpeg (brew install ffmpeg)" >&2; exit 1; }
still="$(mktemp -t ackydevelop-still).png"
while read -r name at; do
	cp "$from/$name.gif" "$to/ackydevelop-$name.gif"
	ffmpeg -v error -y -ss "$at" -i "$from/$name.gif" -frames:v 1 -update 1 "$still"
	cwebp -quiet -q 82 "$still" -o "$to/ackydevelop-$name-still.webp"
done <<'EOF'
palette 3.2
branches 2.6
routes 2.0
suggestion 2.6
yaml 2.0
EOF
rm -f "$still"

ls -l "$to"/ackydevelop-*.webp "$to"/ackydevelop-*.gif | awk '{printf "%8d  %s\n", $5, $NF}'
