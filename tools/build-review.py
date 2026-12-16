#!/usr/bin/env python3
"""Build a standalone HTML review or a portable Windows project editor."""

import argparse
import base64
import gzip
import hashlib
import json
from html import escape
from html.parser import HTMLParser
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target" / "review"
TEMPLATE = ROOT / "tools" / "review"
NOTICES = ("ASCIIDOCTOR-PDF-LICENSE.txt", "FONT-AWESOME-LICENSE.txt", "FOUNDATION-ICONS-LICENSE.txt",
           "OFL-1.1.txt", "PAYMENTFONT-MIT-LICENSE.txt")


class Manifest(HTMLParser):
    """Select exactly the files linked by this index, even in a reused dist."""

    def __init__(self):
        super().__init__()
        self.assets = {}

    def handle_starttag(self, tag, attrs):
        if tag != "link":
            return
        attrs = dict(attrs)
        match = re.fullmatch(r"/?asciidoc-editor-[a-f0-9]+(\.js|_bg\.wasm)", attrs.get("href", ""))
        if match:
            kind = match[1]
            if kind in self.assets:
                raise ValueError(f"Duplicate editor asset {kind}")
            self.assets[kind] = (match[0].lstrip("/"), attrs.get("integrity"))


def b64(data):
    return base64.b64encode(data).decode("ascii")


def editor_files(dist):
    manifest = Manifest()
    index = dist / "index.html"
    if index.is_symlink():
        raise ValueError("Unexpected linked editor index")
    html = index.read_bytes()
    manifest.feed(html.decode("utf-8"))
    if ".js" in manifest.assets and "_bg.wasm" in manifest.assets:
        module = manifest.assets[".js"][0]
        if manifest.assets["_bg.wasm"][0] != module[:-3] + "_bg.wasm":
            raise ValueError("Mismatched Trunk build hashes")

    def asset(kind):
        if kind not in manifest.assets:
            raise ValueError(f"Trunk index is missing {kind}")
        name, integrity = manifest.assets[kind]
        path = dist / name
        if path.is_symlink():
            raise ValueError(f"Unexpected linked asset {name}")
        data = path.read_bytes()
        if integrity != "sha384-" + b64(hashlib.sha384(data).digest()):
            raise ValueError(f"Integrity check failed for {name}")
        if kind == "_bg.wasm" and b"data-asciidoc-review" not in data:
            raise ValueError("This editor predates the offline review. Rebuild the editor.")
        return name, data

    return html, asset(".js"), asset("_bg.wasm")


def package(dist):
    _, (_, js), (_, wasm) = editor_files(dist)

    def packed(data):
        return b64(gzip.compress(data, compresslevel=6, mtime=0))

    # Only the app, its reviewed startup code and notices go to the recipient.
    # Never bundle an entire project root, dist directory or user's draft.
    notices = [ROOT / "LICENSE"]
    for name in NOTICES:
        path, = (ROOT / "assets").glob("*/" + name)
        notices.append(path)
    licenses = "\n\n".join(f"{p.name}\n{p.read_text(encoding='utf-8')}" for p in notices)
    script = (TEMPLATE / "boot.js").read_text(encoding="utf-8")
    page = (TEMPLATE / "index.html").read_text(encoding="utf-8")
    page = page.replace("@HASH@", b64(hashlib.sha256(script.encode()).digest()))
    page = page.replace("@BOOT@", script).replace("@LICENSES@", escape(licenses))
    page = page.replace("@BINDINGS@", packed(js)).replace("@ENGINE@", packed(wasm))
    return page.encode("utf-8")


