"""Maintainers-only check of a Windows ZIP built with the private sample project.

The checks depend on that project's exact documents and text, so the script
skips when the ZIP is missing or was built with any other project. It edits
only a disposable extraction.
"""

import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZipFile


ROOT = Path(__file__).resolve().parents[2]
ARCHIVE = ROOT / "target/review/AsciiDoc Editor Windows x64.zip"
SAMPLE_DOCUMENT = "Documents/TEAA0547Y56A1_IM_Flush_Frame_en-GB.asc"


def skip(reason):
    print(f"Skipped: {reason}")
    raise SystemExit(0)


def main():
    if not ARCHIVE.is_file():
        skip(f"{ARCHIVE.relative_to(ROOT)} does not exist. Build it with the private sample project first.")
    with ZipFile(ARCHIVE) as archive:
        if "runtime/project.json" not in archive.namelist():
            skip("the ZIP has no included project.")
        if json.loads(archive.read("runtime/project.json")).get("document") != SAMPLE_DOCUMENT:
            skip("the ZIP was built with a different project. This check only works with the private sample.")
    with TemporaryDirectory(prefix="TW review ") as folder:
        with ZipFile(ARCHIVE) as archive:
            names = archive.namelist()
            assert len({name.casefold() for name in names}) == len(names)
            assert not any(n.lower().endswith((".ai", ".lnk")) or "/.git/" in n for n in names)
            assert not any(n.startswith("runtime/python/") for n in names)
            archive.extractall(folder)
        runtime = Path(folder) / "runtime"
        config = json.loads((runtime / "project.json").read_text(encoding="utf-8"))
        project = Path(folder) / config["root"]
        assert project.resolve().parent == Path(folder).resolve()
        topic = project / "topics/Abbreviations.adoc"
        original = topic.read_bytes()
        manual = project / config["document"]
        publication = manual.read_bytes()
        command = [ROOT / "service/target/debug/examples" / ("desktop_check.exe" if os.name == "nt" else "desktop_check")]
        manuals = sorted(path.name for path in manual.parent.glob("*.asc"))
        with subprocess.Popen(command, cwd=runtime, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as service:
            url = service.stdout.readline().decode().strip()
            assert url.startswith("http://127.0.0.1:") and "/_start/" in url
            result = subprocess.run(
                ["node", "tests/compatibility/desktop-project-review.mjs"], cwd=ROOT, timeout=720,
                env=dict(os.environ, DISPOSABLE_DESKTOP_SESSION=url, REVIEW_MANUALS=json.dumps(manuals)),
            )
        assert service.returncode == 0
        result.check_returncode()
        assert publication == manual.read_bytes()
        assert topic.read_bytes() == original.replace(b"abbreviations may occur.",
                                                      b"abbreviations may occur. Review confirmed.", 1)
        print("Verified the exact nested topic edit and unchanged parent manual in the extracted ZIP.")


if __name__ == "__main__":
    main()
