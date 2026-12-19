# The ackyDevelop web page

The source of <https://www.acky.com/ackydevelop>, the one-page site for ackyDevelop.

| File | Live URL |
| --- | --- |
| `public/ackydevelop.html` | `/ackydevelop` (and `/ackydevelop/`) |
| `public/ackydevelop-icon.png` | `/ackydevelop-icon.png` |
| `public/ackydevelop-geist.woff2` | `/ackydevelop-geist.woff2` |
| `public/ackydevelop-geist-mono.woff2` | `/ackydevelop-geist-mono.woff2` |
| `public/ackydevelop-*.webp`, `*.gif` | The screenshots, made by `screenshots.sh` |

The page is a single HTML file with its CSS and JavaScript inline. It refers to its files by absolute path (`/ackydevelop-geist.woff2`), because they sit at the root of www.acky.com alongside the rest of the site. Give any new file an `ackydevelop-` prefix so it can't collide with the rest of the site.

## Work on it locally

```bash
make website            # or: python3 website/serve.py [--port 8787]
```

Open <http://localhost:8787/ackydevelop>. The page reloads whenever a file in `public/` changes. The server adds the reload script to its responses on the fly and never writes it to disk.

## Screenshots

The pictures come from `docs/screenshots`, which `make screenshots` creates by driving the real app. To refresh the page's copies:

```bash
make website-screenshots   # or: website/screenshots.sh (needs cwebp and ffmpeg)
```

Stills become WebP at web sizes. The animated GIFs are copied as they are, along with a still from each (`*-still.webp`), which the page shows instead when the visitor's system asks for reduced motion. To use a new picture on the page, add its scene to `tests/readme.rs`, then add it to `screenshots.sh`.

## Deploy

```bash
make website-deploy     # or: website/deploy.sh [-y] [--force]
```

Set `ACKY_SITE` in your environment to the site's repo first. The script copies `public/` into it, shows what changed and asks before deploying (`-y` skips the question; `--force` deploys even when nothing changed). It refuses if the site's repo has other uncommitted changes, because those would go live too.

Don't edit the page in the site's repo: the next deploy from here overwrites it. Deleting a file here doesn't delete it there.
