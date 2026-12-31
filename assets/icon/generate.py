# /// script
# requires-python = ">=3.10"
# dependencies = ["pillow==12.3.0", "resvg-py==0.5.0"]
# ///
"""uv run assets/icon/generate.py   Writes every icon file from gravify.svg and spotify/Primary_Logo_Green_RGB.svg."""

import re
from io import BytesIO
from pathlib import Path

from PIL import Image
from resvg_py import svg_to_bytes

ROOT = Path(__file__).resolve().parent
SIZES = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)
# The shape without the disc, squared up and with a little air around it.
MARK_BOX = "6.4 5.2 52 52"
TRAY_SIZES = (16, 20, 24, 32, 48)
# Beside the clock while nothing plays, and while there is no connection. Gray is what tells it in 16 pixels.
GRAY = {"tray-light": "#707070", "tray-dark": "#9A9A9A"}
# The pieces of the two lines while they are broken: a dash, a gap and the last dash.
BROKEN = ("9 8.5 13 30", "7 7 40")


def mark(svg, ink):
    svg = re.sub(r"\s*<!--.*?-->|\s*<circle[^>]*/>", "", svg)
    return svg.replace('viewBox="0 0 64 64"', f'viewBox="{MARK_BOX}"').replace("#000", ink)


def render(svg, size):
    data = svg_to_bytes(svg_string=svg, width=size * 4, skip_system_fonts=True)
    return Image.open(BytesIO(data)).convert("RGBA").resize((size, size), Image.Resampling.BOX)


def closed(size):
    """Closed eyes that lie on whole pixels of an icon of this size, in the units of the drawing. Leaning ones blur."""
    unit = 52 / size
    wide, high, top = round(size * 0.19), max(1, round(size / 15)), round(size * 0.39)
    left, right = round(size * 0.26), round(size * 0.57)
    return " ".join(
        f"M{6.4 + x * unit:.3f} {5.2 + top * unit:.3f}h{wide * unit:.3f}v{high * unit:.3f}h{-wide * unit:.3f}Z"
        for x in (left, right)
    )


def asleep(shape, size, broken):
    shape = re.sub(r"(Z)\s+M24.*?(\"/>)", lambda m: f"{m[1]} {closed(size)}{m[2]}", shape, count=1, flags=re.S)
    for width, dash in zip(("4.32", "3.32"), BROKEN) if broken else ():
        shape = shape.replace(f'stroke-width="{width}"', f'stroke-width="{width}" stroke-dasharray="{dash}"')
    return shape


def ico(path, svg, sizes):
    save(path, [render(svg, n) for n in sizes])


def save(path, frames):
    frames[-1].save(path, sizes=[f.size for f in frames], append_images=frames[:-1])


def main():
    svg = (ROOT / "gravify.svg").read_text(encoding="utf-8")
    spotify = (ROOT / "spotify" / "Primary_Logo_Green_RGB.svg").read_text(encoding="utf-8")
    ico(ROOT / "gravify.ico", svg, SIZES)
    render(svg, 1024).save(ROOT / "gravify.png")
    ico(ROOT / "spotify" / "spotify.ico", spotify, SIZES)
    for name, ink in (("tray-light", "#000"), ("tray-dark", "#FFF"), ("mark", "#1ED760")):
        shape = mark(svg, ink)
        (ROOT / f"{name}.svg").write_text(shape, encoding="utf-8", newline="\n")
        if name == "mark":
            continue
        ico(ROOT / f"{name}.ico", shape, TRAY_SIZES)
        save(ROOT / f"{name}-paused.ico", [render(asleep(shape, n, False), n) for n in TRAY_SIZES])
        gray = mark(svg, GRAY[name])
        save(ROOT / f"{name}-offline.ico", [render(asleep(gray, n, True), n) for n in TRAY_SIZES])


if __name__ == "__main__":
    main()
