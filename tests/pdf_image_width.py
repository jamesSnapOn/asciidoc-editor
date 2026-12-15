"""Read the physical width of the one raster image in a publishing fixture."""

import io
import math
import sys

from pypdf import PdfReader


widths = []
for page in PdfReader(io.BytesIO(sys.stdin.buffer.read())).pages:
    resources = page.get("/Resources", {}).get("/XObject", {})
    transforms = []
    a, b, c, d = (1, 0, 0, 1)
    for operands, operator in page.get_contents().operations:
        if operator == b"q":
            transforms.append((a, b, c, d))
        elif operator == b"Q":
            a, b, c, d = transforms.pop()
        elif operator == b"cm":
            x, y, z, w = (float(value) for value in operands[:4])
            a, b, c, d = a * x + c * y, b * x + d * y, a * z + c * w, b * z + d * w
        elif operator == b"Do" and resources[operands[0]].get_object().get("/Subtype") == "/Image":
            widths.append(math.hypot(a, b))

if len(widths) != 1:
    raise SystemExit(f"Expected a single raster image, found {len(widths)}")
print(widths[0])
