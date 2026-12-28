"""Exercise the project service's versions over HTTP, with projects made here."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import time
import unittest
from urllib.parse import quote, urlencode, urlsplit

sys.path.insert(0, str(Path(__file__).resolve().parent))
import project_service  # noqa: E402


CHECK = project_service.ROOT / "service/target/debug/examples" / (
    "desktop_check.exe" if os.name == "nt" else "desktop_check")
DOT_FILE = ".asciidoc-editor.json"
API = "/api/versions"
KIM = {"name": "Kim Berg", "email": "kim@example.com"}
GIT_WORDS = re.compile(r"\b(git|commits?|branch|push|pull|merge|rebase|checkout|repository|head|index|hash"
                       r"|[0-9a-f]{40}|[0-9a-f]{64})\b", re.IGNORECASE)
PICTURE = b"\x89PNG\r\n\x1a\n\0one\r\n"


def everything(root):
    """Every file and folder under `root`, with its content."""
    return {path.relative_to(root).as_posix(): path.read_bytes() if path.is_file() else None
            for path in root.rglob("*")}


def digest(data):
    return hashlib.sha256(data).hexdigest()


class Project(unittest.TestCase):
    """A project folder and its service. The settings of the person who runs
    the tests are neither read nor changed."""

    def setUp(self):
        temporary = TemporaryDirectory(ignore_cleanup_errors=os.name == "nt")
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name).resolve()
        self.home = self.directory / "home"
        self.dist = self.directory / "dist"
        for folder in (self.home, self.dist):
            folder.mkdir()
        (self.dist / "index.html").write_text("<head></head><main>Editor</main>", encoding="utf-8")
        self.environment = {"HOME": str(self.home), "USERPROFILE": str(self.home),
                            "XDG_CONFIG_HOME": str(self.home / "config")}
        self.headers = {}

    def project(self, name, files):
        self.root = self.directory / name
        for path, content in files.items():
            self.write(path, content)
        return self.root

    def write(self, path, content):
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(content if isinstance(content, bytes) else content.encode())

    def serve(self, document, edit=True, **environment):
        profile = project_service.Profile(self.root, self.root / document, edit_project_files=edit)
        self.port = project_service.start(self, profile.args(self.dist), **{**self.environment, **environment})

    def request(self, method, path, payload=None, headers=None):
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=30)
        try:
            body = payload if isinstance(payload, bytes) else json.dumps(payload) if payload is not None else None
            sent = {"Content-Type": "application/json"} if body is not None else {}
            connection.request(method, path, body=body, headers={**sent, **self.headers, **(headers or {})})
            response = connection.getresponse()
            response.body = response.read()
            return response
        finally:
            connection.close()

    def call(self, method, path, payload=None, status=200):
        response = self.request(method, path, payload)
        self.assertEqual(response.status, status, (path, response.body))
        return json.loads(response.body)

    def post(self, name, payload, status=200):
        return self.call("POST", f"{API}/{name}", payload, status)

    def refused(self, status, method, path, payload=None):
        """The sentence for the writer."""
        return self.call(method, path, payload, status)["error"]

    def start(self, name="Field guide"):
        return self.post("start", {"projectName": name, **KIM}, 201)

    def status(self):
        return self.call("GET", API)

    def changed(self):
        return [change["path"] for change in self.status()["changes"]]

    def file(self, version, include, start="", status=200):
        query = {"version": version, "from": start, "include": include}
        return self.call("GET", f"{API}/file?{urlencode(query)}", status=status)

    def put(self, document, source, revision):
        payload = {"document": document, "source": source, "revision": revision}
        return self.request("PUT", "/api/project-file", payload)


class WithoutGit(Project):
    def test_without_git(self):
        self.project("Loose pages", {"pages/one.asc": "= One\n\ninclude::two.txt[]\n", "pages/two.txt": "Two\n"})
        empty = self.directory / "empty"
        empty.mkdir()
        self.serve("pages/one.asc", PATH=str(empty))
        self.assertTrue(self.call("GET", "/api/project")["projectVersions"])
        status = self.status()
        self.assertEqual(status["availability"]["state"], "noGit")
        message = status["availability"]["message"]
        self.assertIn("Install it", message)
        self.assertEqual((status["changes"], status["writer"]), ([], None))
        for name, payload in (("start", {"projectName": "P", **KIM}), ("use", KIM), ("return", {}),
                              ("save", {"note": "n", "files": [], "mark": None}), ("list", {"files": None, "before": None})):
            with self.subTest(name=name):
                self.assertEqual(self.refused(409, "POST", f"{API}/{name}", payload), message)
        self.assertEqual(self.post("uses", {"files": ["pages/two.txt"]}),
                         {"pages/two.txt": {"documents": ["pages/one.asc"], "possiblyMore": False}})
        self.assertEqual(self.post("pictures", {"version": None, "files": ["pages/two.txt"]}),
                         {"pages/two.txt": digest(b"Two\n")})
        # The document still saves.
        self.assertEqual(self.put("pages/one.asc", "= Changed\n", digest(b"= One\n\ninclude::two.txt[]\n")).status, 200)
        self.assertEqual((self.root / "pages/one.asc").read_bytes(), b"= Changed\n")
        self.assertEqual(sorted(p.name for p in self.root.iterdir()), ["pages"])


@unittest.skipUnless(shutil.which("git"), "needs Git on PATH")
class Versions(Project):
    def git(self, *args):
        environment = {k: v for k, v in os.environ.items() if not k.upper().startswith("GIT_")}
        result = subprocess.run(["git", "-c", "user.name=Robin", "-c", "user.email=robin@example.com", *args],
                                cwd=self.root, env={**environment, **self.environment}, stdin=subprocess.DEVNULL,
                                capture_output=True, timeout=60)
        self.assertEqual(result.returncode, 0, (args, result.stderr))
        return result.stdout.decode().strip()

    def found(self, name, files):
        """A project whose history another program made."""
        self.project(name, files)
        self.git("init", "-q", "-b", "trunk")
        self.git("config", "core.autocrlf", "false")
        self.git("add", ".")
        self.git("commit", "-q", "-m", "one")

    def serve_with_pauses(self, document):
        """Serves the project with a Git that can wait in the middle of a call."""
        if os.name == "nt":
            return self.serve(document)
        tools = self.directory / "tools"
        tools.mkdir()
        self.pause, self.paused = tools / "pause", tools / "paused"
        script = tools / "git"
        script.write_text(f"""#!/bin/sh
