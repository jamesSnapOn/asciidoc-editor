"""Exercise the desktop startup pipe and loopback service with an isolated project."""

import http.client
import json
import os
from pathlib import Path
from queue import Queue
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Thread
import unittest
from unittest.mock import patch
from urllib.parse import urlencode, urlsplit


ROOT = Path(__file__).resolve().parents[1]
with patch.object(sys, "path", [str(ROOT), *sys.path]):
    from tools import desktop_project


class DesktopProjectTests(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        directory = Path(temporary.name).resolve()
        self.runtime = directory / "Editor runtime"
        self.project = directory / "Project files"
        self.manual = "Documents/Å guide.asc"
        self.topic = "topics/First steps.adoc"
        self.image = b"\x89PNG\r\n\x1a\n"
        for folder in ("tools", "web", "assets", "ruby/bin", "gems/bin"):
            (self.runtime / folder).mkdir(parents=True)
        for name in ("desktop_project.py", "pdf-preview.py", "writer_templates.py"):
            shutil.copyfile(ROOT / "tools" / name, self.runtime / "tools" / name)
        for file in (ROOT / "assets").glob("graphviz-*.tsv"):
            shutil.copyfile(file, self.runtime / "assets" / file.name)
        (self.runtime / "web/index.html").write_bytes(b"<head></head><main>Editor</main>")
        # Startup with no themes needs a discoverable publisher, but never runs it.
        ruby = self.runtime / "ruby/bin" / ("ruby.exe" if os.name == "nt" else "ruby")
        ruby.touch(mode=0o700)
        (self.runtime / "gems/bin/asciidoctor-pdf").touch()
        self.environment = dict(os.environ, PATH=str(ruby.parent) + os.pathsep + os.environ.get("PATH", ""))
        for folder in ("Documents", "topics", "_media"):
            (self.project / folder).mkdir(parents=True)
        (self.project / self.manual).write_bytes(b"= Guide\n\ninclude::../topics/First steps.adoc[]\n")
        (self.project / self.topic).write_bytes(b"== Start\n\nimage::../_media/photo.png[]\n")
        (self.project / "_media/photo.png").write_bytes(self.image)

    def launch(self, *args):
        child = subprocess.Popen(
            [sys.executable, "-B", "-X", "utf8", "tools/pdf-preview.py", *args],
            cwd=self.runtime, env=self.environment, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        self.addCleanup(self.close_pipe, child)
        self.service_output = child.stdout
        # Avoid blocking the suite if startup stops flushing the launch URL.
        ready = Queue()
        Thread(target=lambda: ready.put(child.stdout.readline()), daemon=True).start()
        self.url = urlsplit(ready.get(timeout=10).decode().strip())
        self.assertEqual(self.url.hostname, "127.0.0.1")
        self.assertGreater(self.url.port, 0)
        self.assertRegex(self.url.path, r"^/_start/[A-Za-z0-9_-]+$")

    def close_pipe(self, child):
        with child:
            child.stdin.close()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                self.fail("Desktop service failed to exit after the app closed stdin")
            errors = child.stderr.read().decode(errors="replace")
            self.assertEqual(child.returncode, 0, errors)
            self.assertNotIn("/_start/", errors)

    def request(self, path, headers=None, method="GET", payload=None):
        connection = http.client.HTTPConnection(self.url.hostname, self.url.port, timeout=5)
        try:
            body = json.dumps(payload) if payload is not None else None
            connection.request(method, path, body=body, headers=headers or {})
            response = connection.getresponse()
            return response.status, response.headers, response.read()
        finally:
            connection.close()

    def authenticate(self):
        status, headers, _ = self.request(self.url.path)
        self.assertEqual(status, 303)
        self.assertEqual(headers["Location"], "/")
        self.assertEqual(headers["Cache-Control"], "no-store")
        self.assertEqual(headers["Referrer-Policy"], "no-referrer")
        cookie = headers["Set-Cookie"]
        self.assertIn("HttpOnly", cookie)
        self.assertIn("SameSite=Strict", cookie)
        return {"Cookie": cookie.partition(";")[0], "Origin": f"http://{self.url.netloc}",
                "Content-Type": "application/json"}

    def test_one_time_launch_and_authorized_project_requests(self):
        self.launch("--portable", self.project, self.project / self.manual)
        invalid = [{"Host": "example.invalid"}, {"Origin": "https://example.invalid"},
                   {"Sec-Fetch-Site": "cross-site"}]
        for headers in invalid:
            self.assertEqual(self.request(self.url.path, headers)[0], 403)
        auth = self.authenticate()
        self.assertEqual(self.request(self.url.path)[0], 403)
        for path in ("/", "/api/project", "/api/pdf-preview", "/_ade-project/_media/photo.png"):
            for headers in [{}, {"Cookie": auth["Cookie"] + "x"}, *({**auth, **h} for h in invalid)]:
                with self.subTest(path=path, headers=list(headers)):
                    self.assertEqual(self.request(path, headers)[0], 403)
        self.assertIn(b'name="asciidoc-project" content="/api/project"', self.request("/", auth)[2])
        project = json.loads(self.request("/api/project", auth)[2])
        self.assertEqual(project["document"], self.manual)
        for key in ("projectBrowsing", "projectEditing", "composeOnOpen", "pdfPreview", "nativeMenu"):
            self.assertTrue(project[key], key)
        self.assertEqual(json.loads(self.request("/api/pdf-preview", auth)[2])["source"], project["source"])
        self.assertEqual(self.request(project["assetsRoot"] + "_media/photo.png", auth)[2], self.image)
        query = urlencode({"from": self.manual, "folder": "topics", "documents": "true"})
        entry, = json.loads(self.request("/api/project-files?" + query, auth)[2])["entries"]
        query = urlencode({"from": self.manual, "include": entry["target"]})
        topic = json.loads(self.request("/api/project?" + query, auth)[2])
        self.assertEqual(topic["document"], self.topic)
        self.assertEqual(topic["source"].encode(), (self.project / self.topic).read_bytes())
        self.assertEqual(topic["baseUrl"], "/_ade-project/topics/")

    def test_native_menu_language_uses_the_desktop_session(self):
        self.launch("--portable", self.project, self.project / self.manual)
        auth = self.authenticate()
        path = "/api/ui-language/"
        self.assertEqual(self.request(path + "sv", method="POST")[0], 403)
        foreign = {**auth, "Origin": "https://example.invalid"}
        self.assertEqual(self.request(path + "sv", foreign, "POST")[0], 403)
        self.assertEqual(self.request(path + "other", auth, "POST")[0], 404)
        for code in ("sv", "en"):
            self.assertEqual(self.request(path + code, auth, "POST")[0], 200)
            reply = Queue()
            Thread(target=lambda: reply.put(self.service_output.readline()), daemon=True).start()
            self.assertEqual(reply.get(timeout=5).decode().strip(), "language " + code)

    def test_packaged_project_saves_with_authorized_revision_only(self):
        config = {"root": self.project.name, "document": self.manual, "themes": []}
        (self.runtime / "project.json").write_text(json.dumps(config), encoding="utf-8")
        self.launch("--portable")
        auth = self.authenticate()
        project = json.loads(self.request("/api/project", auth)[2])
        edit = {"document": self.manual, "revision": project["revision"], "source": "= Revised\r\n"}
        for headers in ({}, {**auth, "Origin": "https://example.invalid"}):
            self.assertEqual(self.request("/api/project-file", headers, "PUT", edit)[0], 403)
        self.assertEqual((self.project / self.manual).read_bytes(), project["source"].encode())
        self.assertEqual(self.request("/api/project-file", auth, "PUT", edit)[0], 200)
        self.assertEqual((self.project / self.manual).read_bytes(), edit["source"].encode())
        edit["source"] = "= Stale"
        self.assertEqual(self.request("/api/project-file", auth, "PUT", edit)[0], 409)

    def test_desktop_reader_without_publisher_still_requires_login_and_exits_on_eof(self):
        self.launch("--desktop", "--port", "0", "--project-root", self.project,
                    "--document", self.manual, "--dist", "web", "--no-pdf")
        self.assertEqual(self.request("/api/project")[0], 403)
        auth = self.authenticate()
        project = json.loads(self.request("/api/project", auth)[2])
        self.assertEqual(project["document"], self.manual)
        self.assertFalse(project["pdfPreview"])
        self.assertNotIn("revision", project)
        self.assertEqual(self.request("/api/project-file", auth, "PUT", {})[0], 403)
        self.assertEqual(self.request("/api/pdf-preview", auth)[0], 404)

    def test_manual_selection_discovers_project_and_document_themes_only(self):
        folders = [self.project / folder for folder in ("_themes", "themes", "Documents/themes")]
        for folder in folders:
            folder.mkdir()
        with patch.dict(os.environ, self.environment):
            manual = self.project / self.manual
            args = desktop_project.arguments(self.runtime, [self.project, manual])
            self.assertEqual(args[args.index("--working-directory") + 1], str(manual.parent))
            self.assertEqual([Path(args[i + 1]) for i, flag in enumerate(args) if flag == "--template-directory"],
                             folders)
            self.assertEqual(Path(args[args.index("--writer-templates") + 1]), self.project / ".editor-templates")
            self.assertFalse((self.project / ".editor-templates").exists())
            with self.assertRaises(ValueError):
                desktop_project.arguments(self.runtime, [self.project / "topics", manual])
            with self.assertRaises(ValueError):
                desktop_project.arguments(self.runtime, [self.project])


if __name__ == "__main__":
    unittest.main()
