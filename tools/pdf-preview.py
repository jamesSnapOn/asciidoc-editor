#!/usr/bin/env python3
"""Serve a local AsciiDoc project in the editor, optionally with Asciidoctor PDF."""

import argparse
from base64 import b64encode
import codecs
from contextlib import contextmanager
from dataclasses import asdict, dataclass, replace
from datetime import datetime
import errno
from functools import lru_cache, partial
import hashlib
from http import HTTPStatus
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
import math
import os
from pathlib import Path
import posixpath
import re
import secrets
import shutil
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Lock, Thread
from urllib.parse import parse_qs, quote, unquote


if __name__ == "__main__":
    import writer_templates
else:
    from tools import writer_templates

TEMPLATE_PATH = "/api/writer-template"
API_PATH = "/api/pdf-preview"
DIAGRAM_PATH = "/api/diagram-preview"
MATH_PATH = "/api/math-preview"
LEGACY_TITLE_PATH = "/api/legacy-title"
PROJECT_PATH = "/api/project"
PROJECT_META = f'<meta name="asciidoc-project" content="{PROJECT_PATH}">'.encode("ascii")
PROJECT_FILE_PATH = "/api/project-file"
PROJECT_FILES_PATH = "/api/project-files"
PROJECT_RESOURCE_PATH = "/api/project-resource"
PUBLISHING_DIAGNOSTICS_HEADER = "X-AsciiDoc-Publishing-Diagnostics"
PROJECT_ASSETS_PATH = "/_ade-project/"


def preview_variant_arguments(source, variant):
    if not isinstance(variant, list):
        raise ValueError("Send preview settings as attribute and value pairs.")
    names = set()
    for kind, target, content in re.findall(
        r"(?m)^\s*(ifdef|ifndef|ifeval)::([^\[\r\n]*)\[([^\r\n]*)\]", source.decode("utf-8")
    ):
        attrs = re.findall(r"\{([\w-]+)\}", content) if kind == "ifeval" else re.split(r"[,\s+]+", target)
        names.update(name.lower() for name in attrs)
    arguments = []
    seen = set()
    for pair in variant:
        if not isinstance(pair, list) or len(pair) != 2:
            raise ValueError("Send preview settings as attribute and value pairs.")
        name, value = pair
        if (not isinstance(name, str) or not re.fullmatch(r"\w[\w-]*", name)
                or name not in names or name in seen):
            raise ValueError("Choose a unique attribute used by a content condition.")
        if value is not None and (not isinstance(value, str) or value.endswith("@")
                                  or (value and not value.isprintable())):
            raise ValueError("Use a single-line preview value that does not end with @.")
        seen.add(name)
        arguments.append(f"{name}!" if value is None else f"{name}={value}")
    return arguments
IMAGE_CONTENT_TYPES = {
    ".avif": "image/avif",
    ".bmp": "image/bmp",
    ".gif": "image/gif",
    ".ico": "image/x-icon",
    ".jpeg": "image/jpeg",
    ".jpg": "image/jpeg",
    ".png": "image/png",
    ".svg": "image/svg+xml",
    ".tif": "image/tiff",
    ".tiff": "image/tiff",
    ".webp": "image/webp",
}
PROJECT_IMAGE_EXTENSIONS = frozenset((".jpg", ".jpeg", ".png", ".svg"))
PROJECT_ARTWORK_EXTENSIONS = PROJECT_IMAGE_EXTENSIONS | {".pdf"}
ASSET_TARGET_SPECIAL_CHARACTERS = "[]{}#?%"
MEDIA_CONTENT_TYPES = {
    ".aac": "audio/aac",
    ".flac": "audio/flac",
    ".m4a": "audio/mp4",
    ".m4v": "video/mp4",
    ".mov": "video/quicktime",
    ".mp3": "audio/mpeg",
    ".mp4": "video/mp4",
    ".mpeg": "video/mpeg",
    ".mpg": "video/mpeg",
    ".oga": "audio/ogg",
    ".ogg": "audio/ogg",
    ".ogv": "video/ogg",
    ".opus": "audio/ogg",
    ".wav": "audio/wav",
    ".weba": "audio/webm",
    ".webm": "video/webm",
}
PROJECT_MEDIA_EXTENSIONS = {
    kind: frozenset(suffix for suffix, mime in MEDIA_CONTENT_TYPES.items() if mime.startswith(f"{kind}/"))
    | {".ogg", ".webm"}
    for kind in ("audio", "video")
}
PROJECT_CONTENT_TYPES = {**IMAGE_CONTENT_TYPES, **MEDIA_CONTENT_TYPES}
TRANSFER_CHUNK_BYTES = 64 * 1024
MAX_PDF_BYTES = 128 * 1024 * 1024
MAX_DIAGNOSTIC_BYTES = 16 * 1024
MAX_HEADER_DIAGNOSTIC_BYTES = 4096
GRAPHVIZ_SHAPES = frozenset(
    line.partition("\t")[0]
    for line in (Path(__file__).resolve().parents[1] / "assets" / "graphviz-shapes.tsv")
    .read_text(encoding="utf-8").splitlines()
)
GRAPHVIZ_NODE_STYLES = frozenset(
    line.partition("\t")[0]
    for line in (Path(__file__).resolve().parents[1] / "assets" / "graphviz-node-styles.tsv")
    .read_text(encoding="utf-8").splitlines()
)
GRAPHVIZ_ARROW_SHAPES = tuple(sorted((
    line.partition("\t")[0]
    for line in (Path(__file__).resolve().parents[1] / "assets" / "graphviz-arrow-shapes.tsv")
    .read_text(encoding="utf-8").splitlines()
), key=len, reverse=True))
RENDER_TIMEOUT = 60
# Full manuals can spend more time rasterizing images and resolving fonts than
# the small, individual objects rendered by the other preview endpoints.
PDF_RENDER_TIMEOUT = 240


class PreviewError(Exception):
    """A document or converter error suitable for displaying in the editor."""


class ProjectConflict(Exception):
    """The saved file changed while the writer was editing its draft."""


def prove_legacy_title(profile, source, document, sections=False):
    # These processors render highlighted text, hyphenation or STEM nodes.
    # They leave heading recognition to the base parser. Both PDFs below
    # still use the full publishing profile, including rendered equations.
    if any(library not in ("rouge", "text/hyphen", "asciidoctor-mathematical")
           for library in profile.libraries):
        return {"status": "blocked"}
    library = Path(__file__).with_name("legacy-title-conversion.rb").resolve()
    command = [*profile.converter(), "--require", str(library), "--out-file", "-", "-"]
    request = json.dumps({
        "source": source.decode("utf-8"), "attributes": profile.attributes, "sections": sections,
    }).encode()
    with TemporaryDirectory(prefix="asciidoc-legacy-title-") as temporary:
        try:
            result = run_publisher(command, cwd=temporary, input=request, capture_output=True,
                                    timeout=RENDER_TIMEOUT, check=True)
            proof = json.loads(result.stdout)
        except (OSError, ValueError, subprocess.SubprocessError) as error:
            raise PreviewError("The publishing parser could not check the legacy headings.") from error
    if not isinstance(proof, dict) or proof.get("status") not in ("none", "blocked", "ready"):
        raise PreviewError("The publishing parser did not return a heading check.")
    if proof["status"] in ("none", "blocked"):
        return proof
    try:
        lines = source.split(b"\n")
        edits = proof["edits"] if sections else [{**proof, "level": 0}]
        if not isinstance(edits, list) or not edits:
            raise ValueError
        previous_end = 0
        for edit in edits:
            line, level = edit["line"], edit["level"]
            if (type(line) is not int or line <= previous_end or type(level) is not int
                    or not 0 <= level <= 4):
                raise ValueError
            first, second = lines[line - 1:line + 1]
            if (first.removesuffix(b"\r").decode() != edit["title"]
                    or second.removesuffix(b"\r").decode() != edit["underline"]):
                raise ValueError
            previous_end = line + 1
        for edit in reversed(edits):
            line = edit["line"] - 1
            lines[line:line + 2] = [b"=" * (edit["level"] + 1) + b" " + lines[line]]
    except (KeyError, TypeError, ValueError) as error:
        raise PreviewError("The publishing parser could not identify the original heading lines.") from error
    converted = b"\n".join(lines)
    # Omit generated PDF timestamps so equivalence depends on content and layout.
    original_pdf = profile.render(source, document, ("reproducible",))
    converted_pdf = profile.render(converted, document, ("reproducible",))
    if original_pdf != converted_pdf:
        return {"status": "blocked", "destinations": proof.get("destinations", [])}
    return proof


