"""Check a built desktop package: its files, its Ruby, a real PDF and its Git.

    python3 tests/check_package.py project FOLDER
        Create a small project to check with.
    python3 tests/check_package.py runtime RUNTIME [PROJECT]
        Open PROJECT with the package's `runtime` folder, or the project that
        the package includes, create a PDF, and keep versions of the project.
        PROJECT itself stays as it is. A project in the package gets a history.

Build the check program first:
    cargo build --manifest-path service/Cargo.toml --locked --examples
"""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.error import HTTPError
from urllib.request import HTTPCookieProcessor, Request, build_opener


ROOT = Path(__file__).resolve().parents[1]
CHECK = ROOT / "service/target/debug/examples" / ("desktop_check.exe" if os.name == "nt" else "desktop_check")
DOCUMENT = "guides/field-guide.adoc"
PART = "shared/setup.adoc"
PICTURE = "pictures/meter.png"
# With all line endings, and a byte that no text has.
PNG = b"\x89PNG\r\n\x1a\n\0one\r\n"

# Deliberately not the layout of any real project. Nothing may depend on
# folder names such as Documents, topics, _media or _themes.
FILES = {
    DOCUMENT: """= Field guide
:doctype: book
:toc:
:product: Sample meter
:pdf-themesdir: ../pdf-themes
:pdf-theme: field-theme.yml

include::../shared/setup.adoc[]
""",
    PART: """== Setup

Inspect the label on the {product}.

image::../pictures/label.svg[Meter label]
""",
    "pictures/label.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="72" height="48">
  <rect width="72" height="48" fill="#08786a"/>
</svg>
""",
    PICTURE: PNG,
    "pdf-themes/field-theme.yml": "extends: default\nbase:\n  font-size: 11\n",
    # A package never includes this file. A project outside a package uses it.
    ".asciidoc-editor.json": json.dumps(
        {"version": 1, "document": DOCUMENT, "templates": ["pdf-themes"]}),
}


def create(folder):
    for name, content in FILES.items():
        file = folder / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(content if isinstance(content, bytes) else content.encode())


def check_versions(ask, folder):
    """Replaces a picture that Git LFS keeps, and looks at the old one. This is
    the only check that always has Git LFS."""
    # Files with such a name aren't included in a package.
    (folder / ".gitattributes").write_bytes(b"*.png filter=lfs diff=lfs merge=lfs -text\n")

    def versions(name, data):
        return json.loads(ask("api/versions/" + name, data))

    text = (folder / PART).read_bytes()
    assert b"\r" not in text
    started = versions("start", {"projectName": "Sample", "name": "Åsa Öberg", "email": "asa@example.com"})
    assert started["availability"] == {"state": "on"} and not started["changes"], started
    first, = versions("list", {"files": None, "before": None})["versions"]
    (folder / PICTURE).write_bytes(PNG + b"two")
    (folder / PART).write_bytes(text + b"\nMore.\n")
    versions("save", {"note": "New picture", "files": [PICTURE, PART], "mark": None})
    status = json.loads(ask("api/versions"))
    assert not status["changes"], status
    assert ask(f"_ade-version/{first['id']}/{PICTURE}") == PNG
    kept = [file for file in (folder / ".git/lfs/objects").rglob("*") if file.is_file()]
    assert len(kept) == 2, kept
    versions("restore", {"version": first["id"], "files": [PICTURE, PART], "mark": None})
    assert (folder / PICTURE).read_bytes() == PNG
    # Git for Windows would by itself write other line endings.
    assert (folder / PART).read_bytes() == text


def check(runtime, project):
    with TemporaryDirectory(ignore_cleanup_errors=os.name == "nt") as temporary:
        temporary = Path(temporary).resolve()
        home = temporary / "home"
        home.mkdir()
        if project:
            project = shutil.copytree(project, temporary / "Prov på mätare",
                                      ignore=shutil.ignore_patterns(".git"))
        check_project(runtime, project, home)


def check_project(runtime, project, home):
    command = [CHECK]
    if project:
        command += [project, project / DOCUMENT]
        folder = project
    else:
        included = json.loads((runtime / "project.json").read_text(encoding="utf-8"))
        folder = runtime.parent / included["root"]
    # The package must bring its own tools: Finder and Explorer start an app
    # without the PATH of a terminal.
    environment = {key: value for key, value in os.environ.items() if not key.startswith(("GEM_", "RUBY"))}
    environment["PATH"] = os.environ["SystemRoot"] + r"\System32" if os.name == "nt" else "/usr/bin:/bin"
    # The settings of the person who runs the check stay out of it.
    environment |= {"HOME": str(home), "USERPROFILE": str(home), "XDG_CONFIG_HOME": str(home / "config")}
    with subprocess.Popen(command, cwd=runtime, env=environment,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as service:
        client = build_opener(HTTPCookieProcessor())
        url = service.stdout.readline().decode().strip()
        assert url.startswith("http://127.0.0.1:"), "The project service failed to start."
        with client.open(url, timeout=30) as start:
            base = start.url

        def ask(path, data=None):
            body = json.dumps(data).encode() if data is not None else None
            request = Request(base + path, body, {"Content-Type": "application/json"} if body else {})
            try:
                with client.open(request, timeout=60) as response:
                    return response.read()
            except HTTPError as error:
                raise AssertionError(f"{path}: {error.code} {error.read().decode()}") from None

        data = json.loads(ask("api/project"))
        assert data["document"] == DOCUMENT
        assert data["projectEditing"] and data["composeOnOpen"] and data["pdfPreview"]
        theme, = data["templates"]
        assert theme["theme"] == "field-theme.yml" and not theme.get("diagnostic"), theme
        with client.open(base + f"api/project?from={DOCUMENT}&include=../shared/setup.adoc") as response:
            assert "image::../pictures/label.svg" in json.load(response)["source"]
        with client.open(base + "_ade-project/pictures/label.svg") as response:
            assert b"<svg" in response.read()
        body = json.dumps({"source": data["source"]}).encode()
        request = Request(base + "api/pdf-preview", body, {"Content-Type": "application/json"})
        with client.open(request, timeout=60) as response:
            assert response.read().startswith(b"%PDF-")
            diagnostics = response.headers.get("X-AsciiDoc-Publishing-Diagnostics")
            assert not diagnostics, diagnostics
        check_versions(ask, folder)
    assert service.returncode == 0
    print("The package opened the project, created a PDF and kept versions of a picture.")


if __name__ == "__main__":
    action, *paths = sys.argv[1:]
    paths = [Path(path).resolve() for path in paths]
    if action == "project":
        create(*paths)
    elif action == "runtime":
        check(paths[0], paths[1] if len(paths) > 1 else None)
    else:
        sys.exit(__doc__)
