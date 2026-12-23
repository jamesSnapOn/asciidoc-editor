"""Check a built desktop package: its files, its Ruby and a real PDF.

    python3 tests/check_package.py project FOLDER
        Create a small project to check with.
    python3 tests/check_package.py runtime RUNTIME [PROJECT]
        Open PROJECT with the package's `runtime` folder, or the project that
        the package includes, and create a PDF.

Build the check program first:
    cargo build --manifest-path service/Cargo.toml --locked --examples
"""

import json
import os
from pathlib import Path
import subprocess
import sys
from urllib.request import HTTPCookieProcessor, Request, build_opener


ROOT = Path(__file__).resolve().parents[1]
CHECK = ROOT / "service/target/debug/examples" / ("desktop_check.exe" if os.name == "nt" else "desktop_check")
DOCUMENT = "guides/field-guide.adoc"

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
    "shared/setup.adoc": """== Setup

Inspect the label on the {product}.

image::../pictures/label.svg[Meter label]
""",
    "pictures/label.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="72" height="48">
  <rect width="72" height="48" fill="#08786a"/>
</svg>
""",
    "pdf-themes/field-theme.yml": "extends: default\nbase:\n  font-size: 11\n",
    # A package never includes this file. A project outside a package uses it.
    ".asciidoc-editor.json": json.dumps(
        {"version": 1, "document": DOCUMENT, "templates": ["pdf-themes"]}),
}


def create(folder):
    for name, text in FILES.items():
        file = folder / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, encoding="utf-8", newline="\n")


def check(runtime, project):
    command = [CHECK]
    if project:
        command += [project, project / DOCUMENT]
    # The package must bring its own tools: Finder and Explorer start an app
    # without the PATH of a terminal.
    environment = {key: value for key, value in os.environ.items() if not key.startswith(("GEM_", "RUBY"))}
    environment["PATH"] = os.environ["SystemRoot"] + r"\System32" if os.name == "nt" else "/usr/bin:/bin"
    with subprocess.Popen(command, cwd=runtime, env=environment,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as service:
        client = build_opener(HTTPCookieProcessor())
        url = service.stdout.readline().decode().strip()
        assert url.startswith("http://127.0.0.1:"), "The project service failed to start."
        with client.open(url, timeout=30) as start:
            base = start.url
        with client.open(base + "api/project") as response:
            data = json.load(response)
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
    assert service.returncode == 0
    print("The package opened the project and created a PDF.")


if __name__ == "__main__":
    action, *paths = sys.argv[1:]
    paths = [Path(path).resolve() for path in paths]
    if action == "project":
        create(*paths)
    elif action == "runtime":
        check(paths[0], paths[1] if len(paths) > 1 else None)
    else:
        sys.exit(__doc__)
