"""Exercise the launcher: the start screen's workspace API, with scripted dialogs."""

import html
import http.client
import json
import os
from pathlib import Path
from queue import Empty, Queue
import re
import shutil
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread
import unittest
from urllib.parse import quote, urlsplit


ROOT = Path(__file__).resolve().parents[1]
CHECK = ROOT / "service/target/debug/examples" / ("launcher_check.exe" if os.name == "nt" else "launcher_check")
DOT_FILE = ".asciidoc-editor.json"
DEFAULTS = {"version": 1, "language": "en", "appearance": "auto", "projects": []}
KIM = {"name": "Kim Berg", "email": "kim@example.com"}
needs_git = unittest.skipUnless(shutil.which("git"), "needs Git on PATH")


class LauncherTests(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name).resolve()
        self.runtime = self.directory / "Editor runtime"
        for folder in ("web", "ruby/bin", "gems/bin"):
            (self.runtime / folder).mkdir(parents=True)
        (self.runtime / "web/index.html").write_bytes(b"<head></head><main>Start</main>")
        (self.runtime / "web/start.css").write_bytes(b"main{}")
        # Project services read the desktop runtime, which looks for Ruby, but never run it.
        ruby = self.runtime / "ruby/bin" / ("ruby.exe" if os.name == "nt" else "ruby")
        ruby.touch(mode=0o700)
        self.settings = self.directory / "User data" / "settings.json"
        self.answers = self.directory / "answers.txt"
        self.answers.write_text("", encoding="utf-8")
        # The Git settings of the person who runs the tests are neither read nor changed.
        home = self.directory / "home"
        home.mkdir()
        self.environment = dict(
            os.environ,
            HOME=str(home), USERPROFILE=str(home), XDG_CONFIG_HOME=str(home / "config"),
            PATH=str(ruby.parent) + os.pathsep + os.environ.get("PATH", ""),
            LAUNCHER_ANSWERS=str(self.answers),
        )
        self.places = self.directory / "Places"
        self.places.mkdir()

    # Helpers

    def launch(self):
        child = subprocess.Popen(
            [CHECK, self.runtime / "web", self.settings],
            cwd=self.runtime, env=self.environment, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        self.addCleanup(self.close_pipe, child)
        self.output = Queue()

        def read():
            for line in child.stdout:
                self.output.put(line.decode().strip())

        Thread(target=read, daemon=True).start()
        self.url = urlsplit(self.output.get(timeout=10))
        self.assertEqual(self.url.hostname, "127.0.0.1")
        self.assertRegex(self.url.path, r"^/_start/[A-Za-z0-9_-]+$")
        self.auth = self.authenticate(self.url)

    def close_pipe(self, child):
        with child:
            child.stdin.close()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                self.fail("The launcher failed to exit after the app closed stdin")
            errors = child.stderr.read().decode(errors="replace")
            self.assertEqual(child.returncode, 0, errors)
            self.assertNotIn("/_start/", errors)

    def answer(self, *lines):
        """Queue answers for the next dialogs: a path, `cancel`, `yes` or `no`."""
        with self.answers.open("a", encoding="utf-8") as file:
            for line in lines:
                file.write(f"{line}\n")

    def request(self, path, headers=None, method="GET", payload=None, url=None):
        url = url or self.url
        connection = http.client.HTTPConnection(url.hostname, url.port, timeout=10)
        try:
            body = json.dumps(payload) if payload is not None else None
            connection.request(method, path, body=body, headers=headers or {})
            response = connection.getresponse()
            return response.status, response.headers, response.read()
        finally:
            connection.close()

    def authenticate(self, url):
        status, headers, _ = self.request(url.path, url=url)
        self.assertEqual(status, 303)
        self.assertEqual(headers["Location"], "/")
        cookie = headers["Set-Cookie"]
        self.assertIn("HttpOnly", cookie)
        self.assertIn("SameSite=Strict", cookie)
        return {"Cookie": cookie.partition(";")[0], "Origin": f"http://{url.netloc}",
                "Content-Type": "application/json"}

    def call(self, path, payload=None, method="POST"):
        status, _, body = self.request("/api/workspace" + path, self.auth, method, payload)
        self.assertEqual(status, 200, body)
        return json.loads(body)

    def workspace(self):
        return self.call("", method="GET")

    def project(self, name, files):
        folder = self.places / name
        for path, text in files.items():
            (folder / path).parent.mkdir(parents=True, exist_ok=True)
            (folder / path).write_text(text, encoding="utf-8")
        return folder

    def opened_document(self, outcome, versions=True):
        """Follows an `opened` outcome into the project service and returns its document."""
        self.assertEqual(outcome["status"], "opened", outcome)
        url = urlsplit(outcome["navigate"])
        auth = self.authenticate(url)
        status, _, body = self.request("/api/project", auth, url=url)
        self.assertEqual(status, 200, body)
        # A single file has no versions.
        self.assertEqual(json.loads(body).get("projectVersions", False), versions)
        self.assertEqual(self.request("/api/versions", auth, url=url)[0], 200 if versions else 404)
        if not versions:
            for path in ("/api/versions/file?version=1&include=a.adoc", "/_ade-version/1/a.png"):
                self.assertEqual(self.request(path, auth, url=url)[0], 404)
            for name in ("start", "use", "return", "save", "list", "pictures", "uses", "restore"):
                self.assertEqual(self.request("/api/versions/" + name, auth, "POST", {}, url)[0], 404, name)
        return json.loads(body)["document"]

    def opened_versions(self, outcome):
        """Follows an `opened` outcome and returns how the project's versions stand, and the versions."""
        self.assertEqual(outcome["status"], "opened", outcome)
        url = urlsplit(outcome["navigate"])
        auth = self.authenticate(url)
        status, _, body = self.request("/api/versions", auth, url=url)
        self.assertEqual(status, 200, body)
        state = json.loads(body)
        if state["availability"]["state"] != "on":
            return state, []
        payload = {"files": None, "before": None}
        status, _, body = self.request("/api/versions/list", auth, "POST", payload, url)
        self.assertEqual(status, 200, body)
        return state, json.loads(body)["versions"]

    def open_folder(self, folder, *answers):
        self.answer(folder, *answers)
        return self.call("/open-folder")

    # Tests

    def test_lists_defaults(self):
        self.launch()
        for headers in ({}, {**self.auth, "Origin": "https://example.invalid"}, {"Host": "example.invalid"}):
            self.assertEqual(self.request("/api/workspace", headers)[0], 403)
        state = self.workspace()
        self.assertEqual((state["settings"], state["available"]), (DEFAULTS, {}))
        page = self.request("/", self.auth)[2].decode()
        self.assertIn('<meta name="asciidoc-launcher" content="/api/workspace">', page)
        meta = re.search(r'<meta name="asciidoc-settings" content="([^"]*)">', page)
        self.assertEqual(json.loads(html.unescape(meta.group(1))), {"language": "en", "appearance": "auto"})
        status, headers, body = self.request("/start.css", self.auth)
        self.assertEqual((status, headers["Content-Type"], body), (200, "text/css", b"main{}"))
        self.assertFalse(self.settings.exists())

    def test_preferences_are_saved(self):
        self.launch()
        for bad in ({"language": "xx"}, {"appearance": "blue"}, {"projects": []}, {}):
            with self.subTest(bad=bad):
                self.assertEqual(self.request("/api/workspace/settings", self.auth, "PUT", bad)[0], 400)
        self.assertFalse(self.settings.exists())
        state = self.call("/settings", {"language": "sv", "appearance": "dark"}, "PUT")
        self.assertEqual((state["settings"]["language"], state["settings"]["appearance"]), ("sv", "dark"))
        self.assertEqual(self.output.get(timeout=5), "language sv")
        saved = json.loads(self.settings.read_text(encoding="utf-8"))
        self.assertEqual((saved["language"], saved["appearance"]), ("sv", "dark"))
        self.call("/settings", {"appearance": "light"}, "PUT")
        with self.assertRaises(Empty):
            self.output.get(timeout=0.5)

    def test_open_folder_without_dot_file_configures_then_opens(self):
        folder = self.project("Handbook", {"chapters/intro.adoc": "= Intro\n", "index.asciidoc": "= Book\n",
                                           "figures/plan.png": "png"})
        self.launch()
        outcome = self.open_folder(folder, "yes")
        self.assertEqual(outcome["status"], "configure", outcome)
        self.assertEqual(outcome["candidates"], ["chapters/intro.adoc", "index.asciidoc"])
        self.assertIsNone(outcome["suggested"])
        self.assertFalse((folder / DOT_FILE).exists())
        outcome = self.call("/configure", {"token": outcome["token"], "document": "index.asciidoc", "save": True})
        self.assertEqual(self.opened_document(outcome), "index.asciidoc")
        saved = json.loads((folder / DOT_FILE).read_text(encoding="utf-8"))
        self.assertEqual((saved["version"], saved["document"]), (1, "index.asciidoc"))
        state = self.workspace()
        entry, = state["settings"]["projects"]
        self.assertEqual((entry["name"], entry["source"]), ("Handbook", {"kind": "folder", "path": str(folder)}))
        self.assertTrue(entry["trusted"])
        self.assertIsNone(entry["document"])
        self.assertRegex(entry["lastOpened"], r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$")
        self.assertEqual(state["available"], {entry["id"]: True})
        # The dot file now chooses the document, with no questions.
        outcome = self.call(f"/projects/{quote(entry['id'])}/open")
        self.assertEqual(self.opened_document(outcome), "index.asciidoc")

    def test_saved_dot_file_keeps_discovered_themes(self):
        # A dot file turns theme discovery off, so saving one records what
        # discovery found. Here the themes sit in `themes` beside a document
        # in a subfolder, and in `themes` at the root.
        folder = self.project("Field kit", {"guide/start.adoc": "= Start\n", "guide/themes/print-theme.yml": "extends: default",
                                            "themes/screen-theme.yml": "extends: default"})
        self.launch()
        outcome = self.open_folder(folder, "yes")
        self.assertEqual((outcome["status"], outcome["suggested"]), ("configure", "guide/start.adoc"), outcome)
        choice = {"token": outcome["token"], "document": "guide/start.adoc", "save": True}
        first = self.call("/configure", choice)
        saved = json.loads((folder / DOT_FILE).read_text(encoding="utf-8"))
        self.assertEqual(saved, {"version": 1, "document": "guide/start.adoc", "templates": ["themes", "guide/themes"],
                                 "writerTemplates": ".editor-templates"})
        self.assertEqual(self.opened_document(first), "guide/start.adoc")
        # The saved file opens the project again. This check's services run
        # without the publisher, so config.rs tests that the themes load.
        entry, = self.workspace()["settings"]["projects"]
        self.assertEqual(self.opened_document(self.call(f"/projects/{quote(entry['id'])}/open")), "guide/start.adoc")

    def test_configure_token_is_single_use(self):
        folder = self.project("Notes", {"notes.txt": "= Notes\n"})
        self.launch()
        outcome = self.open_folder(folder, "yes")
        self.assertEqual((outcome["status"], outcome["suggested"]), ("configure", "notes.txt"))
        choice = {"token": outcome["token"], "document": "notes.txt", "save": False}
        self.assertEqual(self.opened_document(self.call("/configure", choice)), "notes.txt")
        again = self.call("/configure", choice)
        self.assertEqual(again["status"], "refused", again)
        forged = self.call("/configure", {**choice, "token": "0" * 64})
        self.assertEqual(forged["status"], "refused", forged)
        self.assertFalse((folder / DOT_FILE).exists())
        entry, = self.workspace()["settings"]["projects"]
        self.assertEqual(entry["document"], "notes.txt")
        # The remembered document opens the folder again without asking.
        self.assertEqual(self.opened_document(self.call(f"/projects/{entry['id']}/open")), "notes.txt")
        # A document outside the folder's candidates is refused and uses up the token.
        outcome = self.open_folder(folder)
        for document in ("../elsewhere.adoc", "missing.adoc"):
            refused = self.call("/configure", {"token": outcome["token"], "document": document, "save": True})
            self.assertEqual(refused["status"], "refused", refused)
            outcome = self.open_folder(folder)
        self.assertFalse((folder / DOT_FILE).exists())
        for bad in ({"token": outcome["token"]}, {"token": 1, "document": "notes.txt", "save": True},
                    {**choice, "token": outcome["token"], "path": "/tmp"}):
            with self.subTest(bad=bad):
                self.assertEqual(self.request("/api/workspace/configure", self.auth, "POST", bad)[0], 400)

    def test_bad_dot_file_is_refused(self):
        cases = {
            "Broken": "{not json",
            "Escaping": json.dumps({"version": 1, "document": "../outside.adoc"}),
            "Missing": json.dumps({"version": 1, "document": "gone/away.adoc"}),
        }
        self.launch()
        for name, text in cases.items():
            with self.subTest(name=name):
                folder = self.project(name, {"guide.adoc": "= Guide\n", DOT_FILE: text})
                outcome = self.open_folder(folder)
                self.assertEqual(outcome["status"], "refused", outcome)
                self.assertIn(DOT_FILE, outcome["message"])
                self.assertEqual((folder / DOT_FILE).read_text(encoding="utf-8"), text)
        empty = self.places / "Empty"
        (empty / "pictures").mkdir(parents=True)
        outcome = self.open_folder(empty)
        self.assertEqual(outcome["status"], "refused", outcome)
        self.assertEqual(self.workspace()["settings"]["projects"], [])
        self.answer("cancel")
        self.assertEqual(self.call("/open-folder"), {"status": "cancelled"})

    def test_newer_dot_file_opens_read_only(self):
        newer = json.dumps({"version": 4, "document": "chapters/one.asc", "layout": {"columns": 2}})
        folder = self.project("Almanac", {"chapters/one.asc": "= One\n", DOT_FILE: newer})
        self.launch()
        outcome = self.open_folder(folder, "yes")
        self.assertEqual(outcome["status"], "opened", outcome)
        url = urlsplit(outcome["navigate"])
        auth = self.authenticate(url)
        status, _, body = self.request("/api/project", auth, url=url)
        self.assertEqual(status, 200, body)
        project = json.loads(body)
        self.assertEqual(project["document"], "chapters/one.asc")
        # Read-only: no revision to save against, and a save is refused.
        self.assertNotIn("revision", project)
        self.assertNotIn("projectEditing", project)
        save = {"document": "chapters/one.asc", "revision": "0" * 64, "source": "= Changed\n"}
        self.assertEqual(self.request("/api/project-file", auth, "PUT", save, url=url)[0], 403)
        self.assertEqual((folder / "chapters/one.asc").read_text(encoding="utf-8"), "= One\n")
        self.assertEqual((folder / DOT_FILE).read_text(encoding="utf-8"), newer)
        entry, = self.workspace()["settings"]["projects"]
        self.assertIsNone(entry["document"])

    def test_create_project_opens_and_lists_it(self):
        self.launch()
        self.answer(self.places)
        outcome = self.call("/create", {"title": "  Field guide "})
        self.assertEqual(self.opened_document(outcome), "field-guide.adoc")
        root = self.places / "field-guide"
        self.assertTrue((root / "field-guide.adoc").read_text(encoding="utf-8").startswith("= Field guide\n"))
        self.assertEqual(json.loads((root / DOT_FILE).read_text(encoding="utf-8"))["document"], "field-guide.adoc")
        entry, = self.workspace()["settings"]["projects"]
        self.assertEqual((entry["name"], entry["source"]["path"]), ("Field guide", str(root)))
        self.answer(self.places)
        again = self.call("/create", {"title": "Field guide"})
        self.assertEqual(again["status"], "refused", again)
        self.answer(self.places)
        reserved = self.call("/create", {"title": "NUL"})
        self.assertEqual(reserved["status"], "refused", reserved)
        self.answer("cancel")
        self.assertEqual(self.call("/create", {"title": "Other"}), {"status": "cancelled"})
        self.assertEqual(sorted(p.name for p in self.places.iterdir()), ["field-guide"])

    def test_create_refuses_empty_title(self):
        self.launch()
        for title in ("", "   ", "!!!"):
            with self.subTest(title=title):
                # No answers are queued: a refused title must not open a dialog.
                outcome = self.call("/create", {"title": title})
                self.assertEqual(outcome["status"], "refused", outcome)
        self.assertEqual(self.request("/api/workspace/create", self.auth, "POST", {"name": "x"})[0], 400)
        self.assertEqual(list(self.places.iterdir()), [])

    @needs_git
    def test_a_new_project_has_a_first_version(self):
        self.launch()
        self.assertIs(self.workspace()["versions"], True)
        self.answer(self.places)
        outcome = self.call("/create", {"title": " Harbour log ", **KIM})
        state, versions = self.opened_versions(outcome)
        self.assertEqual((state["changes"], state["writer"]), ([], KIM))
        version, = versions
        self.assertEqual((version["note"], version["kind"], version["author"]), ("First version", "first", "Kim Berg"))
        root = self.places / "harbour-log"
        saved = (root / DOT_FILE).read_text(encoding="utf-8")
        self.assertEqual((json.loads(saved)["name"], json.loads(saved)["document"]), ("Harbour log", "harbour-log.adoc"))
        self.assertNotIn(KIM["name"], saved)
        self.assertNotIn(KIM["email"], saved)
        self.assertEqual((root / "harbour-log.adoc").read_text(encoding="utf-8"), "= Harbour log\n")
        self.assertEqual([p["name"] for p in self.workspace()["settings"]["projects"]], ["Harbour log"])
        # Without a writer, versions wait until the project asks for one.
        self.answer(self.places)
        state, _ = self.opened_versions(self.call("/create", {"title": "Tide table"}))
        self.assertEqual(state["availability"]["state"], "off")

    def test_a_new_project_opens_without_git(self):
        self.environment["PATH"] = str(self.runtime / "ruby/bin")
        self.launch()
        self.assertIs(self.workspace()["versions"], False)
        for title, writer in (("Star chart", {}), ("Moon chart", KIM)):
            with self.subTest(title=title):
                self.answer(self.places)
                state, _ = self.opened_versions(self.call("/create", {"title": title, **writer}))
                self.assertEqual(state["availability"]["state"], "noGit")
                root = self.places / title.lower().replace(" ", "-")
                self.assertEqual(sorted(p.name for p in root.iterdir()), [DOT_FILE, f"{root.name}.adoc"])

    @needs_git
    def test_a_new_project_opens_when_versions_cannot_start(self):
        # The chosen folder is inside another project that has a history.
        subprocess.run(["git", "init", "--quiet", self.places], env=self.environment, stdin=subprocess.DEVNULL,
                       check=True, timeout=30)
        self.launch()
        self.answer(self.places)
        outcome = self.call("/create", {"title": "Inner notes", **KIM})
        self.assertEqual(self.opened_document(outcome), "inner-notes.adoc")
        root = self.places / "inner-notes"
        self.assertEqual(sorted(p.name for p in root.iterdir()), [DOT_FILE, "inner-notes.adoc"])
        self.assertNotIn("versions", json.loads((root / DOT_FILE).read_text(encoding="utf-8")))
        self.assertEqual(len(self.workspace()["settings"]["projects"]), 1)

    def test_the_writer_is_remembered(self):
        self.launch()
        bad = "Your name or email has a character that can't be used."
        for writer, message in (({"name": " ", "email": ""}, "Enter your name."),
                                ({"name": "<>", "email": ""}, bad),
                                ({"name": "Kim\nBerg", "email": ""}, bad),
                                ({"name": "Kim", "email": "kim\t@example.com"}, bad)):
            with self.subTest(writer=writer):
                # No answers are queued: a refused writer must not open a dialog.
                refused = self.call("/create", {"title": "Bird list", **writer})
                self.assertEqual(refused, {"status": "refused", "message": message})
        for payload in ({"title": "Bird list", "name": "Kim"}, {"title": "Bird list", "name": 1, "email": ""},
                        {"title": "Bird list", **KIM, "path": "/tmp"}):
            with self.subTest(payload=payload):
                self.assertEqual(self.request("/api/workspace/create", self.auth, "POST", payload)[0], 400)
        # A title that is refused, or a dialog that is closed, keeps nothing.
        self.answer(self.places, "cancel")
        self.assertEqual(self.call("/create", {"title": "NUL", **KIM})["status"], "refused")
        self.assertEqual(self.call("/create", {"title": "Bird list", **KIM}), {"status": "cancelled"})
        self.assertEqual(list(self.places.iterdir()), [])
        self.assertNotIn("writer", self.workspace()["settings"])

        self.call("/settings", {"language": "sv", "appearance": "dark"}, "PUT")
        self.answer(self.places)
        outcome = self.call("/create", {"title": "Bird list", "name": " Kim Berg ", "email": "kim@example.com "})
        self.assertEqual(outcome["status"], "opened", outcome)
        self.assertEqual(self.workspace()["settings"]["writer"], KIM)
        # The next start of the editor knows the writer too, and takes a new name.
        # It reads the answers from the first one again.
        self.answers.write_text("", encoding="utf-8")
        self.launch()
        self.assertEqual(self.workspace()["settings"]["writer"], KIM)
        self.answer(self.places)
        self.call("/create", {"title": "Bee list", "name": "Kim B.", "email": ""})
        state = self.workspace()["settings"]
        self.assertEqual(state["writer"], {"name": "Kim B.", "email": ""})
        self.assertEqual([p["name"] for p in state["projects"]], ["Bee list", "Bird list"])
        self.assertEqual((state["language"], state["appearance"]), ("sv", "dark"))
        # A settings file that can't be read or moved aside is never overwritten,
        # so the name can't be kept. The project is created and opens all the same.
        self.settings.write_bytes(b"{not json")
        (self.settings.with_name("settings.invalid.json") / "kept").mkdir(parents=True)
        self.answer(self.places)
        outcome = self.call("/create", {"title": "Moth list", **KIM})
        self.assertEqual(self.opened_document(outcome), "moth-list.adoc")
        self.assertEqual(self.settings.read_bytes(), b"{not json")

    def test_missing_project_is_unavailable(self):
        folder = self.project("Atlas", {"maps/world.adoc": "= World\n",
                                        DOT_FILE: json.dumps({"version": 1, "document": "maps/world.adoc"})})
        self.launch()
        self.assertEqual(self.opened_document(self.open_folder(folder, "yes")), "maps/world.adoc")
        entry, = self.workspace()["settings"]["projects"]
        shutil.rmtree(folder)
        state = self.workspace()
        self.assertEqual(state["available"], {entry["id"]: False})
        self.assertEqual(len(state["settings"]["projects"]), 1)
        outcome = self.call(f"/projects/{entry['id']}/open")
        self.assertEqual(outcome["status"], "refused", outcome)
        self.assertFalse(folder.exists())
        self.assertEqual(self.workspace()["settings"]["projects"], state["settings"]["projects"])
        unknown = self.call("/projects/no-such-id/open")
        self.assertEqual(unknown["status"], "refused", unknown)

    def test_the_list_takes_the_name_that_a_project_got(self):
        folder = self.project("old-folder", {"texts/a.txt": "= A\n"})
        self.launch()
        outcome = self.open_folder(folder, "yes")
        self.call("/configure", {"token": outcome["token"], "document": "texts/a.txt", "save": True})
        entry, = self.workspace()["settings"]["projects"]
        self.assertEqual(entry["name"], "old-folder")
        settings = json.loads((folder / DOT_FILE).read_text(encoding="utf-8"))
        for name, listed in (("Harbour log", "Harbour log"), (" ", "Harbour log")):
            (folder / DOT_FILE).write_text(json.dumps({**settings, "name": name}), encoding="utf-8")
            self.opened_document(self.call(f"/projects/{entry['id']}/open"))
            self.assertEqual([p["name"] for p in self.workspace()["settings"]["projects"]], [listed])

    def test_locate_moves_the_entry(self):
        folder = self.project("Atlas", {"world.adoc": "= World\n",
                                        DOT_FILE: json.dumps({"version": 1, "document": "world.adoc"})})
        self.launch()
        self.open_folder(folder, "yes")
        entry, = self.workspace()["settings"]["projects"]
        moved = folder.rename(self.places / "Atlas moved")
        self.assertFalse(self.workspace()["available"][entry["id"]])
        self.answer("cancel")
        self.assertEqual(self.call(f"/projects/{entry['id']}/locate"), {"status": "cancelled"})
        # A new folder is a new trust decision.
        self.answer(moved, "yes")
        self.assertEqual(self.opened_document(self.call(f"/projects/{entry['id']}/locate")), "world.adoc")
        state = self.workspace()
        located, = state["settings"]["projects"]
        self.assertEqual((located["id"], located["name"]), (entry["id"], "Atlas"))
        self.assertEqual(located["source"]["path"], str(moved))
        self.assertEqual(state["available"], {entry["id"]: True})

    def test_trust_asked_once(self):
        cautious = self.project("Cautious", {"a.adoc": "= A\n", DOT_FILE: json.dumps({"version": 1, "document": "a.adoc"})})
        trusted = self.project("Trusted", {"b/c.asc": "= C\n", DOT_FILE: json.dumps({"version": 1, "document": "b/c.asc"})})
        self.launch()
        self.assertEqual(self.open_folder(cautious, "no"), {"status": "cancelled"})
        self.assertEqual(self.workspace()["settings"]["projects"], [])
        self.assertEqual(self.opened_document(self.open_folder(trusted, "yes")), "b/c.asc")
        entry, = self.workspace()["settings"]["projects"]
        self.assertTrue(entry["trusted"])
        # No answers are queued, so a second trust question would be answered "no".
        for _ in range(2):
            self.assertEqual(self.opened_document(self.call(f"/projects/{entry['id']}/open")), "b/c.asc")
        self.assertEqual(self.opened_document(self.open_folder(trusted)), "b/c.asc")
        self.assertEqual(len(self.workspace()["settings"]["projects"]), 1)

    def test_remove_keeps_files(self):
        folder = self.project("Keep", {"keep.adoc": "= Keep\n", DOT_FILE: json.dumps({"version": 1, "document": "keep.adoc"})})
        self.launch()
        self.open_folder(folder, "yes")
        entry, = self.workspace()["settings"]["projects"]
        state = self.call(f"/projects/{entry['id']}", method="DELETE")
        self.assertEqual(state["settings"]["projects"], [])
        self.assertEqual(self.call(f"/projects/{entry['id']}", method="DELETE")["settings"]["projects"], [])
        self.assertEqual(sorted(p.name for p in folder.iterdir()), [DOT_FILE, "keep.adoc"])
        self.assertEqual(json.loads(self.settings.read_text(encoding="utf-8"))["projects"], [])

    def test_open_file_is_not_listed(self):
        folder = self.project("Loose", {"letters/draft.adoc": "= Draft\n", "letters/other.adoc": "= Other\n"})
        self.launch()
        self.answer(folder / "letters/draft.adoc", "yes")
        self.assertEqual(self.opened_document(self.call("/open-file"), versions=False), "draft.adoc")
        self.assertEqual(self.workspace()["settings"]["projects"], [])
        self.assertFalse((folder / "letters" / DOT_FILE).exists())
        self.answer(folder / "letters/draft.adoc", "no")
        self.assertEqual(self.call("/open-file"), {"status": "cancelled"})
        (folder / "notes.md").write_text("# Notes\n", encoding="utf-8")
        self.answer(folder / "notes.md")
        refused = self.call("/open-file")
        self.assertEqual(refused["status"], "refused", refused)
        self.answer("cancel")
        self.assertEqual(self.call("/open-file"), {"status": "cancelled"})

    def test_open_file_ignores_dot_file(self):
        folder = self.project("Manual", {"main.adoc": "= Main\n", "other.adoc": "= Other\n",
                                         DOT_FILE: json.dumps({"version": 1, "document": "main.adoc"})})
        self.launch()
        self.answer(folder / "other.adoc", "yes")
        self.assertEqual(self.opened_document(self.call("/open-file"), versions=False), "other.adoc")
        self.assertEqual(self.workspace()["settings"]["projects"], [])
        self.assertEqual(json.loads((folder / DOT_FILE).read_text(encoding="utf-8"))["document"], "main.adoc")

    def test_corrupt_settings_are_moved_aside(self):
        self.settings.parent.mkdir()
        self.settings.write_bytes(b"{not json")
        self.launch()
        state = self.workspace()
        self.assertEqual((state["settings"], state["available"]), (DEFAULTS, {}))
        self.assertFalse(self.settings.exists())
        aside = self.settings.with_name("settings.invalid.json")
        self.assertEqual(aside.read_bytes(), b"{not json")
        self.call("/settings", {"language": "sv"}, "PUT")
        self.assertEqual(json.loads(self.settings.read_text(encoding="utf-8"))["language"], "sv")
        self.assertEqual(aside.read_bytes(), b"{not json")

    def test_settings_that_cannot_be_moved_aside_are_not_changed(self):
        self.settings.parent.mkdir()
        self.settings.write_bytes(b"{not json")
        # A folder in the way: the unreadable file can't be moved aside.
        (self.settings.with_name("settings.invalid.json") / "kept").mkdir(parents=True)
        self.launch()
        state = self.workspace()
        self.assertEqual((state["settings"], state["available"]), (DEFAULTS, {}))
        status, _, body = self.request("/api/workspace/settings", self.auth, "PUT", {"language": "sv"})
        self.assertEqual(status, 409, body)
        self.assertEqual(json.loads(body)["error"],
                         "The settings file cannot be read or moved aside, so it was left unchanged.")
        self.assertEqual(self.request("/api/workspace/projects/any", self.auth, "DELETE")[0], 409)
        self.assertEqual(self.settings.read_bytes(), b"{not json")

    def test_launcher_serves_no_project_files(self):
        folder = self.project("Private", {"secret.adoc": "= Secret\n", "pictures/photo.png": "png",
                                          DOT_FILE: json.dumps({"version": 1, "document": "secret.adoc"})})
        self.launch()
        self.assertEqual(self.open_folder(folder, "yes")["status"], "opened")
        for path in ("/api/project", "/api/project-files?from=secret.adoc&folder=", "/api/project-file",
                     "/api/project-resource?from=secret.adoc&include=secret.adoc", "/api/settings",
                     "/_ade-project/x", "/_ade-project/pictures/photo.png", "/api/pdf-preview"):
            with self.subTest(path=path):
                status, _, body = self.request(path, self.auth)
                self.assertEqual(status, 404, body)
                self.assertNotIn(b"Secret", body)
        for path in ("/api/project-file", "/api/settings"):
            self.assertEqual(self.request(path, self.auth, "PUT", {"source": "x"})[0], 404)


if __name__ == "__main__":
    unittest.main()
