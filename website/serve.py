#!/usr/bin/env python3
"""Serve the ackyDevelop web page locally, at the URLs it has on www.acky.com.

    python3 website/serve.py [--port 8787]

Then open http://localhost:8787/ackydevelop. The page reloads itself when a
file in website/public changes. Only the standard library is used, so there is
nothing to install.

URLs match the live site: /ackydevelop and /ackydevelop/ are
public/ackydevelop.html, and every other path is the file of the same name in
public/ (the page uses absolute paths such as /ackydevelop-geist.woff2).
"""

import argparse
import http.server
import os
import sys
from pathlib import Path

PUBLIC = Path(__file__).resolve().parent / "public"
PAGE = PUBLIC / "ackydevelop.html"

# Injected before </body> in local responses only; never written to disk, so
# it can't reach the deployed page. Polls /__mtime and reloads on a change.
RELOAD_SCRIPT = b"""<script>
(() => {
  let seen = null;
  setInterval(async () => {
    try {
      const now = await (await fetch("/__mtime", {cache: "no-store"})).text();
      if (seen !== null && now !== seen) location.reload();
      seen = now;
    } catch (_) {}
  }, 700);
})();
</script>
"""


def latest_mtime() -> str:
    """Newest modification time of anything in public/, as a string."""
    times = [p.stat().st_mtime_ns for p in PUBLIC.rglob("*") if p.is_file()]
    return str(max(times, default=0))


class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=str(PUBLIC), **kwargs)

    def end_headers(self):
        # Edits show up on reload rather than from the browser cache.
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def do_GET(self):
        path = self.path.split("?", 1)[0].split("#", 1)[0]
        if path == "/__mtime":
            return self.send_bytes(latest_mtime().encode(), "text/plain")
        if path == "/":
            self.send_response(302)
            self.send_header("Location", "/ackydevelop")
            return self.end_headers()
        if path in ("/ackydevelop", "/ackydevelop/"):
            body = PAGE.read_bytes().replace(b"</body>", RELOAD_SCRIPT + b"</body>", 1)
            return self.send_bytes(body, "text/html; charset=utf-8")
        if path == "/ackydevelop.html":
            # Not a URL on the live site; 404 so a link to it gets noticed.
            return self.send_error(404, "Use /ackydevelop (the live URL)")
        return super().do_GET()

    def send_bytes(self, body: bytes, content_type: str):
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--port", type=int, default=int(os.environ.get("PORT", 8787)))
    args = parser.parse_args()

    server = http.server.ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    print(f"Serving {PUBLIC}")
    print(f"Open http://localhost:{args.port}/ackydevelop  (Ctrl-C to stop)")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print()
        sys.exit(0)


if __name__ == "__main__":
    main()
