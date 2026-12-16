#!/usr/bin/env python3
"""Read icon names and codepoints from the pinned release's CSS."""

import argparse
from pathlib import Path
import re


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("face", choices=("fi", "pf"))
parser.add_argument("stylesheet", type=Path)
args = parser.parse_args()

selector = re.compile(
    rf"\.{args.face}-([a-z0-9-]+)::?before\s*\{{\s*content\s*:\s*['\"]\\([0-9a-fA-F]+)['\"]"
)
glyphs = sorted(selector.findall(args.stylesheet.read_text()))
expected = {"fi": 283, "pf": 116}[args.face]
if len(glyphs) != expected or len(dict(glyphs)) != expected:
    raise SystemExit(f"Expected {expected} unique names in the pinned {args.face} stylesheet")
for name, codepoint in glyphs:
    print(f"{args.face}\t{name}\t{codepoint.lower()}")
