"""Verify a trusted local Flush Frame review ZIP, editing only a disposable extraction."""

import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZipFile


ROOT = Path(__file__).resolve().parents[2]
ARCHIVE = ROOT / "target/review/AsciiDoc Editor Windows x64.zip"


def main():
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