def build_windows(env):
    target = ROOT / "src-tauri" / "target"
    command = ["cargo", "build", "--locked", "--release", "--jobs", "1", "--manifest-path",
               "src-tauri/Cargo.toml", "--target-dir", str(target)]
    binary = "asciidoc-editor-review.exe"
    if sys.platform == "win32":
        triple = "x86_64-pc-windows-msvc"
        subprocess.run([*command, "--target", triple], cwd=ROOT, env=env, check=True)
        return {"AsciiDoc Editor.exe": target / triple / "release" / binary}

    # On a Mac or Linux host, the GNU target loads WebView2Loader.dll
    # dynamically. Keep the loader from the same locked build beside the EXE.
    triple = "x86_64-pc-windows-gnullvm"
    env.update(CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER="x86_64-w64-mingw32-clang",
               CARGO_PROFILE_RELEASE_OPT_LEVEL="1", CARGO_PROFILE_RELEASE_CODEGEN_UNITS="1")
    command = ["nice", "-n", "15", *command, "--target", triple]
    if sys.platform == "darwin":
        command = ["taskpolicy", "-c", "utility", *command]
    # Share the low-resource web build's lock while compiling the native host.
    import fcntl
    with (ROOT / "target" / "quiet-build.lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            sys.exit("Another quiet build is already running. No job was queued.")
        subprocess.run(command, cwd=ROOT, env=env, check=True, pass_fds=(lock.fileno(),))
    release = target / triple / "release"
    return {"AsciiDoc Editor.exe": release / binary,
            "WebView2Loader.dll": release / "WebView2Loader.dll"}


SERVICE = ("pdf-preview.py", "desktop_project.py", "writer_templates.py",
           "legacy-title-conversion.rb", "pdf-theme-catalog.rb", "render-equation.rb")
TABLES = ("graphviz-shapes.tsv", "graphviz-node-styles.tsv", "graphviz-arrow-shapes.tsv")
DOCUMENTS = {".asc", ".adoc", ".asciidoc", ".ad", ".txt"}
PUBLISHING_FILES = DOCUMENTS | {
    ".png", ".jpeg", ".jpg", ".gif", ".svg", ".webp", ".pdf", ".tif", ".tiff",
    ".ttf", ".otf", ".woff", ".woff2", ".yml", ".yaml", ".csv", ".tsv",
}


def linked(path):
    return path.is_symlink() or (hasattr(path, "is_junction") and path.is_junction())


def snapshot(root, document, themes):
    """Only copy publishing inputs from an explicitly selected project."""
    root = root.resolve(strict=True)
    if (not root.is_dir() or not root.name or root.name.startswith(".")
            or root.name.casefold() in {"runtime", "asciidoc editor.exe", "webview2loader.dll", "license"}
            or ROOT.is_relative_to(root)):
        raise ValueError("Choose a separate project directory containing the manuals.")
    if not document or document.is_absolute() or document.suffix.lower() not in DOCUMENTS:
        raise ValueError("Provide a project-relative AsciiDoc document.")
    paths = {}
    seen = set()
    for folder, dirs, names in os.walk(root):
        folder = Path(folder)
        dirs[:] = [d for d in dirs if not d.startswith(".") and not linked(folder / d)]
        for name in names:
            path = folder / name
            if (name.startswith(".") or path.suffix.lower() not in PUBLISHING_FILES
                    or linked(path) or not path.is_file()):
                continue
            key = path.relative_to(root).as_posix()
            if key.casefold() in seen:
                raise ValueError(f"Ambiguous Windows path: {key}")
            seen.add(key.casefold())
            paths[key] = path
    if document.as_posix() not in paths:
        raise ValueError("The opening manual must be included in the project snapshot.")
    if not themes:
        themes = [Path(name) for name in ("_themes", "themes") if (root / name).is_dir()]
    for theme in themes:
        if (theme.is_absolute() or ".." in theme.parts or
                not any(p.is_relative_to(root / theme) and p.suffix.lower() in {".yml", ".yaml"}
                        for p in paths.values())):
            raise ValueError(f"Expected a relative publishing theme folder: {theme}")
    config = dict(root=root.name, document=document.as_posix(), themes=[t.as_posix() for t in themes])
    return config, {root.name + "/" + key: path for key, path in paths.items()}


def project_zip(dist, native, project=None):
    html, js, wasm = editor_files(dist)
    if b"data-asciidoc-desktop" not in html or b"composeOnOpen" not in wasm[1]:
        raise ValueError("Rebuild the project-enabled editor before packaging.")
    files = {**native, "LICENSE": ROOT / "LICENSE"}
    for name in SERVICE:
        files["runtime/tools/" + name] = ROOT / "tools" / name
    for name in TABLES:
        files["runtime/assets/" + name] = ROOT / "assets" / name
    for name in NOTICES:
        files["runtime/web/" + name] = dist / name
    runtime = ROOT / "target/windows-runtime"
    for directory in ("python", "ruby", "gems"):
        for path in (runtime / directory).rglob("*"):
            if linked(path):
                raise ValueError(f"Unexpected link in the publishing runtime: {path}")
            if path.is_file():
                files["runtime/" + path.relative_to(runtime).as_posix()] = path
    for name in ("python/python.exe", "ruby/bin/ruby.exe", "gems/bin/asciidoctor-pdf"):
        if "runtime/" + name not in files:
            raise ValueError(f"Missing desktop runtime file: {name}")
    if project:
        files.update(project[1])
    archive = OUT / "AsciiDoc Editor Windows x64.zip"
    with TemporaryDirectory(dir=OUT) as work:
        staged = Path(work) / archive.name
        with ZipFile(staged, "w", compression=ZIP_DEFLATED, compresslevel=1) as out:
            for name, data in (("index.html", html), js, wasm):
                out.writestr("runtime/web/" + name, data)
            if project:
                out.writestr("runtime/project.json", json.dumps(project[0]))
            for name, path in sorted(files.items()):
                stored = path.suffix.lower() in {".png", ".jpeg", ".jpg", ".zip"}
                out.write(path, name, compress_type=ZIP_STORED if stored else ZIP_DEFLATED)
        staged.replace(archive)
    print(f"Windows review: {archive} ({archive.stat().st_size:,} bytes)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--windows", action="store_true", help="also build the Windows x64 Tauri app")
    parser.add_argument("--from-dist", type=Path, help="reuse an existing Trunk build instead of rebuilding")
    parser.add_argument("--project-root", type=Path, help="include a writable copy of this project's publishing files")
    parser.add_argument("--document", type=Path, help="initial manual relative to the project root")
    parser.add_argument("--template-directory", type=Path, action="append", default=[],
                        help="theme folder relative to the project root (repeatable)")
    args = parser.parse_args()
    if (args.project_root or args.document or args.template_directory) and not (
            args.windows and args.project_root and args.document):
        parser.error("A project copy requires --windows, --project-root and --document.")
    project = snapshot(args.project_root, args.document, args.template_directory) if args.project_root else None
    env = dict(os.environ, CARGO_BUILD_JOBS="1", RUST_TEST_THREADS="1",
               RAYON_NUM_THREADS="1", TOKIO_WORKER_THREADS="1")
    if args.windows and sys.platform != "win32":
        local_tools = ROOT / "target" / "local-tools" / "llvm-mingw" / "bin"
        if local_tools.is_dir():
            env["PATH"] = str(local_tools) + os.pathsep + env["PATH"]
        if not shutil.which("x86_64-w64-mingw32-clang", path=env["PATH"]):
            parser.error("Add LLVM-MinGW's bin directory to PATH or use the Windows writer review workflow.")
    dist = args.from_dist or ROOT / "target" / "preview"
    if not args.from_dist:
        if sys.platform == "win32":
            env.update(CARGO_PROFILE_DEV_DEBUG="0", CARGO_PROFILE_DEV_STRIP="symbols", NO_COLOR="true")
            command = ["trunk", "build", "--locked", "--dist", str(dist)]
        else:
            command = [sys.executable, "tools/quiet-build.py", "build"]
        subprocess.run(command, cwd=ROOT, env=env, check=True)

    page = package(dist)
    OUT.mkdir(parents=True, exist_ok=True)
    portable = OUT / "AsciiDoc Editor.html"
    portable.write_bytes(page)
    print(f"Offline review: {portable} ({len(page):,} bytes)", flush=True)
    if args.windows:
        subprocess.run([sys.executable, "tools/windows-runtime.py"], cwd=ROOT, env=env, check=True)
        project_zip(dist, build_windows(env), project)


if __name__ == "__main__":
    main()
