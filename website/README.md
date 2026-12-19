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

The `acky-com` Cloudflare Worker serves all of www.acky.com from the acky.com repo (`/Users/ackers/Dropbox/Projects/ack3rs/acky.com`; set `ACKY_COM` to use another path). The deploy script:

1. Refuses to run if acky.com has uncommitted changes to anything other than these files. Wrangler uploads the whole of `acky.com/public`, so those changes would go live too.
2. Copies `public/` into `acky.com/public`, with `ackydevelop.html` renamed to the extensionless `ackydevelop`, and shows what changed. If nothing changed it stops there (`--force` deploys anyway).
3. Asks before deploying (`-y` skips the question), then runs acky.com's `deploy.sh` (`wrangler deploy`). Wrangler must be logged in to the Cloudflare account.
4. Commits the copied files in acky.com, naming the ackyDevelop commit they came from.

This repo is now the source of the page. Don't edit `public/ackydevelop` in acky.com: the next deploy from here overwrites it.

Things the script doesn't do:

- **Removing a file**: deleting a file here doesn't delete it from acky.com. Delete it there too (`git rm`) before deploying.
- **A file with no extension**: the page is the only extensionless file. Any other would need a Content-Type in `acky.com/public/_headers`, so the script refuses such a file.
