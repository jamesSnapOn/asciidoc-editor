"""Exercise the path-based Windows project adapter on every build host."""

from dataclasses import replace
import importlib.util
from io import BytesIO
from pathlib import Path
import stat
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
from urllib.parse import quote


ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("windows_pdf_preview", ROOT / "tools/pdf-preview.py")
preview = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = preview
with patch.object(sys, "path", [str(ROOT), *sys.path]):
    spec.loader.exec_module(preview)


class WindowsProjectTests(unittest.TestCase):
    def setUp(self):
        windows = patch.object(preview, "WINDOWS_PROJECT_FILES", True)
        windows.start()
        self.addCleanup(windows.stop)
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve() / "Project files"
        for folder in ("Documents", "topics", "_media"):
            (self.root / folder).mkdir(parents=True)
        self.manual = "Documents/Å guide.asc"
        self.topic = "topics/Night shift.adoc"
        self.image = "_media/Wall diagram.PNG"
        self.original = b"= Night shift\r\n\r\nCheck the data.\r\n"
        (self.root / self.manual).write_bytes(b"= Guide\n\ninclude::../topics/Night shift.adoc[]\n")
        (self.root / self.topic).write_bytes(self.original)
        (self.root / self.image).write_bytes(b"\x89PNG\r\n\x1a\n")
        (self.root / "topics/sample.rb").write_bytes(b"puts 'test'\n")
        self.project = preview.Profile(self.root, self.root / self.manual)

    def test_browse_and_read_includes_with_portable_paths(self):
        manual = self.project.project_document()
        self.assertEqual(manual["document"], self.manual)
        self.assertNotIn("revision", manual)
        self.assertEqual(manual["baseUrl"], "/_ade-project/Documents/")
        files = self.project.project_files(self.manual, "topics")["entries"]
        self.assertEqual(files, [{"path": self.topic, "name": "Night shift.adoc",
                                  "target": "../" + self.topic}])
        selected = self.project.included_file(self.manual, files[0]["target"])
        self.assertEqual(self.project.project_document(selected)["source"], self.original.decode())
        self.assertEqual(self.project.existing_project_profile(selected).relative_document, self.topic)
        resources = self.project.project_files(self.manual, "topics", resources=True)["entries"]
        self.assertEqual(self.project.project_resource(self.manual, resources[1]["target"]),
                         {"document": "topics/sample.rb", "source": "puts 'test'\n"})
        images = self.project.project_files(self.topic, "_media", images=True)["entries"]
        self.assertEqual(images[0]["target"], "../" + self.image)

    def test_save_uses_binary_bytes_and_checks_revisions(self):
        editable = replace(self.project, edit_project_files=True)
        previous = editable.project_document(self.topic)["revision"]
        updated = "= Revisión\r\n\r\nCheck.\r\n".encode()
        current = editable.save_project_file(self.topic, previous, updated)
        self.assertEqual(current, preview.project_revision(updated))
        with self.assertRaises(preview.ProjectConflict):
            editable.save_project_file(self.topic, previous, b"stale")
        with patch.object(preview.os, "replace", side_effect=PermissionError):
            with self.assertRaises(PermissionError):
                editable.save_project_file(self.topic, current, b"locked")
        self.assertEqual((self.root / self.topic).read_bytes(), updated)
        self.assertFalse(list((self.root / "topics").glob(".asciidoc-editor-*")))

    def asset(self, path):
        # Exercise the handler without opening a listening socket.
        handler = object.__new__(preview.PreviewHandler)
        handler.command = "GET"
        handler.server = SimpleNamespace(profile=self.project)
        handler.valid_host = handler.valid_origin = lambda: True
        handler.begin_payload = Mock()
        handler.send_error = Mock()
        handler.wfile = BytesIO()
        handler.serve_project_asset(preview.PROJECT_ASSETS_PATH + quote(path))
        if handler.send_error.called:
            return handler.send_error.call_args.args[0], b""
        return handler.begin_payload.call_args.args[0], handler.wfile.getvalue()

    def test_image_read_rejects_non_media_and_windows_aliases(self):
        self.assertEqual(self.asset(self.image), (200, (self.root / self.image).read_bytes()))
        for path in (self.manual, self.topic + ":cover.png", "../cover.png", "CON.png",
                     "C:/images/cover.png", ".git/cover.png", "topics\\cover.png"):
            with self.subTest(path=path):
                self.assertEqual(self.asset(path), (404, b""))

    def test_device_names_streams_and_traversal_are_rejected_before_io(self):
        for path in ("topics./file.adoc", "topics /file.adoc", "CON.adoc", "nul .foo.adoc",
                     "LPT².adoc", "COM9.adoc", "prn/test.adoc", "foo:bar.adoc", "foo*.adoc",
                     ".git/test.adoc", "../test.adoc", "C:/test.adoc", "//server/test.adoc"):
            with self.subTest(path=path), self.assertRaises(ValueError):
                preview.project_file_parts(path)

    def test_reparse_points_and_replaced_files_are_not_opened(self):
        # A Windows junction can report a directory mode without S_IFLNK.
        real_stat = Path.lstat
        def reparse(path):
            info = real_stat(path)
            if path == self.root / "topics" or path == self.root / self.image:
                return SimpleNamespace(st_mode=info.st_mode, st_file_attributes=stat.FILE_ATTRIBUTE_REPARSE_POINT)
            return info

        with patch.object(Path, "lstat", reparse):
            with self.assertRaises(ValueError):
                self.project.project_document(self.topic)
            self.assertEqual(self.asset(self.image), (404, b""))
        with patch.object(preview.os.path, "samestat", return_value=False):
            with self.assertRaises(ValueError):
                self.project.project_document()
            self.assertEqual(self.asset(self.image), (404, b""))

    def test_symbolic_links_are_not_listed_or_followed(self):
        alias = self.root / "topics/alias.adoc"
        try:
            alias.symlink_to(self.root / self.topic)
        except OSError as error:
            if getattr(error, "winerror", None) == 1314:
                self.skipTest("Windows did not grant permission to create a symbolic link")
            raise
        entries = self.project.project_files(self.manual, "topics")["entries"]
        self.assertEqual([entry["path"] for entry in entries], [self.topic])
        with self.assertRaises(ValueError):
            self.project.project_document("topics/alias.adoc")


if __name__ == "__main__":
    unittest.main()
