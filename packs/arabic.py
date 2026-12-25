#!/usr/bin/env python3
# /// script
# requires-python = ">=3.12"
# dependencies = ["fonttools==4.60.1"]
# ///
"""Makes TransfigureArabic-Regular.ttf from IBMPlexSansArabic-Regular.ttf.

The pairs of letters that Plex draws as one glyph come out of a PDF in the
wrong order, so only lam with alef, which has to be one, is left. The font's
licence asks for another name once it is changed.

Usage: uv run --script packs/arabic.py IBMPlexSansArabic-Regular.ttf
"""

import sys
from pathlib import Path

from fontTools.ttLib import TTFont

LAM = {"uniFEDF", "uniFEE0"}
ALEF = {
    "uniFE82",
    "uniFE84",
    "uniFE88",
    "uniFE8E",
    "uniFB51",
    "uni0672.fina",
    "uni0673.fina",
}
NAME = "Transfigure Arabic"


def main() -> None:
    font = TTFont(sys.argv[1], recalcTimestamp=False)
    table = font["GSUB"].table
    joined = {
        index
        for record in table.FeatureList.FeatureRecord
        if record.FeatureTag == "rlig"
        for index in record.Feature.LookupListIndex
    }
    for index in joined:
        for part in table.LookupList.Lookup[index].SubTable:
            pairs = getattr(part, "ExtSubTable", part)
            if pairs.LookupType != 4:
                continue
            kept = {
                first: [p for p in found if first in LAM and p.Component[0] in ALEF]
                for first, found in pairs.ligatures.items()
            }
            pairs.ligatures = {first: found for first, found in kept.items() if found}
    names = font["name"]
    for record in list(names.names):
        text = record.toUnicode()
        if record.nameID in (1, 3, 4, 6, 16):
            new = NAME.replace(" ", "") + "-Regular" if record.nameID == 6 else NAME
            names.setName(
                new, record.nameID, record.platformID, record.platEncID, record.langID
            )
        elif record.nameID not in (0, 5, 13, 14) and "Plex" in text:
            names.removeNames(nameID=record.nameID)
    font.save(Path(__file__).with_name("TransfigureArabic-Regular.ttf"))


main()
