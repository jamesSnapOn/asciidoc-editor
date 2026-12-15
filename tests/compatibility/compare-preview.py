"""Compare the active local profile with an independently published PDF.

Requires pypdf, mutool and pdftotext. Render sequentially one page at a time
and compare pixel digests so large manuals do not need two sets of bitmaps.
"""

import argparse
from http.client import HTTPConnection
import json
import os
import re
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from pypdf import PdfReader


def preview(port):
    def request(method, data=None):
        connection = HTTPConnection("127.0.0.1", port, timeout=180)
        try:
            connection.request(method, "/api/pdf-preview", body=data,
                               headers={"Content-Type": "application/json"})
            response = connection.getresponse()
            if response.status != 200:
                raise RuntimeError(f"{method} preview failed with HTTP {response.status}")
            return response.read()
        finally:
            connection.close()

    profile = json.loads(request("GET"))
    return request("POST", json.dumps({"source": profile["source"]}).encode())


def describe(path):
    pdf = PdfReader(path)
    pages = {page.indirect_reference.idnum: i for i, page in enumerate(pdf.pages)}
    destinations = pdf.named_destinations
    links = []
    sizes = []

    def address(target):
        if isinstance(target, str):
            dest = destinations.get(target)
            if dest is None:
                raise ValueError(f"Unresolved PDF destination {target!r}")
            target = dest.dest_array
        if not target:
            return None
        return (pages[target[0].idnum], *map(str, target[1:]))

    for number, page in enumerate(pdf.pages):
        sizes.append((tuple(page.mediabox), tuple(page.cropbox), page.rotation))
        for ref in page.get("/Annots", []):
            annotation = ref.get_object()
            if annotation.get("/Subtype") != "/Link":
                continue
            action = annotation.get("/A", {})
            action = action.get_object() if hasattr(action, "get_object") else action
            target = annotation.get("/Dest")
            if action.get("/S") == "/GoTo":
                target = action["/D"]
            links.append((number, tuple(annotation["/Rect"]), address(target),
                          action.get("/S"), action.get("/URI")))
    text = subprocess.check_output(
        [os.environ.get("PDFTOTEXT", "pdftotext"), "-layout", path, "-"], timeout=180)
    hashes = subprocess.check_output(
        ["mutool", "draw", "-s", "5", "-r", "72", path], stderr=subprocess.STDOUT, timeout=300)
    pixels = re.findall(rb"\b[0-9A-Fa-f]{32}\b", hashes)
    if not sizes or len(pixels) != len(sizes):
        raise ValueError("Missing rasterized pages")
    return {"page boxes": sizes, "links": links, "text and page breaks": text, "pixels": pixels}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("published", type=Path)
    parser.add_argument("--port", type=int, default=8081)
    args = parser.parse_args()
    expected = describe(args.published)
    with TemporaryDirectory() as work:
        candidate = Path(work) / "preview.pdf"
        candidate.write_bytes(preview(args.port))
        actual = describe(candidate)
    failures = [name for name in expected if expected[name] != actual[name]]
    if failures:
        raise SystemExit("Preview differs in " + ", ".join(failures))
    print(len(actual["pixels"]), "pages and", len(actual["links"]),
          "links match, including text, pagination, page boxes and 72 DPI rendering.")


if __name__ == "__main__":
    main()
