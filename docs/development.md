# Build and test AsciiDoc Editor

For a writer testing the desktop app, [build the Windows ZIP](../README.md#build-the-windows-app-with-tauri).
For development, choose the setup that matches what you want to test.
Run commands from the repository root. The shell examples use macOS or
Linux. In PowerShell, use `python` for `python3` and put multiline shell
commands on one line without the trailing backslashes.

| What you want to test | Where to start |
| --- | --- |
| The Windows package and its project files | [Check a Windows build](#check-a-windows-build) |
| The native desktop window on a Mac | [Run Tauri on macOS](#run-tauri-on-macos) |
| The Rust editor in a browser | [Build the browser editor](#build-the-browser-editor) |
| The editor without a project | [Run a standalone server](#low-resource-local-checks) |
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

## Build the browser editor

The Rust editor runs as WebAssembly. Trunk compiles it and writes the
HTML, JavaScript and WebAssembly files to `target/preview`. A browser or
the Tauri window loads those files. The project service handles access to
the filesystem and the PDF publisher.

Install stable Rust with rustup, Python 3.10 or later and
[Trunk 0.21.14](https://github.com/trunk-rs/trunk/releases/tag/v0.21.14).
Put `trunk` on `PATH`. On macOS and Linux, `nix develop` also provides
the web build tools. If you already have the version of `wasm-bindgen`
pinned in `Cargo.lock`, skip the `cargo install` step.

```sh
rustup target add wasm32-unknown-unknown
cargo fetch --locked
cargo install wasm-bindgen-cli --version 0.2.127 --locked --jobs 1
```

On macOS or Linux, run the [quiet build helper](../tools/quiet-build.py).
It builds offline with one worker at low priority and exits if another
quiet build is running.

```sh
python3 tools/quiet-build.py build
```

On Windows, use PowerShell.

```powershell
$env:CARGO_BUILD_JOBS = "1"
$env:RAYON_NUM_THREADS = "1"
trunk build --locked --dist target/preview
```

Now [open a project](#opening-a-local-project) or [run a single-file
test](#low-resource-local-checks). After editing Rust or CSS, rerun the
build command and refresh the browser. Run one build at a time.

## Run Tauri on macOS

This builds a native executable for local development. Install the Xcode
Command Line Tools, Python 3.10 or later, and Ruby with RubyGems. Make sure
`python3`, `ruby` and `gem` are on `PATH`. [Build the browser editor](#build-the-browser-editor)
first. You can build the Mac app independently of the Windows package.

From the repository root in zsh or bash, install the PDF publisher once
in the development folder.

```sh
gem install --no-document --install-dir "$PWD/target/tauri-dev/runtime/gems" asciidoctor:2.0.26 asciidoctor-pdf:2.3.28
```

Build the Tauri host, copy the web files and project service next to it,
and start the executable.

```sh
cargo build --locked --jobs 1 --manifest-path src-tauri/Cargo.toml --target-dir src-tauri/target
app="$PWD/target/tauri-dev"
runtime="$app/runtime"
mkdir -p "$runtime/tools" "$runtime/assets" "$runtime/web"
cp tools/{pdf-preview.py,desktop_project.py,writer_templates.py} tools/*.rb "$runtime/tools/"
cp assets/graphviz-*.tsv "$runtime/assets/"
cp -R target/preview/. "$runtime/web/"
cp src-tauri/target/debug/asciidoc-editor-review "$app/AsciiDoc Editor"
"$app/AsciiDoc Editor"
```

Choose the project root and a manual inside it. Saving writes to the
folder you selected. Use **File → Open project…** to open another folder.
Choose **Quit** to stop the app. To launch it again from the repository
root, run `"target/tauri-dev/AsciiDoc Editor"`.

Rebuild and copy the executable after native changes. Rebuild and copy
the web files after editor changes. For changes to the service, copy the
updated scripts and restart the app. The development executable uses
the adjacent `runtime` folder. These steps don't create a Finder bundle
or a signed installer.

## Low-resource local checks

After [building the web files](#build-the-browser-editor), run the tests
and start a single-file server.

```sh
python3 tools/quiet-build.py test
python3 -B -m unittest discover -s tests -p 'test_*.py'
python3 -m http.server 8080 --bind 127.0.0.1 --directory target/preview
```

Open the [standalone editor](http://127.0.0.1:8080/). Use **Save .adoc**
to keep a file. Press **Ctrl+C** in the terminal to stop the server.
For automatic rebuilds during single-file development, you can instead
run `trunk serve --address 127.0.0.1 --port 8080 --locked`. Stop the
watcher before starting another build.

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

After [building the web files](#build-the-browser-editor), run one server
for the whole project. This example enables saves without requiring Ruby.
Replace the folder and manual with your own paths.

```sh
python3 tools/pdf-preview.py --dist target/preview --port 0 \
  --project-root "/path/to/project" --document "docs/manual.adoc" \
  --edit-project-files --no-pdf
```

Open the first URL printed in the terminal. The project name replaces
the logo in the upper left. Click it to browse the folder. Each file opens
in a new tab. Use **Show included content** to expand topic references.

- `--edit-project-files` enables **Save to project** and **Save included
  edits** for existing files. Both Tauri apps pass this option automatically.
  Omit it to try edits in browser drafts without updating the AsciiDoc
  files. **Save .adoc** downloads an individual file in either mode.
- `--no-pdf` skips the publisher. You can save project changes with or
  without PDF preview.
- `--port 0` asks the operating system for a free port. Omit the option for
  8081 or use a fixed port such as `--port 8090` to return to the same
  address. If the port is busy, pick a different one. Tauri chooses a
  free port for each project automatically.
- Save your work and press **Ctrl+C** in the terminal to stop the browser
  service. Restart with different paths to change projects. Browser drafts
  are separate for each hostname and port, including `localhost` and
  `127.0.0.1`. Use the same address to recover a draft.

## Install the PDF publisher

The packaged Windows app already contains the publisher. For browser
development, use the project's publishing environment or install the same
Asciidoctor and Asciidoctor PDF versions with RubyGems. On macOS or Linux
you can reuse the Mac development folder. Skip `gem install` if you already
installed the gems there. Run the exports in each new terminal.

```sh
gem install --no-document --install-dir "$PWD/target/tauri-dev/runtime/gems" asciidoctor:2.0.26 asciidoctor-pdf:2.3.28
export GEM_HOME="$PWD/target/tauri-dev/runtime/gems"
export GEM_PATH="$GEM_HOME"
export PATH="$GEM_HOME/bin:$PATH"
asciidoctor-pdf --version
```

For browser development on Windows with Ruby and RubyGems on `PATH`,
run `gem install --no-document asciidoctor:2.0.26 asciidoctor-pdf:2.3.28`
and check `asciidoctor-pdf --version` in PowerShell.

## Previewing a publishing theme locally

Use a trusted project and the same Asciidoctor PDF installation, fonts and
extensions as your publishing process. The default Asciidoctor setting
(`--safe-mode unsafe`) allows the publisher to read local files. The service
accepts `--safe-mode` if you need a different setting.

This example opens an editable project with templates and PDF preview.
Use `--port 0` if 8081 is busy.

```sh
python3 tools/pdf-preview.py --dist target/preview --port 8081 \
  --project-root CustomerDocumentation \
  --document Documents/TEAA0547Y56A1_IM_Flush_Frame_en-GB.asc \
  --edit-project-files \
  --working-directory CustomerDocumentation/Documents \
  --template-directory CustomerDocumentation/_themes \
  --writer-templates CustomerDocumentation/.editor-templates
```

Open the printed URL and choose **PDF preview**. The project service writes
PDFs to a temporary directory. **Publishing warnings** can identify missing
images even if a PDF appears. After fixing the problem, choose **Refresh
PDF**. The Swedish writing guide explains how to
[check the page layout](authoring.md#kontrollera-sidlayouten-i-pdf).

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
