"""Launch the compiled Rust CLI against disposable HTTP test fixtures."""

from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import subprocess
from urllib.parse import urlsplit


ROOT = Path(__file__).resolve().parents[1]
BINARY = os.environ.get("EDITOR_PROJECT_SERVICE", ROOT / "service/target/debug" /
                        ("asciidoc-project.exe" if os.name == "nt" else "asciidoc-project"))
TEMPLATE_PATH = "/api/writer-template"
API_PATH = "/api/pdf-preview"
DIAGRAM_PATH = "/api/diagram-preview"
MATH_PATH = "/api/math-preview"
LEGACY_TITLE_PATH = "/api/legacy-title"
PROJECT_FILE_PATH = "/api/project-file"


def project_revision(source):
    return hashlib.sha256(source).hexdigest()


@dataclass
class Profile:
    root: Path
    document: Path
    executable: str | None = None
    theme: str | None = None
    themes_dir: str | None = None
    fonts_dir: str | None = None
    attributes: tuple = ()
    libraries: tuple = ()
    edit_project_files: bool = True
    templates: Path | None = None
    directory: Path | None = None
    writer_directory: Path | None = None
    working_directory: Path | None = None

    @property
    def relative_document(self):
        return self.document.relative_to(self.root).as_posix()

    @property
    def profile_id(self):
        # Old profiles must still identify the same saved drafts.
        data = [str(self.root), self.relative_document, self.theme, self.themes_dir,
                self.fonts_dir, "unsafe", self.attributes, self.executable,
                str((self.working_directory or self.root) if self.executable else None)]
        if self.libraries:
            data.append(self.libraries)
        return project_revision(json.dumps(data).encode())

    def args(self, dist):
        args = ["--project-root", self.root, "--document", self.relative_document,
                "--port", "0", "--dist", dist]
        if not self.edit_project_files:
            args.append("--read-only")
        if not self.executable:
            return [*args, "--no-pdf"]
        for flag, value in (("--asciidoctor-pdf", self.executable), ("--theme", self.theme),
                            ("--themes-dir", self.themes_dir), ("--fonts-dir", self.fonts_dir),
                            ("--templates", self.templates), ("--template-directory", self.directory),
                            ("--working-directory", self.working_directory),
                            ("--writer-templates", self.writer_directory)):
            if value:
                args.extend([flag, value])
        for lib in self.libraries:
            args.extend(["--require", lib])
        for attr in self.attributes:
            args.extend(["--attribute", attr])
        return args


def start(test, args, **env):
    child = subprocess.Popen([BINARY, *args], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                             env={**os.environ, **env})

    def stop():
        with child:
            if child.poll() is None:
                child.terminate()
            child.wait(timeout=5)

    test.addCleanup(stop)
    line = child.stdout.readline().decode().strip()
    if not line.startswith("Project editor at "):
        raise ValueError(child.stderr.read().decode())
    return urlsplit(line.split()[-1]).port
