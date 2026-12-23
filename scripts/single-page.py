#!/usr/bin/env python3
"""Packs dist/web into one HTML file that opens with a double click, with no web server."""

import base64
import gzip
import re
import sys
from pathlib import Path

web = Path(__file__).resolve().parent.parent / "dist" / "web"
out = Path(sys.argv[1]) if len(sys.argv) > 1 else web.parent / "Dunce Design.html"


def text(name):
    return (web / name).read_text(encoding="utf-8")


def swap(page, old, new):
    if page.count(old) < 1:
        sys.exit(f"single-page.py: {old!r} is no longer in the page")
    return page.replace(old, new)


glue = text("dunce.js")
names = re.search(r"export \{([^}]*)\};?", glue)
init = re.search(r"(\w+) as default", names[1]) if names else None
if not init:
    sys.exit("single-page.py: dunce.js has no default export")
script = swap(text("start.js"), 'import init from "./dunce.js";', glue.replace(names[0], f"const init = {init[1]};"))
if "</script" in script or "</script" in text("host.js"):
    sys.exit("single-page.py: a script would end its own tag")

wasm = base64.b64encode(gzip.compress((web / "dunce_bg.wasm").read_bytes(), 9, mtime=0)).decode()
icon = "data:image/png;base64," + base64.b64encode((web / "icon.png").read_bytes()).decode()

page = swap(text("index.html"), 'href="icon.png"', f'href="{icon}"')
page = swap(page, 'src="icon.png"', f'src="{icon}"')
page = swap(page, '<script src="host.js"></script>', f"<script>{text('host.js')}</script>")
page = swap(
    page,
    '<script type="module" src="start.js"></script>',
    f'<script type="text/plain" id="packed">{wasm}</script>\n<script type="module">{script}</script>',
)
out.write_text(page, encoding="utf-8")
print(f"{out} ({out.stat().st_size / 1e6:.1f} MB)")