def byte_range(header, length):
    """Read an inclusive single byte range, ignoring unsupported range sets."""
    unit, _, value = header.partition("=")
    if unit.lower() != "bytes":
        return None
    first, separator, last = value.strip().partition("-")
    if (not separator or not (first or last)
            or any(item and not (item.isascii() and item.isdecimal()) for item in (first, last))):
        return None
    if first:
        start = int(first)
        end = min(int(last), length - 1) if last else length - 1
    else:
        start = max(0, length - int(last))
        end = length - 1
    if start > end:
        raise ValueError("Byte range does not overlap the file.")
    return start, end


@dataclass(frozen=True)
class Template:
    id: str
    label: str
    doctype: str | None = None
    theme: str | None = None
    themesdir: str | None = None
    styles: tuple[dict, ...] | None = None
    running_fields: tuple[str, ...] | None = None
    diagnostic: str | None = None
    writer_base: str | None = None
    writer_values: dict | None = None

    def __post_init__(self):
        for field in ("id", "label", "doctype", "theme", "themesdir"):
            value = getattr(self, field)
            if value is None and field not in ("id", "label"):
                continue
            if not isinstance(value, str) or not value.strip() or not value.isprintable():
                raise ValueError(f"Template {field} must be a nonempty single line of text.")
        if self.doctype not in (None, "article", "book", "manpage"):
            raise ValueError("Template doctype must be article, book or manpage.")

    def payload(self):
        payload = {key: value for key, value in asdict(self).items()
                   if value is not None and not key.startswith("writer_")}
        if self.writer_base:
            payload["writer"] = {"base": self.writer_base, "values": self.writer_values or {},
                                 "options": writer_templates.template_options()}
        return payload


def load_templates(config, directories, working_directory):
    templates = []
    if config is not None:
        entries = json.loads(config.read_text(encoding="utf-8"))
        if not isinstance(entries, list) or not all(isinstance(entry, dict) for entry in entries):
            raise ValueError("Template configuration must be a JSON array of template objects.")
        try:
            if any(set(entry) - {"id", "label", "doctype", "theme", "themesdir"} for entry in entries):
                raise TypeError("Unexpected template setting")
            templates.extend(Template(**entry) for entry in entries)
        except TypeError as error:
            raise ValueError("Templates require id and label and may set doctype, theme or themesdir.") from error
    working_directory = working_directory.resolve()
    for location in directories:
        directory = location.resolve()
        if not directory.is_dir():
            raise ValueError(f"Template directory does not exist: {location}")
        relative = Path(os.path.relpath(directory, working_directory)).as_posix()
        for theme in sorted(directory.glob("*.yml")):
            if theme.is_file():
                words = theme.stem.replace("-", " ").replace("_", " ").split()
                label = " ".join(word for word in words if word.casefold() != "theme").title()
                templates.append(Template(f"pdf:{relative}/{theme.name}", label or theme.stem,
                                          theme=theme.name, themesdir=relative))
    ids = set()
    for template in templates:
        if template.id in ids:
            raise ValueError(f"Duplicate template id: {template.id}")
        ids.add(template.id)
    return tuple(templates)


def run_publisher(*args, **kwargs):
    # A Windows GUI process should never open a console during proofing.
    if os.name == "nt":
        kwargs["creationflags"] = subprocess.CREATE_NO_WINDOW
    return subprocess.run(*args, **kwargs)


def load_template_metadata(templates, working_directory, ruby=None):
    themed = [template for template in templates if template.theme is not None]
    if not themed:
        return templates
    script = Path(__file__).with_name("pdf-theme-catalog.rb").resolve()
    try:
        result = run_publisher(
            [ruby or "ruby", "-EUTF-8", str(script)], input=json.dumps([item.payload() for item in themed]),
            capture_output=True, encoding="utf-8", cwd=working_directory, timeout=RENDER_TIMEOUT,
            check=True,
        )
        if result.stderr:
            print(result.stderr.rstrip(), file=sys.stderr)
        catalog = json.loads(result.stdout)
        if not isinstance(catalog, list) or len(catalog) != len(themed) or not all(isinstance(item, dict) for item in catalog):
            raise ValueError("unexpected PDF theme catalog")
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"PDF theme information could not be loaded: {error}", file=sys.stderr)
        return templates
    entries = {template.id: entry for template, entry in zip(themed, catalog)}
    return tuple(replace(template, styles=tuple(entries[template.id].get("styles", ())),
                         running_fields=tuple(entries[template.id].get("running_fields", ())),
                         diagnostic=entries[template.id].get("diagnostic"))
                 if template.id in entries else template for template in templates)


WINDOWS_PROJECT_FILES = os.name == "nt"


def windows_reserved(name):
    """Reject alternate streams, path aliases and device names, even with extensions."""
    device = name.partition(".")[0].rstrip(" ").upper()
    return (name.endswith((" ", ".")) or any(c in name for c in '<>:"/\\|?*')
            or device in {"NUL", "CON", "AUX", "PRN", "CONIN$", "CONOUT$"}
            or re.fullmatch(r"(?:COM|LPT)[0-9¹²³]", device) is not None)


def validate_draft_filename(filename):
    suffixes = (".adoc", ".asciidoc", ".asc", ".ad", ".txt")
    if (not isinstance(filename, str) or not filename.isprintable()
            or filename != filename.strip() or any(separator in filename for separator in "/\\:")
            or (WINDOWS_PROJECT_FILES and windows_reserved(filename))
            or Path(filename).suffix.lower() not in suffixes):
        raise ValueError("Provide a document filename with an AsciiDoc extension, without a path.")
    return filename


def project_path_parts(path):
    if not isinstance(path, str) or not path.isprintable():
        raise ValueError("Invalid project file.")
    parts = path.split("/")
    if any(not part or part.startswith(".") or "\\" in part or ":" in part
           or (WINDOWS_PROJECT_FILES and windows_reserved(part)) for part in parts):
        raise ValueError("Invalid project file.")
    return parts


def project_file_parts(document):
    parts = project_path_parts(document)
    validate_draft_filename(parts[-1])
    return parts


def project_revision(source):
    return hashlib.sha256(source).hexdigest()


def is_windows_link(info):
    # Junctions and other reparse points are not necessarily symlinks.
    return (stat.S_ISLNK(info.st_mode)
            or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT)


def windows_project_entry(path, *, folder=False):
    info = path.lstat()
    expected = stat.S_ISDIR if folder else stat.S_ISREG
    if (is_windows_link(info) or not expected(info.st_mode)
            or path.resolve(strict=True) != path):
        raise ValueError("This project path is unavailable.")
    return info


def project_file_stat(directory, name):
    if WINDOWS_PROJECT_FILES:
        return windows_project_entry(directory / name)
    return os.stat(name, dir_fd=directory, follow_symlinks=False)


def open_windows_project_file(path):
    # Check the object we actually opened before reading any document or image.
    before = windows_project_entry(path)
    file = path.open("rb")
    try:
        if not os.path.samestat(before, os.fstat(file.fileno())):
            raise ValueError("The project file changed while opening it.")
        return file
    except BaseException:
        file.close()
        raise


def read_open_project_file(directory, name, limit=-1):
    if WINDOWS_PROJECT_FILES:
        with open_windows_project_file(directory / name) as file:
            return file.read(limit), os.fstat(file.fileno())
    descriptor = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory)
    with os.fdopen(descriptor, "rb") as file:
        metadata = os.fstat(file.fileno())
        if not stat.S_ISREG(metadata.st_mode):
            raise ValueError("The included content must be a regular file.")
        return file.read(limit), metadata


def resource_text(data, *, complete=True):
    try:
        text = codecs.getincrementaldecoder("utf-8")().decode(data, final=complete)
    except UnicodeDecodeError as error:
        raise PreviewError("The included resource must be UTF-8 text.") from error
    if any(ord(character) < 32 and character not in "\r\n\t\f" for character in text):
        raise PreviewError("The included resource must be UTF-8 text.")
    return text


def is_project_text_resource(directory, name):
    if Path(name).suffix.lower() in PROJECT_CONTENT_TYPES:
        return False
    try:
        sample, metadata = read_open_project_file(directory, name, limit=4096)
        resource_text(sample, complete=len(sample) >= metadata.st_size)
    except (OSError, ValueError, PreviewError):
        return False
    return True


def valid_sequence_script(source):
    def label(text):
        return bool(text.strip()) and all(
            character.isalnum() or character in " .,;:?!'’()-–—_+/@#%&=" for character in text)

    lines = source.decode("utf-8").split("\n")
    if lines[0] != "@startuml" or lines[-1] != "@enduml":
        return False
    members = set()
    messages = 0
    kinds = {"participant", "actor", "boundary", "control", "entity", "database", "collections", "queue"}
    for line in lines[1:-1]:
        kind, separator, declaration = line.partition(' "')
        if not messages and separator and kind in kinds:
            name, marker, alias = declaration.rpartition('" as ')
            if not marker or not label(name) or alias != f"p{len(members) + 1}":
                return False
            members.add(alias)
            continue
        endpoints, marker, text = line.partition(" : ")
        fields = endpoints.split(" ")
        if (not marker or len(fields) != 3 or fields[0] not in members
                or fields[1] not in ("->", "-->") or fields[2] not in members or not label(text)):
            return False
        messages += 1
    return len(members) >= 2 and messages > 0


