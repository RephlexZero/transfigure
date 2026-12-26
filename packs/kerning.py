#!/usr/bin/env python3
# /// script
# requires-python = ">=3.12"
# dependencies = ["fonttools[woff]==4.60.1"]
# ///
"""Makes the page's own font smaller by rounding how its letters are spaced.

Two fifths of Bricolage Grotesque is kerning, written for every width and size
to a precision nobody can see. Steps of 0.8% of the type size are at most 0.4%
off, which is two thirds of a pixel in letters 160 pixels high. The shapes of
the letters aren't touched.

Usage: uv run --script packs/kerning.py in.woff2 out.woff2
"""

import sys

from fontTools.ttLib import TTFont
from fontTools.varLib import builder

STEP = 0.008
LEAST = 0.006


def main() -> None:
    font = TTFont(sys.argv[1], recalcTimestamp=False)
    table = font["GPOS"].table
    store = font["GDEF"].table.VarStore
    regions = store.VarRegionList.RegionCount
    step, least = (x * font["head"].unitsPerEm for x in (STEP, LEAST))

    def rounded(units: int) -> int:
        return round(round(units / step) * step)

    values = {}
    for lookup in table.LookupList.Lookup:
        for sub in lookup.SubTable:
            sub = getattr(sub, "ExtSubTable", sub)
            if sub.Format == 1:
                found = [p.Value1 for s in sub.PairSet for p in s.PairValueRecord]
            else:
                found = [c.Value1 for a in sub.Class1Record for c in a.Class2Record]
            values.update({id(v): v for v in found if v is not None})

    moves = {}
    for key, value in values.items():
        more = [0] * regions
        device = getattr(value, "XAdvDevice", None)
        if device is not None and device.StartSize < len(store.VarData):
            data = store.VarData[device.StartSize]
            for region, units in zip(data.VarRegionIndex, data.Item[device.EndSize]):
                more[region] = units
        value.XAdvDevice = None
        if max(abs(value.XAdvance + units) for units in (0, *more)) < least:
            value.XAdvance = 0
            continue
        value.XAdvance = rounded(value.XAdvance)
        if any(more := [rounded(units) for units in more]):
            moves[key] = tuple(more)

    rows = sorted(set(moves.values()))
    store.VarData = [builder.buildVarData(list(range(regions)), rows)]
    store.VarDataCount = 1
    for key, more in moves.items():
        values[key].XAdvDevice = builder.buildVarDevTable(rows.index(more))
    table.remap_device_varidxes(store.optimize())
    font.flavor = "woff2"
    font.save(sys.argv[2])


if __name__ == "__main__":
    main()
