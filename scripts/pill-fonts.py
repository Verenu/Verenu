#!/usr/bin/env python3
"""Cuts the native pill's fonts out of the Inter files that the web pill loads.

Needs `pip install fonttools brotli`. Run it from the repository root after an
update of @fontsource-variable/inter:

    python3 scripts/pill-fonts.py

The pill writes in one weight and one optical size, so the axes are fixed and only
the features that a browser applies by itself, plus tabular numbers, are kept.
"""
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

SOURCE = Path("node_modules/@fontsource-variable/inter")
TARGET = Path("src-tauri/src/pipeline/native_pill/fonts")

TARGET.mkdir(parents=True, exist_ok=True)
for script in ["latin", "latin-ext", "vietnamese", "cyrillic", "greek"]:
    font = TTFont(SOURCE / f"files/inter-{script}-opsz-normal.woff2")
    font.flavor = None
    font = instancer.instantiateVariableFont(font, {"opsz": 14, "wght": 500})
    options = subset.Options()
    options.layout_features = ["kern", "mark", "mkmk", "ccmp", "calt", "tnum"]
    options.hinting = False
    options.glyph_names = False
    options.name_IDs = [0, 13, 14]
    options.notdef_outline = False
    options.drop_tables += ["STAT", "DSIG", "gasp", "MVAR"]
    cutter = subset.Subsetter(options)
    cutter.populate(unicodes=font.getBestCmap().keys())
    cutter.subset(font)
    path = TARGET / f"inter-{script}.ttf"
    font.save(path)
    print(path, path.stat().st_size)
(TARGET / "LICENSE").write_text((SOURCE / "LICENSE").read_text())
