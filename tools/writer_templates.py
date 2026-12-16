"""Generate ordinary Asciidoctor PDF themes from bounded visual choices.

A copy always extends an installed theme. Its filename, inheritance and
directory are selected by the service, never supplied by a document.
"""

from dataclasses import replace
import hashlib
import json
import os
from pathlib import Path
import re
import tempfile


def choices(*pairs):
    return {str(value): label for value, label in pairs}


start = choices(("title", "Title page"), ("toc", "Contents"), ("after-toc", "After contents"),
                ("body", "First body page"))
align = choices(("left", "Left"), ("center", "Center"), ("right", "Right"))
zone = choices(("none", "Leave blank"), ("{document-title}", "Document title"),
               ("{chapter-title}", "Chapter title"), ("{section-title}", "Section title"),
               ("{author}", "Author"), ("{revnumber}", "Revision"),
               ("{page-number}", "Page number"), ("{page-number} / {page-count}", "Page and total"))
widths = choices((0, "None"), (0.5, "Fine"), (1, "Medium"), (2, "Thick"))
colors = choices(("000000", "Black"), ("FFFFFF", "White"), ("555555", "Gray"),
                 ("183A63", "Navy"), ("A22B1B", "Dark red"), ("00695C", "Teal"))
options = {
    "Page layout": {
        "page-columns": ("Text columns", choices((1, "One"), (2, "Two"), (3, "Three"))),
        "page-column-gap": ("Column gap", choices(*[(f"{n}mm", f"{n} mm") for n in (3, 5, 8, 10, 12)])),
        "page-numbering-start-at": ("Begin numbering at", {"cover": "Front cover", **start}),
        "running-content-start-at": ("Show headers and footers from", start),
        "page-background-color": ("Paper color", colors),
    },
    "Title page": {
        "title-page-text-align": ("Title alignment", align),
        "title-page-title-top": ("Title position from top", choices(*[(f"{n}%", f"{n}%") for n in range(5, 100, 5)])),
        "title-page-title-font-color": ("Title color", colors),
        "title-page-title-font-size": ("Title size", choices(*[(n, f"{n} pt") for n in (16, 20, 24, 28, 32, 36, 40)])),
        "title-page-logo-align": ("Logo alignment", align),
    },
    "Figures and tables": {
        "image-align": ("Figure alignment", align),
        "image-border-width": ("Figure frame", widths),
        "image-border-color": ("Frame color", colors),
        "image-caption-end": ("Figure caption", {"top": "Above", "bottom": "Below"}),
        "table-border-width": ("Table border", widths),
        "table-grid-width": ("Table grid", widths),
        "table-border-color": ("Table border color", colors),
        "table-grid-color": ("Table grid color", colors),
        "table-head-background-color": ("Header row background", colors),
        "table-head-font-color": ("Header row text", colors),
    },
}
for area in ("header", "footer"):
    fields = options[area.title()] = {
        f"{area}-height": (area.title() + " height", choices(*[(f"{n}mm", f"{n} mm") for n in (8, 10, 12, 15, 20)])),
    }
    for side, page in (("recto", "Right page"), ("verso", "Left page")):
        for location in ("left", "center", "right"):
            fields[f"{area}-{side}-{location}-content"] = (f"{page} · {location}", zone)


def template_options():
    return [{"section": section, "key": key, "label": label,
             "choices": [{"value": value, "label": name} for value, name in values.items()]}
            for section, fields in options.items() for key, (label, values) in fields.items()]


