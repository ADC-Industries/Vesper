#!/usr/bin/env python3
"""Makes the programs' icon files from the drawings in packages/ui/src/icons.

    python3 packaging/icons.py

Each icon has three drawings: <name>.svg, <name>-48.svg for middle sizes and <name>-small.svg for
24 pixels and less. Needs Pillow and Playwright's headless Chromium (as the screenshot scripts;
ORIEL_CHROMIUM names another one). The files made are committed: a build only copies them.
"""

import os
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
DRAWINGS = ROOT / "packages/ui/src/icons"
CHROMIUM = os.environ.get("ORIEL_CHROMIUM") or str(
    Path.home() / ".cache/ms-playwright/chromium_headless_shell-1223/chrome-headless-shell-linux64/chrome-headless-shell"
)
# The desktop apps' folders (what `tauri icon` makes), and the programs with an installer only.
APPS = {name: ROOT / f"apps/{folder}/src-tauri/icons" for name, folder in {
    "oriel": "oriel", "transept": "transept", "cantor": "cantor", "site-manager": "site-manager", "launcher": "launcher-tray"}.items()}
INSTALLERS = {"server": "vesper.ico", "mosaic-display": "vesper-mosaic-display.ico"}
ICO = [16, 20, 24, 32, 40, 48, 64, 128, 256]
ICNS = [16, 32, 64, 128, 256, 512]
PNGS = {"32x32": 32, "64x64": 64, "128x128": 128, "128x128@2x": 256, "icon": 512, "StoreLogo": 50} | {
    f"Square{n}x{n}Logo": n for n in (30, 44, 71, 89, 107, 142, 150, 284, 310)}


def drawing(name, size):
    return DRAWINGS / f"{name}{'-small' if size <= 24 else '-48' if size <= 64 else ''}.svg"


def render(name, sizes):
    """The icon at each size, from one transparent page with all of them below each other."""
    top, spots = 0, {}
    for n in sizes:
        spots[n], top = top, top + n + 8
    page = "<!doctype html><style>body{margin:0}img{position:absolute;left:0}</style>" + "".join(
        f'<img src="{drawing(name, n).as_uri()}" width="{n}" height="{n}" style="top:{y}px">' for n, y in spots.items())
    with tempfile.TemporaryDirectory() as tmp:
        html, png = Path(tmp, "page.html"), Path(tmp, "page.png")
        html.write_text(page)
        subprocess.run([CHROMIUM, "--no-sandbox", "--hide-scrollbars", "--allow-file-access-from-files", "--default-background-color=00000000",
                        f"--user-data-dir={tmp}/profile", f"--window-size={max(sizes)},{top}", f"--screenshot={png}", html.as_uri()],
                       check=True, capture_output=True)
        sheet = Image.open(png).convert("RGBA")
    out = {n: sheet.crop((0, y, n, y + n)) for n, y in spots.items()}
    for n, i in out.items():
        assert i.getpixel((0, 0))[3] < 40 and i.getpixel((n // 2, n // 2))[3] == 255, f"{name} at {n}: not drawn"
    return out


def ico(images, path):
    images[256].save(path, sizes=[(n, n) for n in ICO], append_images=[images[n] for n in ICO if n != 256])


def make(name):
    if name in INSTALLERS:
        ico(render(name, ICO), ROOT / "packaging/windows" / INSTALLERS[name])
        return
    to = APPS[name]
    images = render(name, sorted({*ICO, *ICNS, *PNGS.values()}))
    for file, n in PNGS.items():
        images[n].save(to / f"{file}.png", optimize=True)
    ico(images, to / "icon.ico")
    images[512].save(to / "icon.icns", append_images=[images[n] for n in ICNS if n != 512])


with ThreadPoolExecutor(4) as pool:
    list(pool.map(make, [*APPS, *INSTALLERS]))
print("icons made")