if [ -e '{self.pause}' ]; then
  case " $* " in *" $(cat '{self.pause}') "*)
    : > '{self.paused}'
    n=0
    while [ -e '{self.pause}' ] && [ $n -lt 600 ]; do n=$((n+1)); sleep 0.05; done
  esac
fi
exec '{shutil.which("git")}' "$@"
""", encoding="utf-8")
        script.chmod(0o755)
        self.serve(document, PATH=str(tools) + os.pathsep + os.environ["PATH"])

    @contextmanager
    def during(self, command, request):
        """Runs the block in the middle of a request, which it gets as a future.
        On Windows, just beside it."""
        with ThreadPoolExecutor(1) as pool:
            if os.name == "nt":
                yield pool.submit(request)
                return
            self.pause.write_text(command, encoding="utf-8")
            try:
                future = pool.submit(request)
                end = time.monotonic() + 30
                while not self.paused.exists():
                    self.assertFalse(future.done(), "the request never came to the pause")
                    self.assertLess(time.monotonic(), end)
                    time.sleep(0.005)
                yield future
                self.assertFalse(future.done())
            finally:
                self.pause.unlink()
                self.paused.unlink(missing_ok=True)

    def test_start_save_list_read_restore(self):
        guide = "= Guide\n\ninclude::../parts/start.txt[]\n\nimage::../art/tap.png[]\n"
        self.project("Water", {"books/guide.adoc": guide, "parts/start.txt": "== Start\r\n\r\nOn.\r\n",
                               "art/tap.png": PICTURE, "notes.md": "x"})
        self.serve("books/guide.adoc")
        self.assertTrue(self.call("GET", "/api/project")["projectVersions"])
        self.assertEqual(self.status(), {"availability": {"state": "off", "projectName": "Water"},
                                         "writer": None, "changes": [], "last": None})
        self.assertFalse((self.root / ".git").exists() or (self.root / DOT_FILE).exists())

        started = self.start()
        first = self.post("list", {"files": None, "before": None})["versions"][0]["id"]
        self.assertEqual(started, {"availability": {"state": "on"}, "writer": KIM, "changes": [], "last": first})
        settings = (self.root / DOT_FILE).read_text(encoding="utf-8")
        self.assertEqual(json.loads(settings)["name"], "Field guide")
        self.assertNotIn("Kim", settings)

        # A document that is saved here is a change since the first version.
        part = self.call("GET", "/api/project?" + urlencode({"from": "books/guide.adoc", "include": "../parts/start.txt"}))
        self.assertEqual(self.put("parts/start.txt", "== Start\n\nOff.\n", part["revision"]).status, 200)
        self.write("art/tap.png", PICTURE + b"two")
        self.write("books/new.ad", "= New\n")
        self.assertEqual(self.changed(), ["art/tap.png", "books/new.ad", "parts/start.txt"])
        self.assertEqual(self.status()["changes"][2], {"path": "parts/start.txt", "kind": "text", "what": "changed",
                                                       "title": "Start", "sections": ["Start"]})
        saved = self.post("save", {"note": " Turned off ", "files": ["parts/start.txt", "art/tap.png"], "mark": None}, 201)
        self.assertEqual((saved["note"], saved["kind"], saved["author"], saved["files"]),
                         ("Turned off", "saved", "Kim Berg", 2))
        self.assertEqual(self.changed(), ["books/new.ad"])

        page = self.post("list", {"files": None, "before": None})
        self.assertEqual([v["note"] for v in page["versions"]], ["Turned off", "First version"])
        self.assertEqual((page["more"], page["versions"][0]), (False, saved))
        first = page["versions"][1]
        self.assertEqual(self.post("list", {"files": None, "before": saved["id"]})["versions"], [first])
        listed = self.post("list", {"files": ["books/guide.adoc"], "before": None})["versions"]
        self.assertEqual([v["id"] for v in listed], [first["id"]])

        # The document itself, with and without `from`, and what it includes.
        self.assertEqual(self.file(first["id"], "books/guide.adoc"), {"document": "books/guide.adoc", "source": guide})
        self.assertEqual(self.call("GET", f"{API}/file?" + urlencode({"version": first["id"], "include": "books/guide.adoc"})),
                         {"document": "books/guide.adoc", "source": guide})
        for version, text in ((first, "== Start\r\n\r\nOn.\r\n"), (saved, "== Start\n\nOff.\n")):
            self.assertEqual(self.file(version["id"], "../parts/start.txt", "books/guide.adoc"),
                             {"document": "parts/start.txt", "source": text})
            self.assertEqual(self.request("HEAD", f"/_ade-version/{version['id']}/art/tap.png").status, 200)
        files = ["art/tap.png", "art/gone.png", "books/guide.adoc"]
        old, new, now = (self.post("pictures", {"version": v, "files": files})
                         for v in (first["id"], saved["id"], None))
        self.assertEqual(old, {"art/gone.png": None, "art/tap.png": digest(PICTURE),
                               "books/guide.adoc": digest(guide.encode())})
        self.assertEqual(new, now)
        self.assertNotEqual(old["art/tap.png"], new["art/tap.png"])
        self.assertEqual(self.post("uses", {"files": ["parts/start.txt", "books/new.ad"]}),
                         {"books/new.ad": {"documents": [], "possiblyMore": False},
                          "parts/start.txt": {"documents": ["books/guide.adoc"], "possiblyMore": False}})

        restored = self.post("restore", {"version": first["id"], "files": ["parts/start.txt", "art/tap.png"], "mark": None})
        self.assertEqual((restored["version"]["kind"], restored["version"]["note"]),
                         ("restored", "Restored “First version”"))
        files = {file["path"]: file for file in restored["files"]}
        self.assertEqual(files["parts/start.txt"], {"path": "parts/start.txt", "previous": digest(b"== Start\n\nOff.\n"),
                                                    "revision": part["revision"], "source": "== Start\r\n\r\nOn.\r\n"})
        self.assertIsNone(files["art/tap.png"]["source"])
        self.assertEqual((self.root / "art/tap.png").read_bytes(), PICTURE)
        notes = [v["note"] for v in self.post("list", {"files": None, "before": None})["versions"]]
        self.assertEqual(notes, ["Restored “First version”", "Before restoring", "Turned off", "First version"])
        self.assertEqual(self.changed(), [])
        # The revision in the answer is the one to save against.
        self.assertEqual(self.put("parts/start.txt", "== Again\n", part["revision"]).status, 200)

    def test_a_reader_session_changes_nothing(self):
        self.project("Read", {"a/main.asciidoc": "= A\n", "b.txt": "= B\n"})
        self.serve("a/main.asciidoc")
        self.start("Read")
        first = self.post("list", {"files": None, "before": None})["versions"][0]["id"]
        self.write("b.txt", "= B2\n")
        # What another session can leave, and would put right itself.
        (self.root / ".asciidoc-editor-0123456789abcdef").mkdir()
        (self.root / ".git/asciidoc-editor-writing").write_text("0 1000\n", encoding="utf-8")
        before = everything(self.root)
        self.serve("a/main.asciidoc", edit=False)
        self.assertTrue(self.call("GET", "/api/project")["projectVersions"])
        for name, payload in (("start", {"projectName": "P", **KIM}), ("use", KIM), ("return", {}),
                              ("save", {"note": "n", "files": ["b.txt"], "mark": None}),
                              ("restore", {"version": first, "files": ["b.txt"], "mark": None}), ("save", None)):
            with self.subTest(name=name):
                self.refused(403, "POST", f"{API}/{name}", payload)
        self.assertEqual(self.changed(), ["b.txt"])
        self.assertEqual(len(self.post("list", {"files": None, "before": None})["versions"]), 1)
        self.assertEqual(self.file(first, "b.txt")["source"], "= B\n")
        self.post("pictures", {"version": first, "files": ["b.txt"]})
        self.post("uses", {"files": ["b.txt"]})
        self.post("titles", {"files": ["b.txt"]})
        self.post("names", {"version": first, "files": ["B.txt"]})
        self.assertEqual(everything(self.root), before)

    def test_a_lost_answer_can_be_asked_for(self):
        self.project("Lost", {"a.ad": "= A\n", "b.csv": "1\n"})
        self.serve_with_pauses("a.ad")
        self.start("Lost")
        made = lambda mark: self.call("POST", f"{API}/made", {"mark": mark})
        self.assertIsNone(made("one"))
        first = self.status()["last"]
        self.write("a.ad", "= A2\n")
        self.write("b.csv", "2\n")
        save = {"note": "Same", "files": ["a.ad"], "mark": "one"}
        # A question in the middle of it is answered once the version is there.
        with ThreadPoolExecutor(1) as pool:
            with self.during("commit-tree", lambda: self.post("save", save, 201)) as saving:
                asked = pool.submit(made, "one")
                time.sleep(0.3)
                if os.name != "nt":
                    self.assertFalse(asked.done())
            version = saving.result()
            self.assertEqual(asked.result(timeout=15), version if os.name != "nt" else asked.result())
        self.assertEqual([self.status()["last"], first == version["id"]], [version["id"], False])
        # The same request again, also with later changes, adds nothing.
        self.write("a.ad", "= A3\n")
        self.assertEqual(self.post("save", save, 201), version)
        self.assertEqual(self.changed(), ["a.ad", "b.csv"])
        # Another window can use the same words.
        other = self.post("save", {**save, "mark": "two"}, 201)
        self.assertNotEqual(other["id"], version["id"])
        self.assertEqual([made("one"), made("two"), made("three")], [version, other, None])
        # What was refused made no version.
        self.refused(409, "POST", f"{API}/save", {**save, "mark": "three"})
        self.assertIsNone(made("three"))
        self.assertEqual(len(self.post("list", {"files": None, "before": None})["versions"]), 3)
        # Another service doesn't know the marks, but it knows the last version.
        self.serve("a.ad")
        self.assertEqual([made("two"), self.status()["last"]], [None, other["id"]])

    def test_one_press_restores_once(self):
        self.project("Twice", {"a.ad": "= A\n", "b.csv": "1\n"})
        self.serve_with_pauses("a.ad")
        self.start("Twice")
        made = lambda mark: self.call("POST", f"{API}/made", {"mark": mark})
        first = self.status()["last"]
        self.write("a.ad", "= A2\n")
        press = {"version": first, "files": ["a.ad"], "mark": "one"}
        with ThreadPoolExecutor(1) as pool:
            with self.during("commit-tree", lambda: self.post("restore", press)) as restoring:
                asked = pool.submit(made, "one")
                time.sleep(0.3)
                if os.name != "nt":
                    self.assertFalse(asked.done())
            restored = restoring.result()
            self.assertEqual(asked.result(timeout=15)["id"], restored["version"]["id"])
        self.assertEqual([file["path"] for file in restored["files"]], ["a.ad"])
        # The writer goes on, and the same press comes again.
        self.write("a.ad", "= A3\n")
        self.assertEqual(self.post("restore", press), {"version": restored["version"], "files": []})
        self.assertEqual((self.root / "a.ad").read_text(encoding="utf-8"), "= A3\n")
        self.assertEqual(len(self.post("list", {"files": None, "before": None})["versions"]), 3)
        # What was refused can be tried again with the same mark.
        self.refused(404, "POST", f"{API}/restore", {**press, "version": "0" * 40, "mark": "two"})
        self.assertIsNone(made("two"))
        self.assertEqual(len(self.post("restore", {**press, "mark": "two"})["files"]), 1)

    def test_titles(self):
        self.project("Names", {"a.ad": ":x: 1\n\n= Main part\n", "p/b.txt": "Text.\n", "p/c.asciidoc": "== Small\n", "d.csv": "= No\n"})
        self.serve("a.ad")
        self.start("Names")
        names = ["a.ad", "p/b.txt", "p/c.asciidoc", "d.csv", "gone.adoc", "../out.adoc"]
        self.assertEqual(self.post("titles", {"files": names}),
                         {"a.ad": "Main part", "p/b.txt": None, "p/c.asciidoc": "Small", "gone.adoc": None, "../out.adoc": None})

    def test_names(self):
        self.project("Signs", {"a.ad": "= A\n", "art/lock.svg": "<svg/>"})
        self.serve("a.ad")
        id = self.start("Signs")["last"]
        self.assertEqual(self.post("names", {"version": id, "files": ["art/Lock.svg", "gone.png"]}),
                         {"art/Lock.svg": "art/lock.svg"})

    def test_the_project_has_the_name_that_the_writer_gave_it(self):
        self.project("folder-7", {"a.asc": "= A\n"})
        self.serve("a.asc")
        name = lambda: self.call("GET", "/api/project", None)["projectName"]
        self.assertEqual(name(), "folder-7")
        self.start("Water works")
        self.assertEqual(name(), "Water works")

    def test_what_a_stopped_service_leaves_is_in_no_version(self):
        self.project("Left", {"a.txt": "= A\n", "b/c.csv": "1\n"})
        self.serve("a.txt")
        self.start("Left")
        (self.root / "b" / f".asciidoc-editor-{'0a' * 32}").write_text("half")
        self.assertEqual(self.status()["changes"], [])

    def test_saving_waits_for_a_version(self):
        names = [f"part {number:03}/text.adoc" for number in range(200)]
        self.project("Many", {"p.png": PICTURE, **{name: f"= {name}\n" for name in names}})
        self.serve_with_pauses(names[0])
        self.start("Many")
        first = self.post("list", {"files": None, "before": None})["versions"][0]["id"]
        for name in names:
            self.write(name, f"= {name}\n\nChanged.\n")
        left = self.root / ".asciidoc-editor-0123456789abcdef"
        left.mkdir()
        edited = names[::10]
        save = lambda: self.request("POST", f"{API}/save", {"note": "All", "files": names, "mark": None})
        put = lambda name: self.put(name, f"= Edited {name}\n", digest(f"= {name}\n\nChanged.\n".encode()))
        with ThreadPoolExecutor(40) as pool:
            with self.during("commit-tree", save) as saving:
                puts = [pool.submit(put, name) for name in edited]
                puts.append(pool.submit(self.request, "POST", "/api/project-file",
                                        {"document": "new.txt", "source": "= New\n"}))
                puts.append(pool.submit(self.request, "POST", f"{API}/use", KIM))
                time.sleep(0.5)
                # While all of these wait, everything that only reads goes on.
                looks = [pool.submit(self.request, "GET", path) for path in (
                    *[API] * 8, "/", "/api/project", f"{API}/file?version={first}&include=" + quote(names[1]),
                    f"/_ade-version/{first}/p.png", "/_ade-project/p.png")]
                looks.append(pool.submit(self.request, "POST", f"{API}/list", {"files": None, "before": None}))
                looks.append(pool.submit(self.request, "POST", f"{API}/uses", {"files": names[:2]}))
                self.assertEqual([look.result(timeout=15).status for look in looks], [200] * len(looks))
                if os.name != "nt":
                    self.assertEqual(len(json.loads(looks[0].result().body)["changes"]), 200)
                    self.assertFalse(any(future.done() for future in puts))
                    # Only a look that nobody is in the way of puts something right.
                    self.assertTrue(left.exists())
            self.assertEqual(saving.result().status, 201, saving.result().body)
            self.assertEqual([future.result().status for future in puts], [200] * 20 + [201, 200])
        for name in edited:
            self.assertEqual((self.root / name).read_text(encoding="utf-8"), f"= Edited {name}\n")
        # The version has the text from before, so nothing is hidden either.
        self.assertEqual(self.changed(), ["new.txt", *edited])
        self.assertFalse(left.exists())
        version = json.loads(saving.result().body)
        self.assertEqual(version["files"], 200)
        for name in edited[:3]:
            self.assertEqual(self.file(version["id"], name)["source"], f"= {name}\n\nChanged.\n")

    @unittest.skipIf(os.name == "nt", "needs a Git that can wait in the middle of a call")
    def test_a_look_holds_nothing_up(self):
        self.project("Looks", {"a.ad": "= A\n", "b/c.txt": "= C\n"})
        self.serve_with_pauses("a.ad")
        self.start("Looks")
        with self.during("status", self.status) as look:
            self.assertEqual(self.put("b/c.txt", "= C2\n", digest(b"= C\n")).status, 200)
        self.assertEqual([change["path"] for change in look.result()["changes"]], ["b/c.txt"])

    def test_a_video_is_read_once_for_all_its_parts(self):
        video = bytes(range(251)) * 9000
        self.project("Films", {"m.asciidoc": "= M\n", "media/Clip.webm": video, "media/large.png": PICTURE * 99999})
        self.serve("m.asciidoc")
        self.start("Films")
        version = self.git("rev-parse", "main")

        def part(start, name="Clip.webm"):
            path = f"/_ade-version/{version}/media/{name}"
            return self.request("GET", path, headers={"Range": f"bytes={start}-{start + 9}"})

        self.assertEqual((part(5).status, part(5).body), (206, video[5:15]))
        content = self.git("rev-parse", "main:media/Clip.webm")
        content = self.root / ".git/objects" / content[:2] / content[2:]
        content.chmod(0o600)
        content.rename(self.directory / "content")
        self.assertEqual(self.request("GET", f"/_ade-version/{version}/media/large.png").status, 200)
        for start in (0, 1_000_000):
            self.assertEqual((part(start).status, part(start).body), (206, video[start:start + 10]))
        self.assertEqual(part(len(video)).status, 416)
        self.assertEqual(part(0, "clip.webm").body, video[:10])
        # The version still has to be in the project's history.
        (self.directory / "content").rename(content)
        self.write("m.asciidoc", "= M2\n")
        self.post("save", {"note": "Two", "files": ["m.asciidoc"], "mark": None}, 201)
        first, version = version, self.git("rev-parse", "main")
        self.assertEqual(part(3).body, video[3:13])
        self.git("update-ref", "refs/heads/main", first)
        self.assertEqual(part(3).status, 404)

    def test_old_pictures_with_unusual_names(self):
        names = ["Översikt 2.png", "#1 100%.svg", "it's/[b] {c}+d.gif", "Cafe\u0301/Å.webp", "-dash.jpg"]
        self.project("Ö [1]", {"main.ad": "= M\n", "clip.webm": bytes(range(100)),
                               **{name: name.encode() for name in names}})
        self.serve("main.ad")
        self.start("Ö")
        version = self.post("list", {"files": None, "before": None})["versions"][0]["id"]
        for name in names:
            self.write(name, b"new")
        address = lambda name: f"/_ade-version/{version}/{quote(name)}"
        for name in names:
            with self.subTest(name=name):
                response = self.request("GET", address(name))
                self.assertEqual((response.status, response.body), (200, name.encode()))
                self.assertEqual(response.headers["Content-Type"],
                                 self.request("GET", "/_ade-project/" + quote(name)).headers["Content-Type"])
        # In other letters, as such a reference works on a Mac and on Windows.
        self.assertEqual(self.request("GET", address("översikt 2.PNG")).body, names[0].encode())
        # A player asks for a part.
        response = self.request("GET", address("clip.webm"), headers={"Range": "bytes=10-19"})
        self.assertEqual((response.status, response.body), (206, bytes(range(10, 20))))
        self.assertEqual((response.headers["Content-Range"], response.headers["Accept-Ranges"]),
                         ("bytes 10-19/100", "bytes"))
        response = self.request("GET", address("clip.webm"), headers={"Range": "bytes=-5"})
        self.assertEqual((response.status, response.body), (206, bytes(range(95, 100))))
        response = self.request("GET", address("clip.webm"), headers={"Range": "bytes=100-"})
        self.assertEqual((response.status, response.body, response.headers["Content-Range"]), (416, b"", "bytes */100"))

    def test_old_pictures_are_sandboxed(self):
        drawing = "<svg xmlns='http://www.w3.org/2000/svg'><script>1</script></svg>"
        self.project("Draw", {"main.txt": "= M\n", "art/d.svg": drawing, "page.html": "<p>"})
        self.serve("main.txt")
        self.start("Draw")
        version = self.post("list", {"files": None, "before": None})["versions"][0]["id"]
        response = self.request("GET", f"/_ade-version/{version}/art/d.svg")
        self.assertEqual((response.status, response.body.decode()), (200, drawing))
        now = self.request("GET", "/_ade-project/art/d.svg")
        self.assertEqual(response.headers["Content-Security-Policy"], "sandbox")
        for name in ("Content-Security-Policy", "Content-Type", "X-Content-Type-Options", "Cross-Origin-Resource-Policy"):
            self.assertEqual(response.headers[name], now.headers[name], name)
        # What a version has never changes, but a file in the folder does.
        self.assertEqual(response.headers["Cache-Control"], "private, max-age=31536000, immutable")
        self.assertEqual(now.headers["Cache-Control"], "no-store")
        for path in (f"{version}/page.html", f"{version}/main.txt", f"{version}/art/gone.png", f"{version}/../art/d.svg",
                     f"{version}/%2e%2e/d.svg", f"{version}/.git/d.svg", f"{version}", "", f"{'0' * 40}/art/d.svg",
                     "HEAD/art/d.svg", f"{version}%5E/art/d.svg", f"--help/art/d.svg"):
            with self.subTest(path=path):
                response = self.request("GET", "/_ade-version/" + path)
                self.assertEqual((response.status, response.headers["Cache-Control"]), (404, "no-store"))
        self.assertEqual(self.request("POST", f"/_ade-version/{version}/art/d.svg", {}).status, 404)

    def test_opening_changes_nothing(self):
        self.found("Theirs", {"docs/x.adoc": "= X\n\ninclude::y.txt[]\n", "docs/y.txt": "Y\n", "p.png": PICTURE,
                              DOT_FILE: '{"version": 1, "document": "docs/x.adoc"}'})
        self.write("docs/y.txt", "Y2\n")
        self.write("docs/new.asc", "= New\n")
        self.git("add", "docs/new.asc")
        before = everything(self.root)
        self.serve("docs/x.adoc")
        for path in ("/", "/api/project", "/api/project-files?from=docs/x.adoc&folder=docs", "/_ade-project/p.png"):
            self.assertEqual(self.request("GET", path).status, 200, path)
        status = self.status()
        self.assertEqual(status["availability"], {"state": "found", "connection": None})
        self.assertEqual([c["path"] for c in status["changes"]], ["docs/new.asc", "docs/y.txt"])
        version, = self.post("list", {"files": None, "before": None})["versions"]
        self.assertEqual(self.file(version["id"], "y.txt", "docs/x.adoc")["source"], "Y\n")
        self.assertEqual(self.request("GET", f"/_ade-version/{version['id']}/p.png").body, PICTURE)
        self.post("pictures", {"version": version["id"], "files": ["p.png"]})
        self.post("pictures", {"version": None, "files": ["p.png"]})
        self.post("uses", {"files": ["docs/y.txt"]})
        self.assertEqual(everything(self.root), before)

    def test_a_found_history_is_used_and_returned_to(self):
        self.found("Theirs", {"x.asciidoc": "= X\n"})
        self.serve("x.asciidoc")
        save = {"note": "Mine", "files": ["x.asciidoc", DOT_FILE], "mark": None}
        self.write("x.asciidoc", "= X2\n")
        self.assertEqual(self.refused(409, "POST", f"{API}/save", save), "Versions aren't turned on for this project.")
        self.assertEqual(self.refused(400, "POST", f"{API}/use", {"name": " ", "email": ""}), "Enter your name.")
        self.assertEqual(self.status()["availability"]["state"], "found")
        used = self.post("use", {"name": " Kim ", "email": ""})
        self.assertEqual((used["availability"], used["writer"]), ({"state": "on"}, {"name": "Kim", "email": ""}))
        self.assertEqual(self.post("save", save, 201)["author"], "Kim")
        # Once versions are on, only the name changes.
        self.assertEqual(self.post("use", KIM)["writer"], KIM)
        self.assertEqual(self.git("log", "-1", "--format=%an|%s"), "Kim|Mine")

        self.git("switch", "-q", "-c", "other")
        paused = self.status()["availability"]
        self.assertEqual((paused["state"], paused["canReturn"]), ("paused", True))
        self.assertEqual(self.refused(409, "POST", f"{API}/save", save), paused["message"])
        self.assertEqual(self.post("return", {})["availability"], {"state": "on"})
        self.assertEqual(self.git("symbolic-ref", "HEAD"), "refs/heads/trunk")

    def test_a_known_writer_is_needed(self):
        self.project("Names", {"a.txt": "= A\n"})
        self.serve("a.txt")
        self.start("Names")
        version = self.post("list", {"files": None, "before": None})["versions"][0]["id"]
        self.write("a.txt", "= A2\n")
        # Without a settings file, the name is gone with the service.
        self.serve("a.txt")
        self.assertIsNone(self.status()["writer"])
        for name, payload in (("save", {"note": "n", "files": ["a.txt"], "mark": None}),
                              ("restore", {"version": version, "files": ["a.txt"], "mark": None})):
            self.assertEqual(self.refused(409, "POST", f"{API}/{name}", payload), "Enter your name first.")
        self.post("use", KIM)
        self.post("save", {"note": "n", "files": ["a.txt"], "mark": None}, 201)

    def test_included_files_are_found_as_on_a_disk(self):
        self.project("Finds", {"book/main.adoc": "= M\n", "Parts/Översikt.asc": "O\n", "Parts/code.py": "x = 1\n",
                               "Parts/latin.txt": b"Caf\xe9\n", "Parts/odd.csv": b"a\x01b\n", "top.ad": "T\n", "p.png": PICTURE})
        self.serve("book/main.adoc")
        self.start("Finds")
        version = self.post("list", {"files": None, "before": None})["versions"][0]["id"]
        shutil.rmtree(self.root / "Parts")
        found = lambda include, start="": self.file(version, include, start)["document"]
        main = "book/main.adoc"
        self.assertEqual(found("../parts/o\u0308versikt.ASC", main), "Parts/Översikt.asc")
        self.assertEqual(found("./../Parts//code.py", main), "Parts/code.py")
        self.assertEqual(found("main.adoc", main), main)
        self.assertEqual(found(str(self.root).replace("\\", "/") + "/top.ad", main) if os.name != "nt" else "top.ad", "top.ad")
        # The document that includes it doesn't have to be there.
        self.assertEqual(found("../top.ad", "gone/other.txt"), "top.ad")
        for include, start in (("../../out.adoc", main), ("../out.adoc", ""), ("", ""), (".", ""), ("/etc/hosts", ""),
                               ("//x/top.ad", ""), ("https://example.com/a.adoc", main), (".git/config", ""),
                               ("p.png", ""), ("gone.adoc", main), ("top.ad", "p.png"), ("top.ad", "../x.adoc"),
                               ("Parts", ""), ("a\\b.adoc", "")):
            with self.subTest(include=include, start=start):
                self.assertTrue(self.file(version, include, start, 404)["error"])
        # Its timeline is found in those letters too, where the disk opens it by them.
        asked = "parts/o\u0308versikt.ASC"
        versions = self.post("list", {"files": [asked], "before": None})["versions"]
        self.assertEqual(len(versions), int((self.root / "BOOK/main.adoc").exists()))
        self.assertIn("UTF-8", self.file(version, "Parts/latin.txt", status=422)["error"])
        self.assertIn("UTF-8", self.file(version, "Parts/odd.csv", status=422)["error"])
        for query in ("", f"version={version}", "include=top.ad", f"version={version}&include=top.ad&x=1",
                      f"version={version}&include=top.ad&include=top.ad"):
            with self.subTest(query=query):
                self.refused(400, "GET", f"{API}/file?{query}")

    def test_many_requests_at_once(self):
        names = [f"n{number}.adoc" for number in range(30)]
        self.project("Busy", {"main.adoc": "".join(f"include::{name}[]\n" for name in names),
                              **{name: f"{name}\n" for name in names}})
        self.serve_with_pauses("main.adoc")
        self.start("Busy")
        version = self.post("list", {"files": None, "before": None})["versions"][0]["id"]
        self.write("main.adoc", "= Changed\n")
        save = lambda: self.post("save", {"note": "Two", "files": ["main.adoc"], "mark": None}, 201)
        # A version that is being saved takes nothing away from these.
        with self.during("commit-tree", save), ThreadPoolExecutor(12) as pool:
            files = pool.map(lambda name: self.file(version, name, "main.adoc")["source"], names)
            others = [pool.submit(self.post, *call) for call in 3 * [
                ("list", {"files": None, "before": None}), ("pictures", {"version": version, "files": names}),
                ("pictures", {"version": None, "files": names}), ("uses", {"files": names})]]
            looks = [pool.submit(self.status) for _ in range(9)]
            self.assertEqual(list(files), [f"{name}\n" for name in names])
            for other in (*others, *looks):
                other.result(timeout=15)

    def test_errors_use_the_apps_words(self):
        self.found("Words", {"m.adoc": "= M\n", "p.png": PICTURE, "old.txt": b"\xe9"})
        self.serve("m.adoc")
        first = self.git("rev-parse", "HEAD")
        errors = []

        def ask(status, method, path, payload=None):
            with self.subTest(path=path, payload=payload):
                message = self.refused(status, method, path, payload)
                self.assertIsNone(GIT_WORDS.search(message), message)
                self.assertTrue(message.strip())
                errors.append(message)

        def ask_all():
            ask(409, "POST", f"{API}/start", {"projectName": "P", **KIM})
            for id in ("HEAD", "0" * 40, first[:10]):
                ask(404, "POST", f"{API}/list", {"files": None, "before": id})
                ask(404, "POST", f"{API}/pictures", {"version": id, "files": ["m.adoc"]})
                ask(404, "GET", f"{API}/file?version={id}&include=m.adoc")
                ask(404, "GET", f"/_ade-version/{id}/p.png")
            ask(404, "GET", f"{API}/file?version={first}&include=gone.adoc")
            ask(422, "GET", f"{API}/file?version={first}&include=old.txt")
            ask(404, "POST", f"{API}/list", {"files": ["../x"], "before": None})

        ask_all()
        ask(409, "POST", f"{API}/save", {"note": "n", "files": [], "mark": None})
        ask(409, "POST", f"{API}/restore", {"version": first, "files": ["m.adoc"], "mark": None})
        self.post("use", KIM)
        ask_all()
        ask(400, "POST", f"{API}/save", {"note": "two\nlines", "files": [], "mark": None})
        ask(400, "POST", f"{API}/save", {"note": "x" * 201, "files": [], "mark": None})
        ask(409, "POST", f"{API}/save", {"note": "n", "files": ["m.adoc"], "mark": None})
        ask(400, "POST", f"{API}/use", {"name": "Kim\nBerg", "email": ""})
        ask(409, "POST", f"{API}/restore", {"version": first, "files": ["m.adoc"], "mark": None})
        ask(400, "POST", f"{API}/restore", {"version": first, "files": ["gone.adoc"], "mark": None})
        ask(404, "POST", f"{API}/restore", {"version": "0" * 40, "files": ["m.adoc"], "mark": None})
        self.write("m.adoc", "= M2\n")
        (self.root / ".git/index.lock").touch()
        ask(409, "POST", f"{API}/save", {"note": "n", "files": ["m.adoc"], "mark": None})
        (self.root / ".git/index.lock").unlink()
        self.git("switch", "-q", "-c", "other")
        ask(409, "POST", f"{API}/return", {})
        ask(409, "POST", f"{API}/save", {"note": "n", "files": ["m.adoc"], "mark": None})
        # What only another program would send.
        for name, payload in (("save", {}), ("save", {"note": 1, "files": [], "mark": None}), ("save", {"note": "n", "files": None, "mark": None}),
                              ("save", {"note": "n", "files": [1], "mark": None}),
                              ("save", {"note": "n", "files": []}), ("save", {"note": "n", "files": [], "mark": 1}),
                              ("save", {"note": "n", "files": [], "mark": "m" * 101}),
                              ("made", {}), ("made", {"mark": None}), ("save", {"note": "n", "files": [], "mark": None, "x": 1}),
                              ("start", KIM), ("use", {"name": None, "email": ""}), ("return", {"x": 1}),
                              ("return", []), ("list", {}), ("list", {"files": "m.adoc", "before": None}),
                              ("pictures", {"version": 1, "files": []}), ("uses", {"files": None}), ("uses", b"{"), ("titles", {"files": None}),
                              ("restore", {"version": "0" * 40, "files": []})):
            ask(400, "POST", f"{API}/{name}", payload)
        ask(413, "POST", f"{API}/uses", {"files": ["a"] * 50_001})
        for method, path in (("GET", f"{API}/start"), ("GET", f"{API}/other"), ("POST", API), ("PUT", f"{API}/save"),
                             ("DELETE", API), ("POST", f"{API}/file"), ("POST", f"{API}/save/x"), ("GET", f"{API}x")):
            ask(404, method, path, {} if method in ("POST", "PUT") else None)
        self.assertGreater(len(set(errors)), 15)

    def test_requests_are_limited_and_must_be_json(self):
        self.project("Limits", {"m.adoc": "= M\n"})
        self.serve("m.adoc")
        response = self.request("POST", f"{API}/uses", b"{}", {"Content-Length": str((16 << 20) + 1)})
        self.assertEqual(response.status, 413)
        # A form on another page can't send JSON.
        body = json.dumps({"projectName": "P", **KIM}).encode()
        self.assertEqual(self.request("POST", f"{API}/start", body, {"Content-Type": "text/plain"}).status, 415)
        for headers in ({"Origin": "https://example.invalid"}, {"Host": "example.invalid"}, {"Sec-Fetch-Site": "cross-site"}):
            for method, path in (("GET", API), ("POST", f"{API}/start"), ("GET", "/_ade-version/x/p.png")):
                with self.subTest(headers=headers, path=path):
                    payload = body if method == "POST" else None
                    self.assertEqual(self.request(method, path, payload, headers).status, 403)
        self.assertFalse((self.root / ".git").exists())


@unittest.skipUnless(shutil.which("git"), "needs Git on PATH")
class DesktopSession(Project):
    """The desktop app's session has a cookie, and a settings file for the name."""

    def launch(self, document, *args):
        runtime = self.directory / "Editor runtime"
        for folder in ("web", "ruby/bin", "gems/bin"):
            (runtime / folder).mkdir(parents=True, exist_ok=True)
        (runtime / "web/index.html").write_bytes(b"<head></head>")
        # Startup needs a discoverable publisher, but never runs it.
        ruby = runtime / "ruby/bin" / ("ruby.exe" if os.name == "nt" else "ruby")
        ruby.touch(mode=0o700)
        (runtime / "gems/bin/asciidoctor-pdf").touch()
        path = str(ruby.parent) + os.pathsep + os.environ["PATH"]
        child = subprocess.Popen([CHECK, self.root, self.root / document, *args], cwd=runtime, stdin=subprocess.PIPE,
                                 stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                 env={**os.environ, **self.environment, "PATH": path})

        def stop():
            with child:
                child.stdin.close()
                child.wait(timeout=10)

        self.addCleanup(stop)
        url = urlsplit(child.stdout.readline().decode().strip())
        self.port, self.headers = url.port, {}
        cookie = self.request("GET", url.path).headers["Set-Cookie"]
        self.headers = {"Cookie": cookie.partition(";")[0], "Origin": f"http://{url.netloc}"}

    def test_the_session_and_the_settings_file(self):
        listed = {"id": "p1", "name": "Other", "source": {"kind": "folder", "path": "/elsewhere"},
                  "lastOpened": "2026-12-01T00:00:00Z", "document": "index.adoc", "trusted": True}
        settings = self.directory / "settings.json"
        settings.write_text(json.dumps({"version": 1, "language": "sv", "appearance": "dark", "projects": [listed]}),
                            encoding="utf-8")
        saved = lambda: json.loads(settings.read_text(encoding="utf-8"))
        self.project("Desk", {"manual/m.asc": "= M\n", "p.png": PICTURE})
        self.launch("manual/m.asc", "--settings", settings)
        session = self.headers
        for headers in ({}, {**session, "Cookie": session["Cookie"] + "x"}):
            self.headers = headers
            for method, path in (("GET", API), ("GET", f"{API}/file?version=1&include=a"), ("GET", "/_ade-version/1/p.png"),
                                 *(("POST", f"{API}/{name}") for name in (
                                     "start", "use", "return", "save", "list", "pictures", "uses", "titles", "restore"))):
                with self.subTest(path=path):
                    self.refused(403, method, path, {} if method == "POST" else None)
        self.headers = session
        self.assertFalse((self.root / ".git").exists())
        # A start that fails keeps nothing.
        self.refused(400, "POST", f"{API}/start", {"projectName": " ", **KIM})
        self.assertNotIn("writer", saved())
        self.assertEqual(self.start("Desk")["writer"], KIM)
        self.assertEqual((saved()["writer"], saved()["projects"], saved()["language"]), (KIM, [listed], "sv"))
        self.assertNotIn("Kim", (self.root / DOT_FILE).read_text(encoding="utf-8"))
        self.assertNotIn("writer", self.call("GET", "/api/settings"))
        # Changing something else keeps the name.
        self.call("PUT", "/api/settings", {"appearance": "light"})
        self.assertEqual(saved()["writer"], KIM)

        # The next session knows it.
        self.launch("manual/m.asc", "--settings", settings)
        self.assertEqual(self.status()["writer"], KIM)
        self.write("manual/m.asc", "= M2\n")
        self.post("save", {"note": "Two", "files": ["manual/m.asc"], "mark": None}, 201)
        # A name that no version can carry counts as none.
        settings.write_text(json.dumps({"version": 1, "writer": {"name": "<>"}}), encoding="utf-8")
        self.assertIsNone(self.status()["writer"])
        # A settings file that can't be read stays as it is, and the name is
        # known until the app closes.
        settings.write_bytes(b"{not json")
        self.assertEqual(self.post("use", KIM)["writer"], KIM)
        self.assertEqual(self.status()["writer"], KIM)
        self.assertEqual(settings.read_bytes(), b"{not json")


if __name__ == "__main__":
    unittest.main()
