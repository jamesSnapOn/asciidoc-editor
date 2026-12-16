#!/usr/bin/env python3
"""Stage the pinned Windows x64 publisher in target/windows-runtime.

Run with Python 3.10+ and bsdtar or 7-Zip. Cross builds need Ruby with
RubyGems on the build host. Windows builds use the extracted Ruby itself.
"""

import hashlib
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from urllib.request import urlopen
from zipfile import ZipFile

TARGET = Path(__file__).resolve().parents[1] / "target"
CACHE = TARGET / "runtime-cache"
OUT = TARGET / "windows-runtime"

# Official embedded and portable distributions. Check digests against
# https://www.python.org/downloads/release/python-31411/ and
# https://rubyinstaller.org/downloads/ when updating.
PYTHON = (
    "https://www.python.org/ftp/python/3.14.11/python-3.14.11-embed-amd64.zip",
    "52b9775fe08eb7344068fb2ea161482cd78fdccbbe921603271cd60aaaec5964",
)
RUBY = (
    "https://github.com/oneclick/rubyinstaller2/releases/download/"
    "RubyInstaller-3.3.14-1/rubyinstaller-3.3.14-1-x64.7z",
    "03b6ed68fba9e632f0f6e93af99c1bc55315e1bfad0296a105268296cbcdb8ba",
)
# Complete pure Ruby dependency set from the reference PDF publisher.
# Check against https://rubygems.org/api/v2/rubygems/{name}/versions/{version}.json.
GEMS = {
    "Ascii85-2.0.2": "b3e3101d74a0af28e4bdad58778758c7418112917d11db0a79e89af1e8f336e1",
    "addressable-2.10.0": "5e13b9c001adf01dd65ad6e0d2a91d2bc07885c0ff2b83f48cbcd95e08d9de62",
    "afm-0.2.2": "c83e698e759ab0063331ff84ca39c4673b03318f4ddcbe8e90177dd01e4c721a",
    "asciidoctor-2.0.26": "16e3accf1fc206bbd6335848649d7fd65f31d2daa60d85af13d47a8ee4b071c1",
    "asciidoctor-pdf-2.3.28": "bda933fc79b484988f5e90aeb376283a08487ea4d2a532a53024098c4f56fb21",
    "concurrent-ruby-1.3.8": "b2f1be836e968ccc78ccfce277ea79c72a88633f22306782c16ff23fb415d1e1",
    "css_parser-1.22.0": "f274988a40c6178305530d60e7deb5162f7b5538b701b61b5488fc703e5b40c1",
    "hashery-2.2.2": "786b64d98ecb889caa854c7dc916ee016a87c817a7af0dd8d0df66bb585f19e5",
    "matrix-0.4.3": "a0d5ab7ddcc1973ff690ab361b67f359acbb16958d1dc072b8b956a286564c5b",
    "pdf-core-0.9.0": "4f368b2f12b57ec979872d4bf4bd1a67e8648e0c81ab89801431d2fc89f4e0bb",
    "pdf-reader-2.16.0": "bf1b5564c085264d8279bde3cf1467778b75841494d20c0fe7da3dad475f3732",
    "polyglot-0.3.5": "59d66ef5e3c166431c39cb8b7c1d02af419051352f27912f6a43981b3def16af",
    "prawn-2.4.0": "82062744f7126c2d77501da253a154271790254dfa8c309b8e52e79bc5de2abd",
    "prawn-icon-3.0.0": "dac8d481dee0f60a769c0cab0fd1baec7351b4806bf9ba959cd6c65f6694b6f5",
    "prawn-svg-0.34.2": "afff79d332940f6d59604d0b2810f54d46e9335533a2aa4e892fb7d514777a90",
    "prawn-table-0.2.2": "336d46e39e003f77bf973337a958af6a68300b941c85cb22288872dc2b36addb",
    "prawn-templates-0.1.2": "117aa03db570147cb86fcd7de4fd896994f702eada1d699848a9529a87cd31f1",
    "public_suffix-6.0.2": "bfa7cd5108066f8c9602e0d6d4114999a5df5839a63149d3e8b0f9c1d3558394",
    "rexml-3.4.4": "19e0a2c3425dfbf2d4fc1189747bdb2f849b6c5e74180401b15734bc97b5d142",
    "treetop-1.6.18": "a3043f32f1c652aa2abdf3a3848edb2d2f69897257af2675516ac61355c183da",
    "ttfunk-1.7.0": "2370ba484b1891c70bdcafd3448cfd82a32dd794802d81d720a64c15d3ef2a96",
}


def verify(path, expected):
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest() != expected:
        raise ValueError(f"Unexpected checksum for {path.name}")


def fetch(url, expected):
    path = CACHE / url.rsplit("/", 1)[1]
    if not path.exists():
        print(f"Downloading {path.name}", flush=True)
        with TemporaryDirectory(dir=CACHE) as temporary:
            download = Path(temporary) / path.name
            with urlopen(url, timeout=90) as response, download.open("wb") as file:
                shutil.copyfileobj(response, file)
            verify(download, expected)
            download.replace(path)
    else:
        verify(path, expected)
    return path


def stage_python(directory):
    with ZipFile(fetch(*PYTHON)) as archive:
        archive.extractall(directory)
    # Embedded Python ignores the system's Python environment. Allow only the
    # standard library, its extension modules and the bundled service scripts.
    (directory / "python314._pth").write_text("python314.zip\n.\n../tools\n", encoding="ascii")
    if os.name == "nt":
        subprocess.run([directory / "python.exe", "-X", "utf8", "-c",
                        "import hashlib, http.server, json, pathlib, secrets, subprocess, tempfile"],
                       check=True)


