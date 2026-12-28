"""Exercise `cargo project` without a project: the start screen in a browser."""

import http.client
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
import unittest
from urllib.parse import urlsplit

from tests.project_service import BINARY, start


# What a browser sends when a page on another local port loads this one.
HAND_OVER = {"Sec-Fetch-Site": "same-site", "Sec-Fetch-Mode": "navigate", "Sec-Fetch-Dest": "document"}
JSON = {"Content-Type": "application/json"}


class StartScreenTests(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name).resolve()
        self.dist = self.directory / "web build"
        self.dist.mkdir()
        (self.dist / "index.html").write_bytes(b"<head></head><main>Editor</main>")
        # A listed project that the writer has already trusted opens without a dialog.
        self.project = self.directory / "Garden notes"
        (self.project / "parts").mkdir(parents=True)
        (self.project / "parts/spring.adoc").write_bytes(b"= Spring\n\nSow the peas.\n")
        (self.project / ".asciidoc-editor.json").write_text('{"version":1,"document":"parts/spring.adoc"}')
        self.settings = self.directory / "user/settings.json"
        self.settings.parent.mkdir()
        self.settings.write_text(json.dumps({
            "version": 1, "language": "en", "appearance": "auto",
            "projects": [{
                "id": "garden", "name": "Garden notes", "trusted": True,
                "lastOpened": "2026-01-01T00:00:00Z",
                "source": {"kind": "folder", "path": str(self.project)},
            }],
        }))

    def launch(self, *args, **env):
        return start(self, ["--settings", self.settings, "--dist", self.dist, "--port", "0", *args], **env)

    def request(self, port, method, path, headers=None, body=None):
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
        try:
            connection.request(method, path, body=body, headers=headers or {})
            response = connection.getresponse()
            return response.status, response.read()
        finally:
            connection.close()

    def open_listed(self, port):
        status, body = self.request(port, "POST", "/api/workspace/projects/garden/open")
        self.assertEqual(status, 200, body)
        answer = json.loads(body)
        self.assertEqual(answer["status"], "opened", answer)
        return urlsplit(answer["navigate"])

    def test_the_address_shows_the_start_screen_every_time(self):
        port = self.launch()
        for _ in range(2):
            status, page = self.request(port, "GET", "/")
            self.assertEqual(status, 200)
            self.assertIn(b'<meta name="asciidoc-launcher"', page)
        state = json.loads(self.request(port, "GET", "/api/workspace")[1])
        self.assertEqual(state["available"], {"garden": True})

    def test_a_listed_project_opens_at_its_own_address(self):
        port = self.launch()
        url = self.open_listed(port)
        self.assertNotEqual(url.port, port)
        # The browser arrives from the start screen's port.
        status, page = self.request(url.port, "GET", url.path, HAND_OVER)
        self.assertEqual(status, 200)
        self.assertIn(b'<meta name="asciidoc-project"', page)
        project = json.loads(self.request(url.port, "GET", "/api/project")[1])
        self.assertEqual(project["document"], "parts/spring.adoc")
        self.assertTrue(project["projectEditing"])
        # Opening it again shows the same service, so no work is split in two.
        self.assertEqual(self.open_listed(port), url)

    def test_a_changed_main_document_is_used_next_time(self):
        port = self.launch()
        first = self.open_listed(port)
        (self.project / "autumn.adoc").write_bytes(b"= Autumn\n")
        (self.project / ".asciidoc-editor.json").write_text('{"version":1,"document":"autumn.adoc"}')
        second = self.open_listed(port)
        self.assertNotEqual(first, second)
        project = json.loads(self.request(second.port, "GET", "/api/project")[1])
        self.assertEqual(project["document"], "autumn.adoc")

    def test_other_pages_cannot_use_the_start_screen(self):
        port = self.launch()
        path = "/api/workspace/projects/garden/open"
        for headers in (
            {"Origin": "https://example.org"},
            {"Sec-Fetch-Site": "cross-site"},
            {"Host": "example.org"},
            {"Sec-Fetch-Site": "same-site", "Sec-Fetch-Mode": "cors", "Sec-Fetch-Dest": "empty"},
            # Only loading a page may begin on another port, never a request that acts.
            HAND_OVER,
        ):
            self.assertEqual(self.request(port, "POST", path, headers)[0], 403, headers)
        for headers in (
            {**HAND_OVER, "Sec-Fetch-Site": "cross-site"},
            {**HAND_OVER, "Sec-Fetch-Dest": "iframe"},
        ):
            self.assertEqual(self.request(port, "GET", "/", headers)[0], 403, headers)

    def test_options_reach_the_projects(self):
        port = self.launch("--read-only", "--no-pdf")
        project = json.loads(self.request(self.open_listed(port).port, "GET", "/api/project")[1])
        self.assertNotIn("projectEditing", project)
        self.assertFalse(project["pdfPreview"])

    def new_projects_have_versions(self, *args, **env):
        port = self.launch(*args, **env)
        return json.loads(self.request(port, "GET", "/api/workspace")[1])["versions"]

    def test_new_projects_have_no_versions_when_the_named_git_is_missing(self):
        self.assertIs(self.new_projects_have_versions("--git", str(self.directory / "gone")), False)

    def test_new_projects_have_versions_with_the_named_git(self):
        git = shutil.which("git")
        if not git:
            self.skipTest("needs Git on PATH")
        empty = self.directory / "no tools"
        empty.mkdir()
        self.assertIs(self.new_projects_have_versions("--git", git, PATH=str(empty)), True)

    def test_missing_publisher_explains_itself(self):
        # A computer without Ruby or Asciidoctor PDF, run from a folder with no gems.
        empty = self.directory / "no tools"
        empty.mkdir()
        previous = os.getcwd()
        os.chdir(empty)
        self.addCleanup(os.chdir, previous)
        port = self.open_listed(self.launch(PATH=str(empty))).port
        project = json.loads(self.request(port, "GET", "/api/project")[1])
        self.assertTrue(project["pdfPreview"])
        source = json.dumps({"source": project["source"]})
        status, body = self.request(port, "POST", "/api/pdf-preview", JSON, source)
        self.assertEqual(status, 422)
        self.assertIn("Install it", json.loads(body)["error"])
        status, body = self.request(port, "POST", "/api/legacy-title", JSON, source)
        self.assertEqual((status, json.loads(body)), (200, {"status": "blocked"}))

    def test_a_missing_web_build_says_how_to_make_one(self):
        shutil.rmtree(self.dist)
        with self.assertRaisesRegex(ValueError, "trunk build --locked --dist target/preview"):
            self.launch()

    def test_half_a_project_is_refused(self):
        result = subprocess.run([BINARY, "--project-root", self.project], capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("--document", result.stderr)


if __name__ == "__main__":
    unittest.main()