def valid_graphviz_script(source):
    # Accept only the DOT statements produced by the visual form. File
    # attributes and HTML labels never reach this endpoint.
    label = r'"(?:[^"\\\x00-\x1f\x7f-\x9f]|\\["\\])*"'
    node_label = r'"(?:[^"\\\x00-\x1f\x7f-\x9f]|\\["\\{}|<>])*"'

    port_name = r"[A-Za-z_][A-Za-z0-9_]*"
    record_field = re.compile(rf"(?:<({port_name})>)?([^{{}}|<>]+)")

    def record_ports(text):
        # A quoted record label still has its own grammar. A port can only
        # prefix a leaf, and an edge must target a port on the specified node.
        body = re.sub(r'\\["\\{}|<>]', '\x01', text[1:-1])
        ports = set()
        depth = offset = 0
        need_field = True
        while offset < len(body):
            char = body[offset]
            if need_field:
                if char == "{":
                    depth += 1
                    if depth > 32:
                        return None
                else:
                    field = record_field.match(body, offset)
                    if not field or not field[2].strip():
                        return None
                    if field[1]:
                        name = field[1]
                        if name in ports or name.lower() in {"strict", "graph", "digraph", "node", "edge", "subgraph"}:
                            return None
                        ports.add(name)
                    offset = field.end()
                    need_field = False
                    continue
            elif char == "}" and depth:
                depth -= 1
            elif char == "|":
                need_field = True
            else:
                return None
            offset += 1
        return ports if not need_field and depth == 0 else None

    color = r'"#[a-fA-F0-9]{6}"'
    decimal = r"(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)"
    node = re.compile(
        rf'  (n[1-9][0-9]*) \[label=({node_label})(?:, shape=([a-zA-Z0-9]+))?'
        rf'(?:, style="([a-z]+(?:,[a-z]+)*)")?(?:, color={color})?(?:, fillcolor={color})?'
        rf'(?:, fontcolor={color})?(?:, penwidth=({decimal}))?\];'
    )
    endpoint = rf"(n[1-9][0-9]*)(?::({port_name}))?"
    edge = re.compile(rf"  {endpoint} -> {endpoint}(?: \[(.+)\])?;")
    group = re.compile(r"subgraph cluster_([1-9][0-9]*) \{")
    group_label = re.compile(rf"label={label};")
    group_member = re.compile(r"(n[1-9][0-9]*);")
    edge_fields = (
        ("label", label),
        ("dir", r"(?:forward|back|both|none)"),
        ("style", r"(?:solid|dashed|dotted|bold|tapered|invis)"),
        ("arrowhead", r"[a-z]+"),
        ("arrowtail", r"[a-z]+"),
        ("arrowsize", decimal),
    )

    def valid_edge_fields(fields):
        for key, pattern in edge_fields:
            if not fields.startswith(f"{key}="):
                continue
            match = re.match(rf"{key}=({pattern})(?:, |$)", fields)
            if not match:
                return False
            if key in ("arrowhead", "arrowtail") and not valid_graphviz_arrow(match[1]):
                return False
            if key == "arrowsize" and not math.isfinite(float(match[1])):
                return False
            fields = fields[match.end():]
            if not fields and match[0].endswith(", "):
                return False
        return not fields

    lines = source.decode("utf-8").split("\n")
    if len(lines) < 3 or lines[0] != "digraph {" or lines[-1] != "}":
        return False
    start = 2 if lines[1] in ("  rankdir=TB;", "  rankdir=LR;", "  rankdir=BT;", "  rankdir=RL;") else 1
    nodes = {}
    has_edges = False
    groups = set()
    open_groups = []
    grouped = set()
    for line in lines[start:-1]:
        level = len(open_groups)
        if level and line == "  " * level + "}":
            _, contents = open_groups.pop()
            if not contents:
                return False
            continue
        indent = "  " * (level + 1)
        if not line.startswith(indent):
            return False
        statement = line[len(indent):]
        match = group.fullmatch(statement)
        if match and not has_edges:
            name = match[1]
            if name in groups:
                return False
            groups.add(name)
            if open_groups:
                open_groups[-1][1] += 1
            open_groups.append([False, 0])
            continue
        if open_groups:
            current = open_groups[-1]
            if not any(current) and group_label.fullmatch(statement):
                current[0] = True
                continue
            member = group_member.fullmatch(statement)
            if not member or member[1] not in nodes or member[1] in grouped:
                return False
            grouped.add(member[1])
            current[1] += 1
            continue
        match = node.fullmatch(line)
        if match and not (has_edges or groups):
            name, text, shape, styles, width = match.groups()
            style_values = styles.split(",") if styles else []
            ports = set()
            if shape in ("record", "Mrecord"):
                ports = record_ports(text)
                if ports is None:
                    return False
            elif (shape is not None and shape not in GRAPHVIZ_SHAPES) or not re.fullmatch(label, text):
                return False
            if (name != f"n{len(nodes) + 1}" or not text[1:-1].strip()
                    or len(style_values) != len(set(style_values))
                    or any(style not in GRAPHVIZ_NODE_STYLES for style in style_values)
                    or width is not None and not math.isfinite(float(width))):
                return False
            nodes[name] = ports
            continue
        match = edge.fullmatch(line)
        if (not match or match[1] not in nodes or match[3] not in nodes
                or match[2] is not None and match[2] not in nodes[match[1]]
                or match[4] is not None and match[4] not in nodes[match[3]]
                or match[5] is not None and not valid_edge_fields(match[5])):
            return False
        has_edges = True
    return bool(nodes) and not open_groups and groups == {str(number) for number in range(1, len(groups) + 1)}


def valid_graphviz_arrow(value):
    shapes = []
    while value and len(shapes) < 4:
        shape = next((shape for shape in GRAPHVIZ_ARROW_SHAPES if value.startswith(shape)), None)
        if not shape:
            return False
        shapes.append(shape)
        value = value[len(shape):]
    return bool(shapes) and not value and (len(shapes) == 1 or shapes[-1] != "none")


@dataclass(frozen=True)
class RenderedPdf:
    data: bytes
    diagnostic: str

    def headers(self):
        if not self.diagnostic:
            return ()
        diagnostic = self.diagnostic.encode("utf-8")
        if len(diagnostic) > MAX_HEADER_DIAGNOSTIC_BYTES:
            text = diagnostic[:MAX_HEADER_DIAGNOSTIC_BYTES].decode("utf-8", errors="ignore").rstrip() + "…"
        else:
            text = self.diagnostic
        return ((PUBLISHING_DIAGNOSTICS_HEADER, quote(text, safe="")),)


