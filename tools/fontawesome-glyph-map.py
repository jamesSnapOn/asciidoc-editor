#!/usr/bin/env python3
"""Generate the glyph names from the shipped Font Awesome 5.15.1 fonts."""

from pathlib import Path
from struct import unpack_from
import sys


# Standard indexes used by the private-use cmap entries in these faces.
# The other entries have custom names stored directly in each font.
STANDARD_NAMES = {
    8: "percent",
    13: "asterisk",
    14: "plus",
    18: "slash",
    31: "less",
    34: "question",
    35: "at",
    136: "paragraph",
    138: "registered",
    139: "copyright",
    140: "trademark",
    146: "infinity",
    184: "divide",
    210: "apple",
    221: "ring",
    239: "minus",
}


def tables(font):
    count = unpack_from(">H", font, 4)[0]
    return {
        tag: font[offset : offset + length]
        for tag, _, offset, length in (
            unpack_from(">4sIII", font, 12 + index * 16) for index in range(count)
        )
    }


def names(post):
    if unpack_from(">I", post)[0] != 0x20000:
        raise ValueError("Expected the format 2 glyph names in Font Awesome 5.15.1")
    count = unpack_from(">H", post, 32)[0]
    indexes = unpack_from(f">{count}H", post, 34)
    offset = 34 + count * 2
    custom = []
    for _ in range(max(indexes) - 257):
        length = post[offset]
        custom.append(post[offset + 1 : offset + length + 1].decode("ascii"))
        offset += length + 1
    return {
        glyph: custom[index - 258] if index >= 258 else STANDARD_NAMES[index]
        for glyph, index in enumerate(indexes)
        if index >= 258 or index in STANDARD_NAMES
    }


def codepoints(cmap):
    count = unpack_from(">H", cmap, 2)[0]
    offset = next(
        offset
        for platform, encoding, offset in (
            unpack_from(">HHI", cmap, 4 + index * 8) for index in range(count)
        )
        if (platform, encoding) == (3, 1)
    )
    table = cmap[offset:]
    if unpack_from(">H", table)[0] != 4:
        raise ValueError("Expected the format 4 Unicode mapping in Font Awesome 5.15.1")
    count = unpack_from(">H", table, 6)[0] // 2
    ends = unpack_from(f">{count}H", table, 14)
    starts = unpack_from(f">{count}H", table, 16 + 2 * count)
    deltas = unpack_from(f">{count}h", table, 16 + 4 * count)
    ranges = 16 + 6 * count
    offsets = unpack_from(f">{count}H", table, ranges)
    for index, (start, end, delta, offset) in enumerate(zip(starts, ends, deltas, offsets)):
        for codepoint in range(max(start, 0xE000), min(end, 0xF8FF) + 1):
            if offset:
                location = ranges + 2 * index + offset + 2 * (codepoint - start)
                glyph = unpack_from(">H", table, location)[0]
                if not glyph:
                    continue
            else:
                glyph = codepoint
            yield codepoint, (glyph + delta) & 0xFFFF


def glyphs(path):
    font = tables(path.read_bytes())
    glyph_names = names(font[b"post"])
    return sorted(
        (glyph_names[glyph], codepoint)
        for codepoint, glyph in codepoints(font[b"cmap"])
        if glyph in glyph_names
    )


directory = Path(sys.argv[1])
for family, filename in (("fab", "fa-brands.ttf"), ("far", "fa-regular.ttf"), ("fas", "fa-solid.ttf")):
    for name, codepoint in glyphs(directory / filename):
        print(f"{family}\t{name}\t{codepoint:x}")
