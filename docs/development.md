# Build and test AsciiDoc Editor

For a writer testing the desktop app, [build the Windows ZIP](../README.md#build-the-windows-app-with-tauri).
For development, choose the setup that matches what you want to test.
Run the commands below from the repository root on macOS or Linux.

| What you want to test | Where to start |
| --- | --- |
| The Windows package and its project files | [Check a Windows build](#check-a-windows-build) |
| The native desktop window on a Mac | [Run Tauri on macOS](#run-tauri-on-macos) |
| Editing a single document | [Build the web editor](#low-resource-local-checks) |
| Project folders, images and topics in a browser | [Open a local project](#opening-a-local-project) |
| The PDF publisher and its templates | [Preview a publishing theme](#previewing-a-publishing-theme-locally) |
| The JavaScript package | [Build the web package](#build-the-web-package) |

## Check a Windows build

The [packaging command](../tools/build-review.py) runs Trunk, prepares the
publisher and compiles the [Tauri host](../src-tauri/src/main.rs) with its
own Cargo manifest and lockfile. The [runtime script](../tools/windows-runtime.py)
checks download hashes, caches the downloads in `target/runtime-cache/` and
tests PDF generation with a template, nested topics and an image. The ZIP
contains Python 3.14.11, Ruby 3.3.14, Asciidoctor 2.0.26 and Asciidoctor PDF
2.3.28. The first build needs internet access.

Use `--from-dist target/preview` with `--windows` to reuse a current Trunk
build. Rebuild the web editor after changing its code. Keep the entire ZIP
together, including `WebView2Loader.dll` when present. The executable starts
a local service for each open project and finds its files in the adjacent
`runtime` folder.

### Check the example project

First [build the ZIP with CustomerDocumentation](../README.md#include-a-project-in-the-zip)
using the Flush Frame manual. The following check assumes that particular
project and its original text. Install Node.js, Playwright and Chrome as
described in the [browser audit](asciidoc-compatibility.md#browser-audit).
If you installed Playwright in `target/compatibility-tools`, set
`PLAYWRIGHT_MODULE` to the full path of its `node_modules/playwright/index.mjs`.

```sh
python3 tests/compatibility/desktop-review-zip.py
```

The check extracts a temporary copy. With Source closed, it opens every
`.asc` manual directly under `Documents`, checks topics and images, saves a
change in a nested topic and checks that the parent file stayed unchanged.
It previews PDFs with the original template and a customized copy. Set
`PDFTOTEXT` to the path of Poppler's `pdftotext` to check the revised wording
in the PDF. Set `BROWSER_CHANNEL=msedge` to use Edge.

On macOS and Linux this check runs in a browser with the host's Python and
Ruby and the packaged Ruby libraries. For a native Windows check, run
**Actions → Windows writer review → Run workflow** when the [workflow](../.github/workflows/windows-review.yml)
is available in GitHub. It builds with a sample project, moves the extracted
files, checks a topic, an SVG image and a PDF with the Windows runtimes, then
starts the executable and waits for the editor window to show the document
title. A successful run attaches the sample ZIP. Test the actual project
separately on a Windows PC.

## Run Tauri on macOS

This is a local development check. The packaging script produces a Windows
ZIP. To try the native Mac window, install the macOS build tools for Tauri,
stable Rust, Python 3.10+ and Ruby with RubyGems. Make sure `python3` and
`ruby` are on `PATH`. Start with a ZIP you built from this checkout. Extract
it into a fresh folder to reuse its web editor, project service, Ruby
libraries and optional project copy. Run the Mac executable in that folder.

```sh
cargo build --locked --jobs 1 --manifest-path src-tauri/Cargo.toml --target-dir src-tauri/target
work=$(mktemp -d)
unzip -q 'target/review/AsciiDoc Editor Windows x64.zip' -d "$work"
cp src-tauri/target/debug/asciidoc-editor-review "$work/AsciiDoc Editor"
"$work/AsciiDoc Editor"
```

The Mac executable runs the Mac versions of Python and Ruby. Save any work
you want to keep outside the temporary folder. Choosing a project outside
that folder opens its files directly.

## Low-resource local checks

For the web editor, use `nix develop` to load the tools pinned by
[flake.lock](../flake.lock). With direnv you can use `direnv allow` after
checking the repository configuration. Alternatively, install stable Rust,
the `wasm32-unknown-unknown` target, Trunk and the matching `wasm-bindgen-cli`
as described in the [build instructions](../README.md#on-macos-or-linux).
The commands below also need Python 3.10 or later.

```sh
cargo fetch --locked
python3 tools/quiet-build.py test
python3 tools/quiet-build.py build
python3 -B -m unittest discover -s tests -p 'test_*.py'
python3 -m http.server 8080 --bind 127.0.0.1 --directory target/preview
```

The [quiet build helper](../tools/quiet-build.py) runs the Rust library
tests or builds the editor in `target/preview`. It uses cached dependencies,
low priority and one worker. It exits if another copy is running. Stop
independent build watchers and IDE checks if they compete for resources.

The last command serves the [standalone editor](http://127.0.0.1:8080/)
without watching the source tree. Stop it with **Ctrl+C**. For live rebuilds,
run `trunk serve` instead. The standalone page stores drafts in IndexedDB
and can reopen them after a reload. Use **Save .adoc** to keep a file.

To create the single-file browser version and test it offline, run these
commands after the web build. The test needs [Playwright and Chrome](asciidoc-compatibility.md#browser-audit).

```sh
python3 tools/build-review.py --from-dist target/preview
node tests/compatibility/offline-review-workflows.mjs
```

The test opens `target/review/AsciiDoc Editor.html`, edits a list, reloads
the draft, creates a book, adds a paragraph and page break, then saves and
reopens the file in a fresh browser profile.

## Opening a local project

Use the web build from the previous section. This example starts a
read-only project without Ruby or PDF support. Replace the example paths
with your project folder and a manual inside it.

```sh
python3 tools/pdf-preview.py --dist target/preview --no-pdf \
  --project-root /path/to/project --document docs/manual.adoc
```

Open the [project editor](http://127.0.0.1:8081/). Select the project name
to browse its files. Each document opens in a new tab. Use **Save .adoc**
to download a copy. To update existing files in a trusted working copy,
add `--edit-project-files`. The desktop app enables this option automatically.

## Previewing a publishing theme locally

Use a trusted project and the same Asciidoctor PDF installation, fonts and
extensions as your publishing process. The default Asciidoctor setting
(`--safe-mode unsafe`) allows the publisher to read local files. The service
accepts `--safe-mode` if you need a different setting.

Stop any server using port 8081. With `asciidoctor-pdf` on `PATH`, run
the following command for the example project.

```sh
python3 tools/pdf-preview.py --dist target/preview \
  --project-root CustomerDocumentation \
  --document Documents/TEAA0547Y56A1_IM_Flush_Frame_en-GB.asc \
  --working-directory CustomerDocumentation/Documents \
  --template-directory CustomerDocumentation/_themes
```

Open the [project editor](http://127.0.0.1:8081/) and choose **PDF preview**.
The service writes PDFs to a temporary directory. **Publishing warnings**
can identify missing images even if a PDF appears. After fixing the problem,
choose **Refresh PDF**. See [the writer's layout controls](authoring.md#check-the-printed-pages).

### Configure the publisher

For `pdf-preview.py`, `--document` is relative to the project root.
`--working-directory` and `--template-directory` are relative to the folder
where you run the command, or you can use absolute paths. For
`build-review.py`, template folders are relative to the project root.

| Option | When to use it |
| --- | --- |
| `--working-directory` | Set the folder you publish from so relative paths resolve correctly. The service defaults to the project root. The desktop app uses the manual's folder. |
| `--asciidoctor-pdf` | Give the full path to a particular converter executable. |
| `--template-directory` | List YAML themes in the template picker. Repeat for more folders. |
| `--templates` | Supply a JSON file containing an array of templates. Each needs `id` and `label`. Optional fields are `doctype` (`article` or `book`), `theme` and `themesdir`. |
| `--writer-templates` | Allow writers to save new template copies in a separate writable folder. Without this option, the browser's library is read-only. |
| `--theme`, `--themes-dir` | Set a fixed publishing theme or theme directory when you don't offer a template picker. Otherwise the document's own settings apply. |
| `--fonts-dir`, `--attribute`, `--require` | Match the publisher's fonts, attributes and extensions. Repeat the last two options as needed. |

When you choose a project in the desktop app, it looks for `_themes` and
`themes` at the project root and `themes` beside the manual. With a template
folder available, writers can save copies in `.editor-templates`. Each copy
is a YAML theme that inherits from its original. Keep both files and their
relative paths. The editor saves the selected theme and document type as
AsciiDoc attributes.

### Optional publishing extensions

- For sequence diagrams, install Asciidoctor Diagram and PlantUML in the
  publishing environment and pass `--require asciidoctor-diagram`.
- For supported AsciiMath and LaTeX equations, install Asciidoctor
  Mathematical and pass `--require asciidoctor-mathematical --attribute mathematical-format=svg`.
  Without the renderer, writers can still edit the notation.

## Desktop workspace check

Start the [standalone server](#low-resource-local-checks). In another
terminal, run these [Playwright checks](asciidoc-compatibility.md#browser-audit)
with Source hidden.

```sh
node tests/compatibility/workspace-workflows.mjs --url=http://127.0.0.1:8080/
node tests/compatibility/preferences-workflows.mjs --url=http://127.0.0.1:8080/
node tests/compatibility/local-project-workflows.mjs --url=http://127.0.0.1:8080/
node tests/compatibility/hosted-project-workflows.mjs --url=http://127.0.0.1:8080/
```

The first check covers four window sizes, navigation, keyboard controls,
Undo, property panels and embedded toolbars. Add
`--project-url='http://127.0.0.1:8081/'` to the first two commands to check a
multi-file manual with a heading below the visible area. The second check
switches languages and appearance, reloads the editor and compares the
downloaded documents before and after the switch. The remaining checks
cover temporary local projects and projects supplied by a host page.
The [coverage checks](asciidoc-compatibility.md#checking-the-writer-matrix)
can also produce a searchable report of writer workflows.

## Build the web package

Run `nix develop --command ./build-package.sh` or `./build-package.sh` with
the tools on `PATH`. The build needs `wasm-opt` and the exact version of
`wasm-bindgen` in `Cargo.lock`. When updating that version, update the
pin in `Cargo.toml` and the Nix toolchain together. See the [embedding
guide](embedding.md) for examples using the generated `pkg/` files.

The [npm release workflow](../.github/workflows/release.yml) publishes
the web package. It runs on `v*` tags and manual dispatch. For a tag, the
version after `v` must match `Cargo.toml`. Before releasing from a fork,
check the npm package name and repository metadata, and configure npm's
trusted publisher for that repository and `release.yml`. This workflow
is separate from desktop packaging.

## How visual edits work

The editor keeps AsciiDoc text for each file. The HTML renderer marks
blocks with source line numbers. When a writer edits a block in the
preview frame, the editor converts the changed content back to AsciiDoc
and replaces the matching lines in the file's draft. It updates line
numbers below the current block without moving the cursor.

When the editor can't reliably match an edit to the source, it can protect
the block from changes. The [compatibility guide](asciidoc-compatibility.md)
distinguishes what renders, what can be edited and which edits preserve
the surrounding source.
