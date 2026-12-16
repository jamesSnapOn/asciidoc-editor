"""Verify the writer handoff with a tiny, disposable Trunk output directory."""

import base64
import gzip
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from zipfile import ZipFile


spec = importlib.util.spec_from_file_location(
    "build_review", Path(__file__).resolve().parents[1] / "tools/build-review.py",
)
review = importlib.util.module_from_spec(spec)
spec.loader.exec_module(review)


def integrity(data):
    return "sha384-" + base64.b64encode(hashlib.sha384(data).digest()).decode("ascii")


class ReviewPackageTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.dist = Path(temp.name) / "build with spaces"
        self.dist.mkdir()
        self.index = self.dist / "index.html"
        self.js = self.dist / "asciidoc-editor-ab12.js"
        self.wasm = self.dist / "asciidoc-editor-ab12_bg.wasm"
        self.js.write_bytes(b"export default function init() {}\n")
        self.wasm.write_bytes(b"\x00asm\xffdata-asciidoc-review\x00")
        self.write_index()

    def write_index(self):
        self.index.write_text(
            f'<link rel="modulepreload" href="/{self.js.name}" integrity="{integrity(self.js.read_bytes())}">'
            f'<link rel="preload" href="/{self.wasm.name}" integrity="{integrity(self.wasm.read_bytes())}">',
            encoding="utf-8",
        )

    def test_only_the_indexed_pair_is_packed(self):
        expected = review.package(self.dist)
        (self.dist / "asciidoc-editor-dead.js").write_bytes(b"obsolete")
        (self.dist / "asciidoc-editor-dead_bg.wasm").write_bytes(b"obsolete")
        (self.dist / "private.adoc").write_bytes(b"unrelated draft")
        page = review.package(self.dist)
        self.assertEqual(page, expected)
        for name, path in (("bindings", self.js), ("engine", self.wasm)):
            payload, = re.findall(f'id="{name}">([^<]+)</script>', page.decode("utf-8"))
            self.assertEqual(gzip.decompress(base64.b64decode(payload, validate=True)), path.read_bytes())

    def test_policy_authorizes_the_exact_embedded_boot_script(self):
        page = review.package(self.dist).decode("utf-8")
        script, = re.findall(r'<script type="module">(.*?)</script>', page, re.DOTALL)
        self.assertEqual(script, (review.TEMPLATE / "boot.js").read_text(encoding="utf-8"))
        allowed, = re.findall(r"script-src ([^;]+)", page)
        digest = base64.b64encode(hashlib.sha256(script.encode("utf-8")).digest()).decode("ascii")
        self.assertIn(f"'sha256-{digest}'", allowed.split())
        self.assertNotIn("'unsafe-inline'", allowed.split())

    def test_old_editor_with_valid_integrity_is_rejected(self):
        self.wasm.write_bytes(b"\x00asm\xffprevious build")
        self.write_index()
        with self.assertRaisesRegex(ValueError, "predates the offline review"):
            review.package(self.dist)

    def test_two_valid_assets_from_different_builds_are_rejected(self):
        self.js = self.js.rename(self.dist / "asciidoc-editor-ffee.js")
        self.write_index()
        with self.assertRaisesRegex(ValueError, "Mismatched Trunk build hashes"):
            review.package(self.dist)

    def test_changed_assets_are_rejected(self):
        for path in (self.js, self.wasm):
            with self.subTest(asset=path.name):
                original = path.read_bytes()
                path.write_bytes(original + b"changed")
                with self.assertRaisesRegex(ValueError, "Integrity check failed"):
                    review.package(self.dist)
                path.write_bytes(original)

    def test_ambiguous_or_incomplete_index_is_rejected(self):
        html = self.index.read_text(encoding="utf-8")
        self.index.write_text(html + html, encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            review.package(self.dist)
        self.index.write_text(html.split(">", 1)[1], encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "missing"):
            review.package(self.dist)

    def test_symlink_with_matching_digest_is_rejected(self):
        outside = self.wasm.rename(self.dist.parent / "outside.wasm")
        try:
            self.wasm.symlink_to(outside)
        except OSError as error:
            if getattr(error, "winerror", None) == 1314:
                self.skipTest("Windows did not grant permission to create a symbolic link")
            raise
        with self.assertRaisesRegex(ValueError, "linked asset"):
            review.package(self.dist)

    def test_windows_handoff_contains_only_runtime_files(self):
        root = self.dist.parent
        (root / "target").mkdir()
        out = root / "files for review"
        out.mkdir()
        for system, target in [("win32", "msvc"), ("darwin", "gnullvm")]:
            if system == "darwin" and os.name != "posix":
                continue
            triple = "x86_64-pc-windows-" + target
            release = root / "src-tauri" / "target" / triple / "release"
            release.mkdir(parents=True)
            (release / "asciidoc-editor-review.exe").write_bytes(b"editor")
            (release / "WebView2Loader.dll").write_bytes(b"loader")
            (release / "draft.adoc").write_bytes(b"private")
            with self.subTest(target=triple), patch.object(review, "ROOT", root), \
                    patch.object(review, "OUT", out), patch.object(review.sys, "platform", system), \
                    patch.object(review.subprocess, "run") as invoke, patch("builtins.print"):
                files = review.build_windows({"CARGO_BUILD_JOBS": "1"})
                command = invoke.call_args.args[0]
                self.assertIn("--locked", command)
                self.assertIn(triple, command)
                self.assertTrue(invoke.call_args.kwargs["check"])
                expected = {"AsciiDoc Editor.exe": b"editor"}
                if system != "win32":
                    expected["WebView2Loader.dll"] = b"loader"
                self.assertEqual({name: path.read_bytes() for name, path in files.items()}, expected)

    def test_only_selected_project_and_runtime_inputs_are_shipped(self):
        root = self.dist.parent
        for folder in ("tools", "assets", "target/windows-runtime/python",
                       "target/windows-runtime/ruby/bin", "target/windows-runtime/gems/bin"):
            (root / folder).mkdir(parents=True)
        for name in review.SERVICE:
            (root / "tools" / name).touch()
        for name in review.TABLES:
            (root / "assets" / name).touch()
        for name in review.NOTICES:
            (self.dist / name).touch()
        for name in ("python/python.exe", "ruby/bin/ruby.exe", "gems/bin/asciidoctor-pdf"):
            (root / "target/windows-runtime" / name).touch()
        (root / "LICENSE").touch()
        (self.dist / "private.adoc").touch()
        self.wasm.write_bytes(b"data-asciidoc-review composeOnOpen")
        self.write_index()
        with self.index.open("a", encoding="utf-8") as file:
            file.write("<body data-asciidoc-desktop></body>")
        customer = root / "Project files"
        manual = Path("Documents/Guide.asc")
        includes = (manual.as_posix(), "topics/shared.adoc", "photos/å.PNG", "_themes/book.yml")
        for name in (*includes, ".git/secret.txt", "art.ai", "link.lnk", ".temp.adoc", "guide.bak"):
            path = customer / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"content")
        with patch.object(review, "ROOT", root), patch.object(review, "OUT", root), patch("builtins.print"):
            with self.assertRaises(ValueError):
                review.snapshot(customer, Path("../private.adoc"), [])
            with self.assertRaises(ValueError):
                review.snapshot(customer, manual, [Path("../other")])
            project = review.snapshot(customer, manual, [])
            for included in (project, None):
                review.project_zip(self.dist, {"AsciiDoc Editor.exe": self.js}, included)
                with ZipFile(root / "AsciiDoc Editor Windows x64.zip") as archive:
                    packed = {n for n in archive.namelist() if n.startswith("Project files/")}
                    self.assertEqual(packed, {"Project files/" + n for n in includes} if included else set())
                    self.assertNotIn("runtime/web/private.adoc", archive.namelist())
                    self.assertIn("runtime/tools/desktop_project.py", archive.namelist())
                    self.assertIn("runtime/assets/graphviz-shapes.tsv", archive.namelist())
                    if included:
                        self.assertEqual(json.loads(archive.read("runtime/project.json")),
                                         dict(root=customer.name, document=manual.as_posix(), themes=["_themes"]))
                    else:
                        self.assertNotIn("runtime/project.json", archive.namelist())

    @unittest.skipUnless(os.name == "posix", "Only the POSIX build uses the quiet-build lock")
    def test_native_build_respects_the_quiet_build_lock(self):
        import fcntl
        root = self.dist.parent
        (root / "target").mkdir()
        with (root / "target" / "quiet-build.lock").open("a") as lock, \
                patch.object(review, "ROOT", root), patch.object(review.subprocess, "run") as invoke:
            fcntl.flock(lock, fcntl.LOCK_EX)
            with self.assertRaisesRegex(SystemExit, "Another quiet build"):
                review.build_windows({})
            invoke.assert_not_called()


if __name__ == "__main__":
    unittest.main()