@dataclass(frozen=True)
class Profile:
    root: Path
    document: Path
    executable: str | None = None
    theme: str | None = None
    themes_dir: str | None = None
    fonts_dir: str | None = None
    safe_mode: str = "unsafe"
    attributes: tuple[str, ...] = ()
    working_directory: Path | None = None
    templates: tuple[Template, ...] = ()
    libraries: tuple[str, ...] = ()
    edit_project_files: bool = False
    fixed_styles: tuple[dict, ...] = ()
    fixed_running_fields: tuple[str, ...] = ()
    writer_directory: Path | None = None
    ruby: str | None = None
    desktop: bool = False

    def __post_init__(self):
        if not self.templates:
            return
        if self.theme is not None or self.themes_dir is not None:
            raise ValueError("A template catalog cannot be combined with a fixed PDF theme or theme directory.")
        for attribute in self.attributes:
            name, _, value = attribute.rstrip().partition("=")
            if name.endswith("@") or value.endswith("@"):
                continue
            if name.strip("!").lower() in ("doctype", "pdf-theme", "pdf-themesdir"):
                raise ValueError(f"A template catalog cannot be combined with a fixed {name} attribute.")

    @property
    def relative_document(self):
        return self.document.relative_to(self.root).as_posix()

    @property
    def profile_id(self):
        data = (str(self.root), self.relative_document, self.theme, self.themes_dir,
                self.fonts_dir, self.safe_mode, self.attributes,
                self.executable, str(self.working_directory))
        if self.libraries:
            data += (self.libraries,)
        return hashlib.sha256(json.dumps(data).encode("utf-8")).hexdigest()

    @property
    def pdf_preview(self):
        return self.executable is not None

    def converter(self) -> list[str]:
        if self.executable is None:
            raise PreviewError("PDF preview is disabled for this project.")
        if self.ruby:
            return [self.ruby, "-EUTF-8", self.executable]
        return [self.executable]

    @property
    def diagram_preview(self):
        return self.pdf_preview and "asciidoctor-diagram" in self.libraries

    @property
    def graphviz_preview(self):
        return self.diagram_preview and shutil.which("dot") is not None

    @property
    def mathematical_preview(self):
        return self.pdf_preview and "asciidoctor-mathematical" in self.libraries

    @contextmanager
    def project_directory(self, parts):
        # Windows does not support POSIX directory descriptors. Keep the
        # same project-relative names and check each component before use.
        if WINDOWS_PROJECT_FILES:
            directory = self.root
            windows_project_entry(directory, folder=True)
            for part in parts:
                directory /= part
                windows_project_entry(directory, folder=True)
            yield directory
            return
        flags = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
        directory = os.open(self.root, flags)
        try:
            for part in parts:
                child = os.open(part, flags, dir_fd=directory)
                os.close(directory)
                directory = child
            yield directory
        finally:
            os.close(directory)

    @contextmanager
    def project_file_parent(self, document):
        parts = project_file_parts(document)
        with self.project_directory(parts[:-1]) as directory:
            yield directory, parts[-1]

    def project_files(self, owner, folder, resources=False, images=False, artwork=False, media=None):
        self.existing_project_profile(owner)
        parts = project_path_parts(folder) if folder else []
        if artwork:
            extensions = PROJECT_ARTWORK_EXTENSIONS
        elif images:
            extensions = PROJECT_IMAGE_EXTENSIONS
        else:
            extensions = PROJECT_MEDIA_EXTENSIONS.get(media)
        if extensions and any(character in folder for character in ASSET_TARGET_SPECIAL_CHARACTERS):
            raise ValueError("The folder cannot be written as a local asset path.")
        special_characters = ASSET_TARGET_SPECIAL_CHARACTERS if extensions else "[{}"
        entries = []
        with self.project_directory(parts) as directory, os.scandir(directory) as children:
            for child in children:
                try:
                    project_path_parts(child.name)
                    if WINDOWS_PROJECT_FILES and is_windows_link(child.stat(follow_symlinks=False)):
                        continue
                except (ValueError, OSError):
                    continue
                if any(character in child.name for character in special_characters):
                    continue
                path = posixpath.join(folder, child.name)
                entry = {"name": child.name, "path": path}
                if child.is_dir(follow_symlinks=False):
                    entries.append(entry)
                elif child.is_file(follow_symlinks=False):
                    if extensions:
                        if Path(child.name).suffix.lower() not in extensions:
                            continue
                    else:
                        try:
                            validate_draft_filename(child.name)
                        except ValueError:
                            if not resources or not is_project_text_resource(directory, child.name):
                                continue
                    target = posixpath.relpath(path, posixpath.dirname(owner) or ".")
                    entry["target"] = f"./{target}" if target[0].isspace() else target
                    entries.append(entry)
        return {"entries": sorted(entries, key=lambda entry: ("target" in entry, entry["name"].casefold(), entry["name"]))}

    def included_file(self, owner, target):
        with self.project_file_parent(owner) as (directory, name):
            if not stat.S_ISREG(project_file_stat(directory, name).st_mode):
                raise ValueError("The including file is not a regular project file.")
        if (not target or not target.isprintable() or target.startswith("//")
                or "\\" in target or ":" in target):
            raise ValueError("Use an AsciiDoc include path in this project.")
        if target.startswith("/"):
            return Path(posixpath.normpath(target)).relative_to(self.root).as_posix()
        return posixpath.normpath(posixpath.join(posixpath.dirname(owner), target))

    def project_resource(self, owner, target):
        document = self.included_file(owner, target)
        *parents, name = project_path_parts(document)
        if Path(name).suffix.lower() in PROJECT_CONTENT_TYPES:
            raise PreviewError("The included resource must be UTF-8 text.")
        with self.project_directory(parents) as directory:
            data, _ = read_open_project_file(directory, name)
        return {"document": document, "source": resource_text(data)}

    def existing_project_profile(self, document):
        with self.project_file_parent(document) as (directory, name):
            if not stat.S_ISREG(project_file_stat(directory, name).st_mode):
                raise ValueError("The document is not a regular project file.")
        return replace(self, document=self.root / document)

    def save_project_file(self, document, revision, source):
        with self.project_file_parent(document) as (directory, name):
            previous, metadata = read_open_project_file(directory, name)
            saved_revision = project_revision(previous)
            if previous == source:
                return saved_revision
            if saved_revision != revision:
                raise ProjectConflict("The project file changed on disk. Keep a copy of this draft and reopen the saved file.")
            temporary = f".asciidoc-editor-{secrets.token_hex(16)}"
            location = {} if WINDOWS_PROJECT_FILES else {"dir_fd": directory}
            if WINDOWS_PROJECT_FILES:
                temporary = directory / temporary
            flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)
            descriptor = os.open(temporary, flags, 0o600, **location)
            try:
                with os.fdopen(descriptor, "wb") as file:
                    file.write(source)
                    file.flush()
                    if not WINDOWS_PROJECT_FILES:
                        os.fchmod(file.fileno(), stat.S_IMODE(metadata.st_mode))
                    os.fsync(file.fileno())
                current, current_metadata = read_open_project_file(directory, name)
                if (current != previous
                        or (current_metadata.st_dev, current_metadata.st_ino, current_metadata.st_ctime_ns)
                        != (metadata.st_dev, metadata.st_ino, metadata.st_ctime_ns)):
                    raise ProjectConflict("The project file changed while saving. The draft is still open.")
                if WINDOWS_PROJECT_FILES:
                    os.replace(temporary, directory / name)
                else:
                    os.replace(temporary, name, src_dir_fd=directory, dst_dir_fd=directory)
            finally:
                try:
                    os.unlink(temporary, **location)
                except FileNotFoundError:
                    pass
        return project_revision(source)

    def initial_document(self, included=None):
        try:
            profile = self if included is None else replace(self, document=self.root / included)
            if included is None and not self.edit_project_files and not WINDOWS_PROJECT_FILES:
                data = self.document.read_bytes()
            else:
                with self.project_file_parent(profile.relative_document) as (directory, name):
                    data, _ = read_open_project_file(directory, name)
            parent = profile.document.parent.relative_to(self.root)
            base_url = PROJECT_ASSETS_PATH
            if parent.parts:
                base_url += quote(parent.as_posix()) + "/"
            response = {
                "document": profile.relative_document,
                "source": data.decode("utf-8"),
                "id": profile.profile_id,
                "baseUrl": base_url,
                "projectComposition": True,
            }
        except UnicodeDecodeError as error:
            raise PreviewError("The source file must be UTF-8 AsciiDoc.") from error
        except OSError as error:
            if included is not None:
                raise
            raise PreviewError(f"Could not open the configured document. {error}") from error
        if self.edit_project_files:
            response["projectEditing"] = True
            response["revision"] = project_revision(data)
        if not self.pdf_preview:
            return response
        if self.diagram_preview:
            response["diagramPreview"] = True
        if self.graphviz_preview:
            response["graphvizPreview"] = True
        if self.mathematical_preview:
            response["mathematicalPreview"] = True
        if self.theme is not None:
            response["theme"] = self.theme
        if self.templates:
            response["templates"] = [template.payload() for template in self.templates]
        if self.fixed_styles:
            response["styles"] = self.fixed_styles
        if self.fixed_running_fields:
            response["running_fields"] = self.fixed_running_fields
        return response

    def project_document(self, included=None):
        response = self.initial_document(included)
        # A writer's draft follows the selected document across publishing
        # profiles. Keep the old profile ID so existing drafts can be found.
        identity = (str(self.root), response["document"])
        response.update(
            draftId=hashlib.sha256(json.dumps(identity).encode("utf-8")).hexdigest(),
            assetsRoot=PROJECT_ASSETS_PATH,
            projectName=self.root.name,
            projectBrowsing=True,
            pdfPreview=self.pdf_preview,
        )
        if self.desktop:
            response["composeOnOpen"] = True
            response["nativeMenu"] = True
        return response

    def command(self, output, document=None, variant=()):
        command = [*self.converter(), "--safe-mode", self.safe_mode,
                   "--base-dir", str(self.document.parent), "--failure-level", "ERROR", "--verbose"]
        for library in self.libraries:
            command.extend(("--require", library))
        # Native file input supplies mtime. Mirror that default before applying
        # configured attributes, and let Asciidoctor honor SOURCE_DATE_EPOCH.
        if document is None and not os.environ.get("SOURCE_DATE_EPOCH"):
            try:
                modified = datetime.fromtimestamp(self.document.stat().st_mtime).astimezone()
            except OSError as error:
                raise PreviewError(f"Could not read the configured document date. {error}") from error
            offset = modified.strftime("%z") if modified.utcoffset() else "UTC"
            command.extend(("--attribute", f"docdate={modified:%Y-%m-%d}@",
                            "--attribute", f"doctime={modified:%H:%M:%S} {offset}@"))
        for attribute in self.attributes:
            command.extend(("--attribute", attribute))
        for attribute in variant:
            command.extend(("--attribute", attribute))
        for name, value in (("pdf-theme", self.theme),
                            ("pdf-themesdir", self.themes_dir),
                            ("pdf-fontsdir", self.fonts_dir)):
            if value is not None:
                command.extend(("--attribute", f"{name}={value}"))
        # With stdin input, the CLI does not set the file identity itself.
        # A new draft gets its own identity without reading or writing that file.
        identity_document = self.document if document is None else self.document.with_name(
            validate_draft_filename(document))
        identity = {
            "docfile": identity_document,
            "docdir": self.document.parent,
            "docname": identity_document.stem,
            "docfilesuffix": identity_document.suffix,
        }
        for name, value in identity.items():
            command.extend(("--attribute", f"{name}={value}"))
        if self.diagram_preview or self.mathematical_preview:
            generated = Path(output).parent
            command.extend(("--attribute", f"imagesoutdir={generated}"))
        if self.diagram_preview:
            command.extend(("--attribute", f"diagram-cachedir={Path(output).parent}"))
        command.extend(("--out-file", str(output), "-"))
        return command

    def render_sequence(self, source):
        return self.render_diagram(source, "plantuml")

    def render_diagram(self, source, kind):
        with TemporaryDirectory(prefix="asciidoc-diagram-preview-") as temporary:
            path = Path(temporary)
            command = [*self.converter(), "--backend", "html5", "--base-dir", temporary,
                       "--safe-mode", "unsafe", "--failure-level", "ERROR",
                       "--require", "asciidoctor-diagram",
                       "--attribute", f"imagesoutdir={temporary}",
                       "--attribute", f"diagram-cachedir={temporary}",
                       "--out-file", str(path / "preview.html"), "-"]
            markup = f"[{kind},preview,svg]\n----\n".encode() + source + b"\n----\n"
            try:
                with (path / "converter.log").open("w+b") as log:
                    result = run_publisher(
                        command, cwd=path, input=markup, stdout=subprocess.DEVNULL, stderr=log,
                        timeout=RENDER_TIMEOUT, check=False,
                        env={**os.environ, "PLANTUML_SECURITY_PROFILE": "SANDBOX"},
                    )
                    log.seek(0)
                    diagnostic = log.read(MAX_DIAGNOSTIC_BYTES).decode("utf-8", errors="replace").strip()
            except subprocess.TimeoutExpired as error:
                raise PreviewError("The diagram preview timed out.") from error
            except OSError as error:
                raise PreviewError(f"Could not start the diagram renderer. {error}") from error
            image = path / "preview.svg"
            if result.returncode or not image.is_file():
                name = "Graphviz" if kind == "graphviz" else "PlantUML"
                raise PreviewError(diagnostic or f"{name} did not render the diagram for this profile.")
            with image.open("rb") as file:
                data = file.read(MAX_PDF_BYTES + 1)
            if b"<svg " not in data or len(data) > MAX_PDF_BYTES:
                raise PreviewError("The diagram renderer did not return a usable image.")
            return "data:image/svg+xml;base64," + b64encode(data).decode("ascii")

    def render_equation(self, source, notation, layout):
        library = Path(__file__).with_name("render-equation.rb").resolve()
        command = [*self.converter(), "--require", str(library), "--out-file", "-", "-"]
        formula = json.dumps({
            "source": source.decode("utf-8"), "notation": notation, "layout": layout,
        }).encode("utf-8")
        with TemporaryDirectory(prefix="asciidoc-math-preview-") as temporary:
            path = Path(temporary)
            try:
                with (path / "equation.svg").open("w+b") as image, (path / "converter.log").open("w+b") as log:
                    result = run_publisher(
                        command, cwd=path, input=formula, stdout=image, stderr=log,
                        timeout=RENDER_TIMEOUT, check=False,
                    )
                    image.seek(0)
                    data = image.read(MAX_PDF_BYTES + 1)
                    log.seek(0)
                    diagnostic = log.read(MAX_DIAGNOSTIC_BYTES).decode("utf-8", errors="replace").strip()
            except subprocess.TimeoutExpired as error:
                raise PreviewError("The equation preview timed out.") from error
            except OSError as error:
                raise PreviewError(f"Could not start the equation renderer. {error}") from error
            if (result.returncode or len(data) > MAX_PDF_BYTES
                    or not data.startswith(b"<svg ") or not data.rstrip().endswith(b"</svg>")):
                raise PreviewError(diagnostic or "Mathematical did not return a usable image.")
            return "data:image/svg+xml;base64," + b64encode(data).decode("ascii")

    def render(self, source, document=None, variant=()):
        with TemporaryDirectory(prefix="asciidoc-pdf-preview-") as temporary:
            output = Path(temporary) / f"{self.document.stem}.pdf"
            with (Path(temporary) / "converter.log").open("w+b") as log:
                try:
                    result = run_publisher(
                        self.command(output, document, variant),
                        cwd=self.working_directory or self.root,
                        input=source,
                        stdout=subprocess.DEVNULL,
                        stderr=log,
                        timeout=PDF_RENDER_TIMEOUT,
                        check=False,
                    )
                except subprocess.TimeoutExpired as error:
                    raise PreviewError("Asciidoctor PDF timed out.") from error
                except OSError as error:
                    raise PreviewError(f"Could not start Asciidoctor PDF. {error}") from error
                log.seek(0)
                diagnostic = log.read(MAX_DIAGNOSTIC_BYTES).decode("utf-8", errors="replace").strip()

            if result.returncode or not output.is_file():
                raise PreviewError(diagnostic or f"Asciidoctor PDF failed (exit {result.returncode}).")
            with output.open("rb") as file:
                pdf = file.read(MAX_PDF_BYTES + 1)
            if len(pdf) > MAX_PDF_BYTES:
                raise PreviewError("The rendered PDF exceeds the preview size limit.")
            if not pdf.startswith(b"%PDF-"):
                raise PreviewError(diagnostic or "Asciidoctor PDF did not produce a valid PDF.")
            diagnostic = "\n".join(
                line for line in diagnostic.splitlines()
                if not line.startswith("asciidoctor: INFO: ")
                or line.startswith("asciidoctor: INFO: possible invalid reference: ")
            )
            return RenderedPdf(pdf, diagnostic)


