"""Makes assets/fonts from Figtree, the typeface of the interface where Spotify's own is not installed.

    python -I tools/fonts.py "Figtree[wght].ttf"

The file comes from https://github.com/google/fonts/tree/main/ofl/figtree. Needs fonttools (4.65 made the files that are
there). Each weight becomes a file of its own, as in Spotify's typeface, because the interface was measured with those:
- The line boxes are Spotify's, so that text stands on the same line with either typeface.
- Titles are set a little tighter. Spotify's title face is narrower than its text face, Figtree has only one width.
- The names are ours: a Figtree that is installed on the computer is another file, with other line boxes.
"""
import sys
from pathlib import Path

from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

OUT = Path(__file__).resolve().parent.parent / "assets" / "fonts"
TEXT, TITLE = (1.042, 0.333), (0.954, 0.246)
# File, family, weight, name of the weight, ascent and descent in em, taken from each letter in em.
FACES = [
    ("figtree-text-regular.ttf", "Gravify Figtree", 400, "Regular", TEXT, 0.0),
    ("figtree-text-bold.ttf", "Gravify Figtree", 700, "Bold", TEXT, 0.0),
    ("figtree-title-bold.ttf", "Gravify Figtree Title", 700, "Bold", TITLE, 0.022),
    ("figtree-title-extrabold.ttf", "Gravify Figtree Title", 800, "ExtraBold", TITLE, 0.019),
]


def make(source, family, weight, style, box, tight):
    font = instantiateVariableFont(TTFont(source, recalcTimestamp=False), {"wght": weight})
    em = font["head"].unitsPerEm
    ascent, descent = (round(v * em) for v in box)
    hhea, os2 = font["hhea"], font["OS/2"]
    hhea.ascent, hhea.descent, hhea.lineGap = ascent, -descent, 0
    os2.sTypoAscender, os2.sTypoDescender, os2.sTypoLineGap = ascent, -descent, 0
    os2.usWeightClass = weight
    # Digits of one width and marks keep theirs, or columns and accents would move. The outlines stay where they are.
    names = font.getGlyphOrder()
    for name in names if tight else []:
        width, side = font["hmtx"][name]
        if width and ".tf" not in name and ".tnum" not in name:
            font["hmtx"][name] = (width - round(tight * em), side)
    table = font["name"]
    table.names = [n for n in table.names if n.nameID in (0, 5, 8, 9, 11, 13, 14)]
    plain = weight in (400, 700)
    ps = f"{family.replace(' ', '')}-{style}"
    entries = {1: family if plain else f"{family} {style}", 2: style if plain else "Regular", 3: ps,
               4: f"{family} {style}", 6: ps, 16: family, 17: style}
    for number, text in entries.items():
        table.setName(text, number, 3, 1, 0x409)
    # Nothing here is drawn with hints.
    for tag in ("fpgm", "prep", "cvt ", "gasp", "DSIG", "STAT", "meta"):
        if tag in font:
            del font[tag]
    return font


OUT.mkdir(parents=True, exist_ok=True)
for file, *face in FACES:
    make(sys.argv[1], *face).save(OUT / file)
    print(f"{(OUT / file).stat().st_size:7} {file}")
