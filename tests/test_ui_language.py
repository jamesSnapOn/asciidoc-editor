"""Catch missing translations when a writer-facing command changes."""
from pathlib import Path
import re
import unittest


ROOT = Path(__file__).resolve().parents[1]


class SwedishLabels(unittest.TestCase):
    def test_static_controls_have_swedish_labels(self):
        labels = dict(line.split("\t") for line in
                      (ROOT / "assets/sv.tsv").read_text(encoding="utf-8").splitlines())
        missing = []
        for source in (ROOT / "src").rglob("*.rs"):
            code = source.read_text(encoding="utf-8")
            for key in re.findall(r'(?<!\w)tr\("([^"\n]+)"\)', code):
                if not labels.get(key):
                    missing.append(f"{source.name} — {key}")
        self.assertEqual(missing, [], "Add missing controls to assets/sv.tsv")
