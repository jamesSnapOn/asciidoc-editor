"""Translate a trusted desktop folder selection into the local publisher's CLI."""

import json
import os
from pathlib import Path
import shutil


def arguments(runtime, selection):
    runtime = runtime.resolve()
    if selection:
        if len(selection) != 2:
            raise ValueError("Select the project folder and a manual inside it.")
        root = Path(selection[0]).resolve(strict=True)
        document = Path(selection[1]).resolve(strict=True).relative_to(root)
        themes = [item for item in (root / "_themes", root / "themes", root / document.parent / "themes")
                  if item.is_dir()]
    else:
        config = json.loads((runtime / "project.json").read_text(encoding="utf-8"))
        root = (runtime.parent / config["root"]).resolve(strict=True)
        root.relative_to(runtime.parent)
        document = Path(config["document"])
        themes = [root / path for path in config["themes"]]

    work = (root / document).parent.resolve(strict=True)
    work.relative_to(root)
    ruby = runtime / "ruby/bin/ruby.exe" if os.name == "nt" else shutil.which("ruby")
    if not ruby or not Path(ruby).is_file():
        raise ValueError("Missing publishing runtime. Extract the complete editor folder.")
    for name in ("RUBYOPT", "RUBYLIB", "RUBYGEMS_GEMDEPS", "BUNDLE_GEMFILE"):
        os.environ.pop(name, None)
    os.environ.update(GEM_HOME=str(runtime / "gems"), GEM_PATH=str(runtime / "gems"),
                      PATH=str(Path(ruby).parent) + os.pathsep + os.environ.get("PATH", ""))
    args = [
        "--desktop", "--port", "0", "--dist", str(runtime / "web"),
        "--project-root", str(root), "--document", document.as_posix(),
        "--working-directory", str(work), "--edit-project-files",
        "--ruby", str(ruby), "--asciidoctor-pdf", str(runtime / "gems/bin/asciidoctor-pdf"),
    ]
    for directory in dict.fromkeys(themes):
        resolved = directory.resolve(strict=True)
        resolved.relative_to(root)
        args.extend(("--template-directory", str(resolved)))
    if themes:
        # Keep template copies outside the original publishing theme folder.
        # Create this hidden directory only when the writer saves a new copy.
        args.extend(("--writer-templates", str(root / ".editor-templates")))
    return args