def template_copy(directory, working_directory, templates, label, base, values):
    """Return filename, content and matching project catalog record."""
    parent = next((t for t in templates if t.id == base and t.theme and not t.diagnostic
                   and t.writer_base == t.id), None)
    if parent is None:
        raise ValueError("Choose an available publishing template.")
    if not isinstance(label, str) or not label.strip() or len(label) > 100 or not label.isprintable():
        raise ValueError("Enter a template name of up to 100 characters.")
    if not isinstance(values, dict) or not values:
        raise ValueError("Choose at least one change to the original template.")
    allowed = {key: values for fields in options.values() for key, (_, values) in fields.items()}
    # A relative "./" in an extends entry is resolved beside the child file.
    # Instead, preserve the original publisher's asset root explicitly.
    themesdir = parent.themesdir
    inherited = parent.theme
    if not themesdir and inherited.endswith(".yml"):
        themesdir = os.path.dirname(inherited) or "."
        inherited = os.path.basename(inherited)
    if inherited.startswith("./"):
        inherited = os.path.normpath(inherited)
    theme = {"extends": inherited}
    for key, value in sorted(values.items()):
        if key not in allowed or not isinstance(value, str) or value not in allowed[key]:
            raise ValueError("Choose a supported template setting.")
        if key.endswith("-content") and value == "none":
            value = ""
        elif value.isdigit() and not key.endswith("-color"):
            value = int(value)
        elif value == "0.5":
            value = 0.5
        theme[key] = value
    label = label.strip()
    slug = re.sub("[^a-z0-9]+", "-", label.lower()).strip("-")[:48] or "layout"
    key = hashlib.sha256(label.casefold().encode()).hexdigest()[:12]
    filename = directory / f"writer-{slug}-{key}.yml"
    # Asciidoctor resolves assets against pdf-themesdir. Keep that directory
    # even when the new file lives in a separate writable template library.
    parent_dir = Path(working_directory) / (themesdir or ".")
    relative = Path(os.path.relpath(filename, parent_dir)).as_posix()
    metadata = {"label": label, "base": base, "values": values}
    content = "# Editor template " + json.dumps(metadata, sort_keys=True) + "\n"
    content += "".join(f"{key}: {json.dumps(value)}\n" for key, value in theme.items())
    template = replace(parent, id="writer:" + key, label=label, theme=relative, themesdir=themesdir,
                       writer_values=values, styles=None, running_fields=None)
    return filename, content.encode(), template


def save_copy(directory, working_directory, templates, label, base, values):
    path, content, template = template_copy(directory, working_directory, templates, label, base, values)
    if "table-head-font-color" in values and values["table-head-font-color"] == values.get("table-head-background-color"):
        raise ValueError("Choose different colors for header row text and background so the headings are visible.")
    if any(t.label.casefold() == template.label.casefold() for t in templates):
        raise ValueError("That name is already in use. Choose another template name.")
    # Publish a complete new file atomically without overwriting even a symlink.
    directory.mkdir(exist_ok=True)
    if directory.is_symlink() or getattr(directory, "is_junction", lambda: False)():
        raise ValueError("The template library must be a local directory.")
    draft = tempfile.NamedTemporaryFile(dir=directory, delete=False)
    try:
        with draft:
            draft.write(content)
            draft.flush()
            os.fsync(draft.fileno())
        try:
            if os.name == "nt":
                os.rename(draft.name, path)  # Windows refuses to replace an existing file.
            else:
                os.link(draft.name, path)
        except FileExistsError as error:
            raise ValueError("That name is already in use. Choose another template name.") from error
    finally:
        Path(draft.name).unlink(missing_ok=True)
    return template


def restore_copies(directory, working_directory, templates):
    """Load only copies that still correspond to an installed base and schema."""
    for path in sorted(directory.glob("writer-*.yml")):
        if path.is_symlink() or not path.is_file() or path.stat().st_size > 32768:
            continue
        data = path.read_bytes()
        if not data.startswith(b"# Editor template "):
            continue
        try:
            metadata = json.loads(data.split(b"\n", 1)[0].removeprefix(b"# Editor template "))
            filename, content, item = template_copy(directory, working_directory, templates,
                                                    metadata["label"], metadata["base"], metadata["values"])
        except (ValueError, KeyError, TypeError):
            continue
        if data == content and path == filename:
            yield item