class PreviewServer(ThreadingHTTPServer):
    def __init__(self, port, dist, profile):
        self.profile = profile
        self.start_token = secrets.token_urlsafe(32) if profile.desktop else None
        self.session = secrets.token_urlsafe(32) if profile.desktop else None
        self.start_lock = Lock()
        self.diagram_render_lock = Lock()
        self.math_render_lock = Lock()
        # Undo and redo can redraw the same equation before its first SVG
        # arrives. Reuse the last successful conversion under the lock so
        # queued requests don't each launch a fresh Ruby process.
        self.render_equation = lru_cache(maxsize=1)(profile.render_equation)
        self.render_lock = Lock()
        self.project_file_lock = Lock()
        super().__init__(("127.0.0.1", port), partial(PreviewHandler, directory=str(dist)))


class PreviewHandler(SimpleHTTPRequestHandler):
    # Windows registry associations can give .js a non-module MIME type.
    extensions_map = {**SimpleHTTPRequestHandler.extensions_map,
                      ".wasm": "application/wasm", ".js": "text/javascript"}

    def setup(self):
        self.request.settimeout(15)
        super().setup()

    def log_message(self, fmt, *args):
        if not self.server.session:
            super().log_message(fmt, *args)

    def parse_request(self):
        if not super().parse_request():
            return False
        if not self.server.session:
            return True
        # A fresh app session uses a random port. Only the launching webview
        # receives the one-time URL through the private startup pipe.
        if not self.valid_host() or not self.valid_origin():
            self.send_error(HTTPStatus.FORBIDDEN)
            return False
        cookie = f"ade_{self.server.server_port}={self.server.session}"
        with self.server.start_lock:
            key = self.server.start_token
            if key and self.command == "GET" and self.path == "/_start/" + key:
                self.server.start_token = None
                self.send_response(HTTPStatus.SEE_OTHER)
                self.send_header("Location", "/")
                self.send_header("Set-Cookie", cookie + "; Path=/; HttpOnly; SameSite=Strict")
                self.send_header("Cache-Control", "no-store")
                self.send_header("Referrer-Policy", "no-referrer")
                self.end_headers()
                return False
        if any(value.strip() == cookie for value in self.headers.get("Cookie", "").split(";")):
            return True
        self.send_error(HTTPStatus.FORBIDDEN)
        return False

    def valid_host(self):
        port = self.server.server_port
        loopback_hosts = {f"127.0.0.1:{port}", f"localhost:{port}"}
        if port == 80:
            loopback_hosts.update(("127.0.0.1", "localhost"))
        return self.headers.get("Host", "").lower() in loopback_hosts

    def valid_origin(self):
        origin = self.headers.get("Origin")
        site = self.headers.get("Sec-Fetch-Site")
        return ((origin is None or origin == f"http://{self.headers.get('Host')}")
                and site in (None, "same-origin", "none"))

    def begin_payload(self, status, content_type, length, *, sandbox=False, extra_headers=()):
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(length))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Cross-Origin-Resource-Policy", "same-origin")
        if sandbox:
            self.send_header("Content-Security-Policy", "sandbox")
        for key, value in extra_headers:
            self.send_header(key, value)
        self.end_headers()

    def send_payload(self, status, content_type, payload, *, extra_headers=()):
        self.begin_payload(status, content_type, len(payload), extra_headers=extra_headers)
        if self.command != "HEAD":
            try:
                self.wfile.write(payload)
            except (ConnectionError, TimeoutError):
                pass  # The browser can close or refresh during a conversion.

    def send_json(self, status, payload):
        self.send_payload(status, "application/json", json.dumps(payload).encode("utf-8"))

    def reject(self, status, message):
        self.send_json(status, {"error": message})

    def api_request(self):
        if not self.valid_host() or not self.valid_origin():
            self.reject(HTTPStatus.FORBIDDEN, "Project services are available only on the local editor origin.")
            return False
        return True

    def serve_asset(self, method):
        if not self.valid_host():
            self.send_error(HTTPStatus.FORBIDDEN)
            return
        dist = Path(self.directory)
        try:
            path = Path(self.translate_path(self.path)).resolve()
            if path == dist:
                path = (dist / "index.html").resolve()
            # Only the local host advertises a project. A static copy of the
            # same build can run without probing any server for a workspace.
            if path == dist / "index.html":
                html = re.sub(rb"<head(?:\s[^>]*)?>", lambda match: match[0] + b"\n  " + PROJECT_META,
                              path.read_bytes(), count=1, flags=re.IGNORECASE)
                self.send_payload(HTTPStatus.OK, "text/html; charset=utf-8", html)
                return
        except (OSError, RuntimeError, ValueError):
            self.send_error(HTTPStatus.NOT_FOUND)
            return
        # The static root is only the compiled editor, including across symlinks.
        if not path.is_relative_to(dist):
            self.send_error(HTTPStatus.NOT_FOUND)
            return
        method()

    def serve_project_asset(self, request_path):
        if not self.valid_host() or not self.valid_origin():
            self.send_error(HTTPStatus.FORBIDDEN)
            return
        root = self.server.profile.root
        try:
            decoded = unquote(request_path.removeprefix(PROJECT_ASSETS_PATH), errors="strict")
            if (not decoded.isprintable() or "\\" in decoded
                    or any(part in ("", ".", "..") for part in decoded.split("/"))):
                raise ValueError("Invalid project asset path")
            if WINDOWS_PROJECT_FILES:
                *parents, name = project_path_parts(decoded)
                extension = Path(name).suffix.lower()
                content_type = PROJECT_CONTENT_TYPES.get(extension)
                if content_type is None:
                    raise ValueError("Invalid project asset file")
                with self.server.profile.project_directory(parents) as directory:
                    asset = open_windows_project_file(directory / name)
            else:
                relative = Path(decoded)
                path = (root / relative).resolve(strict=True)
                extension = path.suffix.lower()
                content_type = PROJECT_CONTENT_TYPES.get(extension)
                if (relative.suffix.lower() not in PROJECT_CONTENT_TYPES or content_type is None
                        or not path.is_relative_to(root) or not path.is_file()):
                    raise ValueError("Invalid project asset file")
                asset = path.open("rb")
        except (OSError, RuntimeError, ValueError):
            self.send_error(HTTPStatus.NOT_FOUND)
            return

        with asset:
            length = os.fstat(asset.fileno()).st_size
            headers = []
            offset = 0
            count = length
            status = HTTPStatus.OK
            if extension in MEDIA_CONTENT_TYPES:
                headers.append(("Accept-Ranges", "bytes"))
                requested_ranges = self.headers.get_all("Range", [])
                if self.command == "GET" and len(requested_ranges) == 1 and "If-Range" not in self.headers:
                    try:
                        requested = byte_range(requested_ranges[0], length)
                    except ValueError:
                        headers.append(("Content-Range", f"bytes */{length}"))
                        self.begin_payload(HTTPStatus.REQUESTED_RANGE_NOT_SATISFIABLE, content_type, 0,
                                           sandbox=True, extra_headers=headers)
                        return
                    if requested is not None:
                        offset, end = requested
                        count = end - offset + 1
                        status = HTTPStatus.PARTIAL_CONTENT
                        headers.append(("Content-Range", f"bytes {offset}-{end}/{length}"))
            # Browsers can navigate to SVGs as well as display them as images.
            self.begin_payload(status, content_type, count, sandbox=True, extra_headers=headers)
            if self.command != "HEAD":
                try:
                    asset.seek(offset)
                    while count:
                        chunk = asset.read(min(count, TRANSFER_CHUNK_BYTES))
                        if not chunk:
                            break
                        self.wfile.write(chunk)
                        count -= len(chunk)
                except (ConnectionError, TimeoutError):
                    pass

    def list_directory(self, path):
        self.send_error(HTTPStatus.NOT_FOUND)
        return None

    def provide_document(self, asset_handler):
        request_path, _, query = self.path.partition("?")
        if request_path.startswith(PROJECT_ASSETS_PATH):
            self.serve_project_asset(request_path)
            return
        if request_path == PROJECT_FILES_PATH:
            self.provide_project_files(query)
            return
        if request_path == PROJECT_RESOURCE_PATH:
            self.provide_project_resource(query)
            return
        if request_path not in (PROJECT_PATH, API_PATH):
            self.serve_asset(asset_handler)
            return
        if not self.api_request():
            return
        profile = self.server.profile
        if request_path == API_PATH and not profile.pdf_preview:
            self.reject(HTTPStatus.NOT_FOUND, "PDF preview is disabled for this project.")
            return
        included = None
        if query:
            try:
                selection = parse_qs(query, keep_blank_values=True, max_num_fields=2, errors="strict")
                if (selection.keys() != {"from", "include"}
                        or any(len(values) != 1 for values in selection.values())):
                    raise ValueError
            except ValueError:
                self.reject(HTTPStatus.BAD_REQUEST, "Choose one included file from a project document.")
                return
            try:
                included = profile.included_file(selection["from"][0], selection["include"][0])
            except (OSError, ValueError):
                self.reject(HTTPStatus.NOT_FOUND, "The include is not an available project AsciiDoc file.")
                return
        try:
            load = profile.project_document if request_path == PROJECT_PATH else profile.initial_document
            self.send_json(HTTPStatus.OK, load(included))
        except (OSError, ValueError):
            self.reject(HTTPStatus.NOT_FOUND, "The include is not an available project AsciiDoc file.")
        except PreviewError as error:
            self.reject(HTTPStatus.UNPROCESSABLE_ENTITY, str(error))

    def provide_project_files(self, query):
        if not self.api_request():
            return
        try:
            selection = parse_qs(query, keep_blank_values=True, max_num_fields=3, errors="strict")
            documents = selection.pop("documents", None)
            resources = selection.pop("resources", None)
            images = selection.pop("images", None)
            artwork = selection.pop("artwork", None)
            media = selection.pop("media", None)
            if ((documents is not None and documents != ["true"])
                    or (resources is not None and resources != ["true"])
                    or (images is not None and images != ["true"])
                    or (artwork is not None and artwork != ["true"])
                    or (media is not None and media not in (["audio"], ["video"]))
                    or selection.keys() != {"from", "folder"}
                    or any(len(values) != 1 for values in selection.values())):
                raise ValueError
        except ValueError:
            self.reject(HTTPStatus.BAD_REQUEST, "Choose one folder from a project document.")
            return
        if documents is None and images is None and artwork is None and media is None and not self.project_editing():
            return
        try:
            files = self.server.profile.project_files(
                selection["from"][0], selection["folder"][0],
                resources=resources is not None, images=images is not None, artwork=artwork is not None,
                media=media[0] if media else None,
            )
        except (OSError, ValueError):
            self.reject(HTTPStatus.NOT_FOUND, "This project folder is unavailable.")
        else:
            self.send_json(HTTPStatus.OK, files)

    def provide_project_resource(self, query):
        if not self.api_request():
            return
        try:
            selection = parse_qs(query, keep_blank_values=True, max_num_fields=2, errors="strict")
            if selection.keys() != {"from", "include"} or any(len(values) != 1 for values in selection.values()):
                raise ValueError
        except ValueError:
            self.reject(HTTPStatus.BAD_REQUEST, "Choose one included file from a project document.")
            return
        try:
            resource = self.server.profile.project_resource(selection["from"][0], selection["include"][0])
        except (OSError, ValueError):
            self.reject(HTTPStatus.NOT_FOUND, "This included project file is unavailable.")
        except PreviewError as error:
            self.reject(HTTPStatus.UNPROCESSABLE_ENTITY, str(error))
        else:
            self.send_json(HTTPStatus.OK, resource)

    def do_GET(self):
        self.provide_document(super().do_GET)

    def do_HEAD(self):
        self.provide_document(super().do_HEAD)

    def read_request_body(self, size):
        # Grow with the bytes received, independent of the claimed length.
        body = bytearray()
        while len(body) < size:
            chunk = self.rfile.read(min(size - len(body), TRANSFER_CHUNK_BYTES))
            if not chunk:
                raise ValueError("Incomplete request body")
            body.extend(chunk)
        return body

    def project_editing(self):
        if not self.server.profile.edit_project_files:
            self.reject(HTTPStatus.FORBIDDEN, "Editing project files is disabled for this project.")
            return False
        return True

    def source_request(self, allowed, required):
        if self.headers.get_content_type() != "application/json":
            self.reject(HTTPStatus.UNSUPPORTED_MEDIA_TYPE, "Send AsciiDoc source as JSON.")
            return
        try:
            size = int(self.headers.get("Content-Length", ""))
        except ValueError:
            self.reject(HTTPStatus.LENGTH_REQUIRED, "A source request length is required.")
            return
        try:
            payload = json.loads(self.read_request_body(size))
            if (not isinstance(payload, dict) or not required <= payload.keys()
                    or not payload.keys() <= allowed):
                raise ValueError
            if not isinstance(payload["source"], str):
                raise ValueError
            source = payload["source"].encode("utf-8")
        except (ValueError, RecursionError, TimeoutError):
            self.reject(HTTPStatus.BAD_REQUEST, "Send a JSON object with UTF-8 source text.")
            return
        payload["source"] = source
        return payload

    def save_writer_template(self):
        if not self.server.profile.writer_directory:
            self.reject(HTTPStatus.FORBIDDEN, "Saving template copies is disabled.")
            return
        try:
            if self.headers.get_content_type() != "application/json":
                raise ValueError("Send a JSON template request.")
            length = int(self.headers.get("Content-Length", ""))
            if not 0 < length <= 32768:
                raise ValueError("Invalid template request size.")
            data = json.loads(self.read_request_body(length))
            if not isinstance(data, dict) or set(data) != {"base", "label", "values"}:
                raise ValueError("Choose a template, its name and layout.")
            with self.server.project_file_lock:
                profile = self.server.profile
                work = profile.working_directory or profile.root
                template = writer_templates.save_copy(profile.writer_directory, work, profile.templates,
                                                       data["label"], data["base"], data["values"])
                template, = load_template_metadata((template,), work, ruby=profile.ruby)
                self.server.profile = replace(profile, templates=(*profile.templates, template))
        except (ValueError, UnicodeError) as error:
            self.reject(HTTPStatus.BAD_REQUEST, str(error))
            return
        except OSError:
            self.reject(HTTPStatus.INTERNAL_SERVER_ERROR, "The template library is not writable.")
            return
        self.send_json(HTTPStatus.CREATED, template.payload())

    def proof_context(self, payload):
        # A document selected in the project browser supplies a base directory
        # for proofing. It never grants write access. Keep the legacy writable
        # file selector subject to its original permission check.
        if "projectDocument" in payload and "file" in payload:
            self.reject(HTTPStatus.BAD_REQUEST, "Choose only one project document for this preview.")
            return
        if "file" in payload and not self.project_editing():
            return
        try:
            document = validate_draft_filename(payload["document"]) if "document" in payload else None
        except ValueError as error:
            self.reject(HTTPStatus.BAD_REQUEST, str(error))
            return
        profile = self.server.profile
        if "projectDocument" in payload or "file" in payload:
            selected = payload["projectDocument"] if "projectDocument" in payload else payload["file"]
            try:
                profile = profile.existing_project_profile(selected)
            except (OSError, ValueError):
                self.reject(HTTPStatus.NOT_FOUND, "The project file for this preview is no longer available.")
                return
        return profile, document

    def do_POST(self):
        path = self.path.partition("?")[0]
        if self.server.profile.desktop and path in ("/api/ui-language/sv", "/api/ui-language/en"):
            if not self.api_request():
                return
            # The native host reads only these two exact messages after the startup URL.
            print("language " + path.rsplit("/", 1)[1], flush=True)
            self.send_json(HTTPStatus.OK, {})
            return
        if path not in (API_PATH, DIAGRAM_PATH, MATH_PATH, LEGACY_TITLE_PATH, TEMPLATE_PATH):
            self.reject(HTTPStatus.NOT_FOUND, "PDF preview endpoint not found.")
            return
        if not self.api_request():
            return
        if not self.server.profile.pdf_preview:
            self.reject(HTTPStatus.NOT_FOUND, "PDF preview is disabled for this project.")
            return
        if path == TEMPLATE_PATH:
            self.save_writer_template()
            return
        if path == DIAGRAM_PATH:
            self.provide_diagram()
            return
        if path == MATH_PATH:
            self.provide_equation()
            return
        if path == LEGACY_TITLE_PATH:
            self.provide_legacy_title()
            return
        payload = self.source_request({"source", "document", "file", "projectDocument", "variant"}, {"source"})
        if payload is None:
            return
        context = self.proof_context(payload)
        if context is None:
            return
        profile, document = context
        source = payload["source"]
        try:
            variant = preview_variant_arguments(source, payload.get("variant", []))
        except ValueError as error:
            self.reject(HTTPStatus.BAD_REQUEST, str(error))
            return
        del payload
        if not self.server.render_lock.acquire(timeout=PDF_RENDER_TIMEOUT):
            self.reject(HTTPStatus.SERVICE_UNAVAILABLE, "Timed out waiting for the current PDF preview to finish.")
            return
        try:
            pdf = profile.render(source, document, variant)
        except PreviewError as error:
            self.reject(HTTPStatus.UNPROCESSABLE_ENTITY, str(error))
            return
        except OSError as error:
            self.reject(HTTPStatus.INTERNAL_SERVER_ERROR, f"Could not read the generated PDF. {error}")
            return
        finally:
            self.server.render_lock.release()
        self.send_payload(HTTPStatus.OK, "application/pdf", pdf.data, extra_headers=pdf.headers())

    def provide_legacy_title(self):
        payload = self.source_request({"source", "document", "file", "projectDocument", "scope"}, {"source"})
        if payload is None:
            return
        scope = payload.get("scope")
        if scope not in (None, "headings"):
            self.reject(HTTPStatus.BAD_REQUEST, "Choose a supported legacy heading check.")
            return
        context = self.proof_context(payload)
        if context is None:
            return
        profile, document = context
        if not self.server.render_lock.acquire(timeout=RENDER_TIMEOUT):
            self.reject(HTTPStatus.SERVICE_UNAVAILABLE, "Timed out waiting for the publisher to check the document title.")
            return
        try:
            proof = prove_legacy_title(profile, payload["source"], document, sections=scope == "headings")
        except (OSError, PreviewError) as error:
            self.reject(HTTPStatus.UNPROCESSABLE_ENTITY, str(error))
            return
        finally:
            self.server.render_lock.release()
        self.send_json(HTTPStatus.OK, proof)

    def provide_diagram(self):
        profile = self.server.profile
        if not profile.diagram_preview:
            self.reject(HTTPStatus.NOT_FOUND, "Diagram preview is disabled for this publishing profile.")
            return
        payload = self.source_request({"source", "kind"}, {"source"})
        if payload is None:
            return
        kind = payload.get("kind", "plantuml")
        if kind == "graphviz":
            if not profile.graphviz_preview:
                self.reject(HTTPStatus.NOT_FOUND, "Graphviz is disabled for this publishing profile.")
                return
            valid = valid_graphviz_script
        elif kind == "plantuml":
            valid = valid_sequence_script
        else:
            self.reject(HTTPStatus.BAD_REQUEST, "Choose a diagram kind supported by the visual editor.")
            return
        if not valid(payload["source"]):
            self.reject(HTTPStatus.BAD_REQUEST, "The diagram is outside the visual editor's format.")
            return
        try:
            with self.server.diagram_render_lock:
                image = (profile.render_sequence(payload["source"]) if kind == "plantuml"
                         else profile.render_diagram(payload["source"], kind))
        except (OSError, PreviewError) as error:
            self.reject(HTTPStatus.UNPROCESSABLE_ENTITY, str(error))
            return
        self.send_json(HTTPStatus.OK, {"image": image})

    def provide_equation(self):
        profile = self.server.profile
        if not profile.mathematical_preview:
            self.reject(HTTPStatus.NOT_FOUND, "Equation preview is disabled for this publishing profile.")
            return
        fields = {"source", "notation", "layout"}
        payload = self.source_request(fields, fields)
        if payload is None:
            return
        source, notation, layout = (payload[key] for key in ("source", "notation", "layout"))
        if not source.strip() or notation not in ("asciimath", "latexmath") or layout not in ("inline", "display"):
            self.reject(HTTPStatus.BAD_REQUEST, "Send an equation with AsciiMath or LaTeX notation.")
            return
        try:
            with self.server.math_render_lock:
                image = self.server.render_equation(source, notation, layout)
        except (OSError, PreviewError) as error:
            self.reject(HTTPStatus.UNPROCESSABLE_ENTITY, str(error))
            return
        self.send_json(HTTPStatus.OK, {"image": image})

    def do_PUT(self):
        if self.path != PROJECT_FILE_PATH:
            self.reject(HTTPStatus.NOT_FOUND, "Project file endpoint not found.")
            return
        if not self.api_request() or not self.project_editing():
            return
        fields = {"document", "revision", "source"}
        payload = self.source_request(fields, fields)
        if payload is None:
            return
        revision = payload["revision"]
        if (not isinstance(revision, str) or len(revision) != 64
                or any(character not in "0123456789abcdef" for character in revision)):
            self.reject(HTTPStatus.BAD_REQUEST, "Reopen the project file to obtain its current revision.")
            return
        try:
            with self.server.project_file_lock:
                revision = self.server.profile.save_project_file(payload["document"], revision, payload["source"])
        except ProjectConflict as error:
            self.reject(HTTPStatus.CONFLICT, str(error))
            return
        except (FileNotFoundError, NotADirectoryError, ValueError):
            self.reject(HTTPStatus.NOT_FOUND, "The file is no longer an available project AsciiDoc file.")
            return
        except OSError as error:
            if error.errno == errno.ELOOP:
                self.reject(HTTPStatus.NOT_FOUND, "The file is no longer an available project AsciiDoc file.")
            else:
                self.reject(HTTPStatus.INTERNAL_SERVER_ERROR, f"Could not save the project file. {error.strerror}.")
            return
        self.send_json(HTTPStatus.OK, {"revision": revision})


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--project-root", type=Path, required=True)
    parser.add_argument("--document", type=Path, required=True, help="entry path relative to the project root")
    parser.add_argument("--dist", type=Path, default=Path("dist"), help="compiled Trunk site directory")
    parser.add_argument("--port", type=int, default=8081)
    parser.add_argument("--edit-project-files", action="store_true",
                        help="enable saving changes to existing AsciiDoc files in the local project")
    parser.add_argument("--no-pdf", action="store_true",
                        help="serve the project without a converter and ignore publishing options")
    parser.add_argument("--asciidoctor-pdf", default="asciidoctor-pdf", help="publishing converter executable")
    parser.add_argument("--ruby", help="Ruby executable for a portable Asciidoctor PDF script")
    parser.add_argument("--desktop", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--theme", help="Asciidoctor PDF theme name or path")
    parser.add_argument("--themes-dir", help="value for pdf-themesdir")
    parser.add_argument("--fonts-dir", help="value for pdf-fontsdir")
    parser.add_argument("--safe-mode", choices=("unsafe", "safe", "server", "secure"), default="unsafe")
    parser.add_argument("--attribute", "-a", action="append", default=[], help="publishing attribute, repeatable")
    parser.add_argument("--require", "-r", action="append", default=[],
                        help="publishing extension library, repeatable")
    parser.add_argument("--working-directory", type=Path, help="converter working directory (defaults to project root)")
    parser.add_argument("--templates", type=Path, help="JSON array of configured document templates")
    parser.add_argument("--template-directory", type=Path, action="append", default=[],
                        help="directory of selectable Asciidoctor PDF themes, repeatable")
    parser.add_argument("--writer-templates", type=Path,
                        help="enable saving new PDF theme copies in a separate library directory")
    args = parser.parse_args(argv)

    root = args.project_root.resolve()
    document = Path(os.path.abspath(root / args.document))
    dist = args.dist.resolve()
    if not root.is_dir() or args.document.is_absolute() or not document.resolve().is_relative_to(root) or not document.is_file():
        parser.error("--document must name a file within --project-root")
    if not (dist / "index.html").is_file():
        parser.error("--dist must contain the compiled editor. Run trunk build first.")
    if not 0 <= args.port <= 65535:
        parser.error("--port must be between 0 and 65535")

    if args.no_pdf:
        profile = Profile(root, document, edit_project_files=args.edit_project_files, desktop=args.desktop)
    else:
        profile = publishing_profile(parser, args, root, document, dist)
    with PreviewServer(args.port, dist, profile) as server:
        url = f"http://127.0.0.1:{server.server_port}/"
        if profile.desktop:
            # The child exits on EOF even if the native app crashes. Read the
            # raw pipe so interpreter shutdown doesn't contend with stdin.
            def watch_parent():
                try:
                    os.read(sys.stdin.fileno(), 1)
                finally:
                    server.shutdown()
            Thread(target=watch_parent, daemon=True).start()
            print(f"{url}_start/{server.start_token}", flush=True)
            server.serve_forever(poll_interval=0.1)
            return
        # Older launchers still discover the editor through this alias.
        legacy = f" (legacy URL {url}?pdf-preview)" if profile.pdf_preview else ""
        print(f"Project {root.name}, {profile.relative_document} at {url}{legacy}", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


def publishing_profile(parser, args, root, document, dist):
    working_directory = args.working_directory.resolve() if args.working_directory else root
    if args.ruby:
        if not Path(args.ruby).is_file():
            parser.error("The publishing Ruby runtime is unavailable.")
        executable = args.asciidoctor_pdf if Path(args.asciidoctor_pdf).is_file() else None
    else:
        executable = shutil.which(args.asciidoctor_pdf)
    if not working_directory.is_dir():
        parser.error("--working-directory must name an existing directory")
    if not executable:
        parser.error("Asciidoctor PDF executable not found. Set --asciidoctor-pdf or use --no-pdf.")

    try:
        templates = load_template_metadata(
            load_templates(args.templates, args.template_directory, working_directory), working_directory, args.ruby
        )
        writer_directory = None
        if args.writer_templates:
            writer_directory = args.writer_templates.resolve()
            if (writer_directory.is_relative_to(dist) or
                    any(writer_directory == path.resolve() for path in args.template_directory)):
                parser.error("Use a separate folder for writer template copies.")
            if not args.desktop:
                writer_directory.mkdir(parents=True, exist_ok=True)
            elif not writer_directory.is_relative_to(root) or args.writer_templates.is_symlink():
                parser.error("Choose a template copy folder inside the project.")
            templates = tuple(replace(t, writer_base=t.id) if t.theme and not t.diagnostic else t
                              for t in templates)
            copies = tuple(writer_templates.restore_copies(writer_directory, working_directory, templates))
            templates += load_template_metadata(copies, working_directory, args.ruby)
        fixed_styles = ()
        fixed_running_fields = ()
        if args.theme is not None:
            fixed = Template("publishing-theme", "Publishing theme", theme=args.theme, themesdir=args.themes_dir)
            fixed = load_template_metadata((fixed,), working_directory, args.ruby)[0]
            fixed_styles = fixed.styles or ()
            fixed_running_fields = fixed.running_fields or ()
        return Profile(root, document, os.path.abspath(executable), args.theme, args.themes_dir,
                       args.fonts_dir, args.safe_mode, tuple(args.attribute), working_directory,
                       templates, libraries=tuple(args.require),
                       edit_project_files=args.edit_project_files, fixed_styles=fixed_styles,
                       fixed_running_fields=fixed_running_fields, writer_directory=writer_directory,
                       ruby=args.ruby, desktop=args.desktop)
    except (OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--portable"]:
        from desktop_project import arguments
        main(arguments(Path(__file__).resolve().parents[1], sys.argv[2:]))
    else:
        main()