def stage_ruby(staging):
    archive = fetch(*RUBY)
    base = archive.stem
    # Skip headers and the 18,000 generated documentation pages.
    entries = [f"{base}/{name}" for name in (
        "bin", "lib", "LICENSE.txt", "share/doc/ruby/html/COPYING.html",
        "share/doc/ruby/html/LEGAL.html",
    )]
    if extractor := shutil.which("bsdtar"):
        command = [extractor, "-xf", str(archive)]
    elif extractor := shutil.which("7z") or shutil.which("7zz"):
        command = [extractor, "x", "-bd", "-bso0", str(archive)]
    elif os.name == "nt" and (extractor := shutil.which("tar.exe")):
        command = [extractor, "-xf", str(archive)]
    else:
        raise RuntimeError("The build machine needs bsdtar or 7-Zip for RubyInstaller.")
    subprocess.run([*command, *entries], cwd=staging, check=True)
    (staging / base).rename(staging / "ruby")


# Use RubyGems to extract files and cache normal specifications. Do not copy
# machine-specific launchers, installers, a personal gemset or native modules.
EXTRACT_GEMS = """
require 'fileutils'
require 'rubygems/package'
ARGV.each do |file|
  package = Gem::Package.new(file)
  spec = package.spec
  abort "Unexpected gem #{file}" unless spec.full_name == File.basename(file, '.gem') &&
    spec.platform == Gem::Platform::RUBY && spec.extensions.empty?
  package.extract_files(File.expand_path("gems/#{spec.full_name}"))
  File.write("specifications/#{spec.full_name}.gemspec", spec.to_ruby_for_cache)
end
"""


def stage_gems(staging):
    gems = staging / "gems"
    (gems / "specifications").mkdir(parents=True)
    (gems / "bin").mkdir()
    archives = [str(fetch(f"https://rubygems.org/gems/{name}.gem", digest))
                for name, digest in GEMS.items()]
    ruby = staging / "ruby/bin/ruby.exe" if os.name == "nt" else "ruby"
    env = {k: v for k, v in os.environ.items()
           if k not in ("RUBYOPT", "RUBYLIB", "RUBYGEMS_GEMDEPS", "GEM_HOME", "GEM_PATH")}
    subprocess.run([ruby, "-EUTF-8", "-e", EXTRACT_GEMS, *archives], env=env, cwd=gems, check=True)
    cli = gems / "bin/asciidoctor-pdf"
    cli.write_text("require 'rubygems'\n"
                   "load Gem.activate_bin_path('asciidoctor-pdf', 'asciidoctor-pdf')\n",
                   encoding="ascii")
    # Use the same entry point and environment as the desktop application.
    # This runs against Windows Ruby on Windows and host Ruby when cross-building.
    env.update(GEM_HOME=str(gems), GEM_PATH=str(gems))
    run = subprocess.run([ruby, "-EUTF-8", cli, "--version"], env=env, cwd=staging,
                         capture_output=True, check=True, encoding="utf-8")
    print(run.stdout.strip(), flush=True)
    if "Asciidoctor PDF 2.3.28 using Asciidoctor 2.0.26" not in run.stdout:
        raise ValueError("The packaged PDF converter differs from the reference publisher.")
    # Exercise the portable converter in a path with spaces. Missing fonts,
    # themes, nested topics or image dependencies must fail the build.
    with TemporaryDirectory(dir=staging, prefix="Proof check ") as tmp:
        work = Path(tmp)
        (work / "project-theme.yml").write_text("extends: default\nbase:\n  font-size: 11\n", encoding="utf-8")
        (work / "topic.adoc").write_text("== Setup\n\ninclude::note.adoc[]\n", encoding="utf-8")
        (work / "note.adoc").write_text("NOTE: Check the label.\n\nimage::part.svg[Label]\n", encoding="utf-8")
        (work / "part.svg").write_text(
            '<svg xmlns="http://www.w3.org/2000/svg" width="48" height="32">'
            '<rect width="48" height="32" fill="#08786a"/></svg>', encoding="utf-8",
        )
        source = "= Field guide\n:pdf-theme: project-theme.yml\n:icons: font\n\ninclude::topic.adoc[]\n"
        subprocess.run([ruby, "-EUTF-8", cli, "--base-dir", work, "--failure-level", "WARN",
                        "--out-file", "proof.pdf", "-"], cwd=work, env=env, input=source.encode(), check=True)
        if not (work / "proof.pdf").read_bytes().startswith(b"%PDF-"):
            raise ValueError("The packaged converter failed to produce a PDF.")


def main():
    CACHE.mkdir(parents=True, exist_ok=True)
    OUT.mkdir(exist_ok=True)
    with TemporaryDirectory(dir=TARGET, prefix="runtime-stage-") as temporary:
        staging = Path(temporary)
        stage_python(staging / "python")
        stage_ruby(staging)
        stage_gems(staging)
        for file in ("python/python.exe", "python/LICENSE.txt", "ruby/bin/ruby.exe",
                     "ruby/LICENSE.txt", "gems/bin/asciidoctor-pdf"):
            if not (staging / file).is_file():
                raise RuntimeError(f"Runtime is missing {file}")
        # Preserve the caller's tools directory on a rebuild.
        for name in ("python", "ruby", "gems"):
            previous = OUT / name
            if previous.exists():
                previous.rename(staging / ("old-" + name))
            (staging / name).rename(previous)
    print(f"Portable Windows publisher staged at {OUT}")


if __name__ == "__main__":
    main()
