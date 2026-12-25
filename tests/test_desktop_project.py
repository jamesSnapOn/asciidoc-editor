"""Exercise the desktop Rust adapter and loopback service with an isolated project."""

import html
import http.client
import json
import os
from pathlib import Path
from queue import Queue
import re
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread
import unittest
from urllib.parse import urlencode, urlsplit


ROOT = Path(__file__).resolve().parents[1]
CHECK = ROOT / "service/target/debug/examples" / ("desktop_check.exe" if os.name == "nt" else "desktop_check")


class DesktopProjectTests(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        directory = Path(temporary.name).resolve()
        self.runtime = directory / "Editor runtime"
        self.project = directory / "Project files"
        self.manual = "source/Å guide.asc"
        self.topic = "includes/First steps.adoc"
        self.image = b"\x89PNG\r\n\x1a\n"
        for folder in ("web", "ruby/bin", "gems/bin"):
            (self.runtime / folder).mkdir(parents=True)
        (self.runtime / "web/index.html").write_bytes(b"<head></head><main>Editor</main>")
        # Startup with no themes needs a discoverable publisher, but never runs it.
        ruby = self.runtime / "ruby/bin" / ("ruby.exe" if os.name == "nt" else "ruby")
        ruby.touch(mode=0o700)
        (self.runtime / "gems/bin/asciidoctor-pdf").touch()
        self.environment = dict(os.environ, PATH=str(ruby.parent) + os.pathsep + os.environ.get("PATH", ""))
        for folder in ("source", "includes", "figures"):
            (self.project / folder).mkdir(parents=True)
        (self.project / self.manual).write_bytes(b"= Guide\n\ninclude::../includes/First steps.adoc[]\n")
        (self.project / self.topic).write_bytes(b"== Start\n\nimage::../figures/photo.png[]\n")
        (self.project / "figures/photo.png").write_bytes(self.image)

    def launch(self, *args):
        child = subprocess.Popen(
            [CHECK, *args],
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
            body = payload if isinstance(payload, bytes) else json.dumps(payload) if payload is not None else None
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
        self.launch(self.project, self.project / self.manual)
        invalid = [{"Host": "example.invalid"}, {"Origin": "https://example.invalid"},
                   {"Sec-Fetch-Site": "cross-site"}]
        for headers in invalid:
            self.assertEqual(self.request(self.url.path, headers)[0], 403)
        auth = self.authenticate()
        self.assertEqual(self.request(self.url.path)[0], 403)
        for path in ("/", "/api/project", "/api/pdf-preview", "/_ade-project/figures/photo.png"):
            for headers in [{}, {"Cookie": auth["Cookie"] + "x"}, *({**auth, **h} for h in invalid)]:
                with self.subTest(path=path, headers=list(headers)):
                    self.assertEqual(self.request(path, headers)[0], 403)
        self.assertIn(b'name="asciidoc-project" content="/api/project"', self.request("/", auth)[2])
        project = json.loads(self.request("/api/project", auth)[2])
        self.assertEqual(project["document"], self.manual)
        for key in ("projectBrowsing", "projectEditing", "composeOnOpen", "pdfPreview", "nativeMenu"):
            self.assertTrue(project[key], key)
        self.assertEqual(json.loads(self.request("/api/pdf-preview", auth)[2])["source"], project["source"])
        self.assertEqual(self.request(project["assetsRoot"] + "figures/photo.png", auth)[2], self.image)
        query = urlencode({"from": self.manual, "folder": "includes", "documents": "true"})
        entry, = json.loads(self.request("/api/project-files?" + query, auth)[2])["entries"]
        query = urlencode({"from": self.manual, "include": entry["target"]})
        topic = json.loads(self.request("/api/project?" + query, auth)[2])
        self.assertEqual(topic["document"], self.topic)
        self.assertEqual(topic["source"].encode(), (self.project / self.topic).read_bytes())
        self.assertEqual(topic["baseUrl"], "/_ade-project/includes/")

    def test_native_menu_language_uses_the_desktop_session(self):
        self.launch(self.project, self.project / self.manual)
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
        self.launch()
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

    def test_new_documents_and_imports_stay_in_the_project(self):
        self.launch(self.project, self.project / self.manual)
        auth = self.authenticate()
        self.assertTrue(json.loads(self.request("/api/project", auth)[2])["projectCreating"])
        new = {"document": "notes/Night shift.adoc", "source": "= Nattskift å\r\n"}
        image = "/api/project-import?" + urlencode({"folder": "figures/new", "name": "Pump #1.png"})
        for headers in ({}, {**auth, "Origin": "https://example.invalid"}, {**auth, "Sec-Fetch-Site": "cross-site"}):
            self.assertEqual(self.request("/api/project-file", headers, "POST", new)[0], 403)
            self.assertEqual(self.request(image, headers, "POST", self.image)[0], 403)
        self.assertFalse((self.project / "notes").exists())
        self.assertFalse((self.project / "figures/new").exists())

        status, _, body = self.request("/api/project-file", auth, "POST", new)
        self.assertEqual(status, 201)
        created = json.loads(body)
        self.assertEqual(created["document"], new["document"])
        self.assertEqual((self.project / new["document"]).read_bytes(), new["source"].encode())
        # The new file is listed, and its revision is the one to save against.
        query = urlencode({"from": self.manual, "folder": "notes", "documents": "true"})
        entry, = json.loads(self.request("/api/project-files?" + query, auth)[2])["entries"]
        self.assertEqual(entry["target"], "../notes/Night shift.adoc")
        edit = {**new, "revision": created["revision"], "source": "= Changed\n"}
        self.assertEqual(self.request("/api/project-file", auth, "PUT", edit)[0], 200)
        # Creating never replaces a file.
        self.assertEqual(self.request("/api/project-file", auth, "POST", new)[0], 409)
        self.assertEqual((self.project / new["document"]).read_bytes(), b"= Changed\n")
        for document in ("../outside.adoc", "/tmp/outside.adoc", ".git/config.adoc", "figures/photo.png", ""):
            with self.subTest(document=document):
                self.assertEqual(self.request("/api/project-file", auth, "POST", {**new, "document": document})[0], 400)

        status, _, body = self.request(image, auth, "POST", self.image)
        self.assertEqual((status, json.loads(body)), (201, {"path": "figures/new/Pump -1.png"}))
        self.assertEqual((self.project / "figures/new/Pump -1.png").read_bytes(), self.image)
        self.assertEqual(self.request("/_ade-project/figures/new/Pump%20-1.png", auth)[2], self.image)
        body = self.request(image, auth, "POST", b"another picture")[2]
        self.assertEqual(json.loads(body)["path"], "figures/new/Pump -1-2.png")
        for query in ("folder=..&name=a.png", "folder=figures", "name=a.png", "folder=&name=", "folder=&name=a.png&x=1"):
            with self.subTest(query=query):
                self.assertEqual(self.request("/api/project-import?" + query, auth, "POST", b"x")[0], 400)

    def test_desktop_reader_without_publisher_still_requires_login_and_exits_on_eof(self):
        self.launch(self.project, self.project / self.manual, "--reader")
        self.assertEqual(self.request("/api/project")[0], 403)
        auth = self.authenticate()
        project = json.loads(self.request("/api/project", auth)[2])
        self.assertEqual(project["document"], self.manual)
        self.assertFalse(project["pdfPreview"])
        self.assertNotIn("revision", project)
        self.assertNotIn("projectCreating", project)
        self.assertEqual(self.request("/api/project-file", auth, "PUT", {})[0], 403)
        self.assertEqual(self.request("/api/project-file", auth, "POST", {})[0], 403)
        self.assertEqual(self.request("/api/project-import?folder=&name=a.png", auth, "POST", b"x")[0], 403)
        self.assertEqual(self.request("/api/pdf-preview", auth)[0], 404)

    def test_manual_selection_discovers_project_and_document_themes_only(self):
        folders = [self.project / folder for folder in ("_themes", "themes", "source/themes")]
        for folder in folders:
            folder.mkdir()
        for folder in folders:
            (folder / (folder.parent.name + "-" + folder.name + "-theme.yml")).write_text("extends: default")
        self.launch(self.project, self.project / self.manual)
        project = json.loads(self.request("/api/project", self.authenticate())[2])
        self.assertEqual(len(project["templates"]), 3)
        self.assertFalse((self.project / ".editor-templates").exists())
        for args in ([self.project / "includes", self.project / self.manual], [self.project]):
            self.assertNotEqual(subprocess.run([CHECK, *args], cwd=self.runtime, capture_output=True).returncode, 0)

    def settings_meta(self, auth):
        page = self.request("/", auth)[2].decode()
        found = re.search(r'<meta name="asciidoc-settings" content="([^"]*)">', page)
        return found and html.unescape(found.group(1))

    def test_settings_round_trip(self):
        settings = self.project.parent / "User data" / "settings.json"
        settings.parent.mkdir()
        self.launch(self.project, self.project / self.manual, "--settings", settings)
        self.assertEqual(self.request("/api/settings")[0], 403)
        auth = self.authenticate()
        status, _, body = self.request("/api/settings", auth)
        self.assertEqual(status, 200, body)
        self.assertEqual(json.loads(body), {"language": "en", "appearance": "auto"})
        self.assertFalse(settings.exists())
        self.assertEqual(json.loads(self.settings_meta(auth)), {"language": "en", "appearance": "auto"})
        change = {"language": "sv", "appearance": "dark"}
        foreign = {**auth, "Origin": "https://example.invalid"}
        self.assertEqual(self.request("/api/settings", foreign, "PUT", change)[0], 403)
        for bad in ({"language": "xx"}, {"appearance": "blue"}, {"language": "sv", "projects": []}, {},
                    {"sidePanel": {"width": "wide"}}, {"sidePanel": {"outline": 101}}, {"sidePanel": 3}):
            with self.subTest(bad=bad):
                self.assertEqual(self.request("/api/settings", auth, "PUT", bad)[0], 400)
        self.assertFalse(settings.exists())
        status, _, body = self.request("/api/settings", auth, "PUT", change)
        self.assertEqual(status, 200, body)
        self.assertEqual(json.loads(body), change)
        saved = json.loads(settings.read_text(encoding="utf-8"))
        self.assertEqual((saved["language"], saved["appearance"], saved["projects"]), ("sv", "dark", []))
        self.assertEqual(json.loads(self.request("/api/settings", auth)[2]), change)
        reply = Queue()
        Thread(target=lambda: reply.put(self.service_output.readline()), daemon=True).start()
        self.assertEqual(reply.get(timeout=5).decode().strip(), "language sv")
        meta = self.settings_meta(auth)
        self.assertIn('"language":"sv"', meta)
        self.assertEqual(json.loads(meta), change)
        self.assertEqual([p.name for p in settings.parent.iterdir()], ["settings.json"])

    def test_settings_hide_the_project_list(self):
        settings = self.project.parent / "settings.json"
        listed = {"id": "p1", "name": "Other", "source": {"kind": "folder", "path": "/elsewhere/Other"},
                  "lastOpened": "2026-12-01T00:00:00Z", "document": "index.adoc", "trusted": True}
        original = {"version": 1, "language": "en", "appearance": "light", "projects": [listed]}
        settings.write_text(json.dumps(original), encoding="utf-8")
        self.launch(self.project, self.project / self.manual, "--settings", settings)
        auth = self.authenticate()
        status, _, body = self.request("/api/settings", auth)
        self.assertEqual(status, 200, body)
        self.assertEqual(json.loads(body), {"language": "en", "appearance": "light"})
        self.assertNotIn(b"elsewhere", body)
        status, _, body = self.request("/api/settings", auth, "PUT", {"appearance": "dark"})
        self.assertEqual(status, 200, body)
        self.assertNotIn("projects", json.loads(body))
        saved = json.loads(settings.read_text(encoding="utf-8"))
        self.assertEqual((saved["appearance"], saved["projects"]), ("dark", [listed]))
        sizes = {"width": 512.5, "outline": 60.0}
        status, _, body = self.request("/api/settings", auth, "PUT", {"sidePanel": sizes})
        self.assertEqual(status, 200, body)
        self.assertEqual(json.loads(self.settings_meta(auth)), {"language": "en", "appearance": "dark", "sidePanel": sizes})
        saved = json.loads(settings.read_text(encoding="utf-8"))
        self.assertEqual((saved["sidePanel"], saved["projects"]), (sizes, [listed]))
        self.assertNotIn(b"elsewhere", self.request("/", auth)[2])

    def test_unreadable_settings_are_left_untouched(self):
        settings = self.project.parent / "settings.json"
        settings.write_bytes(b"{not json")
        self.launch(self.project, self.project / self.manual, "--reader", "--settings", settings)
        auth = self.authenticate()
        status, _, body = self.request("/api/settings", auth)
        self.assertEqual(status, 200, body)
        self.assertEqual(json.loads(body), {"language": "en", "appearance": "auto"})
        self.assertEqual(json.loads(self.settings_meta(auth))["appearance"], "auto")
        self.assertEqual(self.request("/api/settings", auth, "PUT", {"language": "sv"})[0], 409)
        self.assertEqual(settings.read_bytes(), b"{not json")

    def test_settings_absent_without_path(self):
        self.launch(self.project, self.project / self.manual)
        auth = self.authenticate()
        self.assertEqual(self.request("/api/settings", auth)[0], 404)
        self.assertEqual(self.request("/api/settings", auth, "PUT", {"language": "sv"})[0], 404)
        self.assertIsNone(self.settings_meta(auth))


if __name__ == "__main__":
    unittest.main()
