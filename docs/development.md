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

The [`cargo review --windows`](../tools/review/src/main.rs) command runs Trunk, prepares the
publisher and compiles the [Tauri host](../src-tauri/src/main.rs) with its
own Cargo manifest and lockfile. The [publisher setup](../tools/review/src/publisher.rs)
checks download hashes, caches the downloads in `target/runtime-cache/` and
tests PDF generation with a template, nested topics and an image. The ZIP
contains Ruby 3.3.14, Asciidoctor 2.0.26 and Asciidoctor PDF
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
cargo build --manifest-path service/Cargo.toml --locked --example desktop_check -j 1
python3 tests/compatibility/desktop-review-zip.py
```

The check extracts a temporary copy. With Source closed, it opens every
`.asc` manual directly under `Documents`, checks topics and images, saves a
change in a nested topic and checks that the parent file stayed unchanged.
It previews PDFs with the original template and a customized copy. Set
`PDFTOTEXT` to the path of Poppler's `pdftotext` to check the revised wording
in the PDF. Set `BROWSER_CHANNEL=msedge` to use Edge.

The test harness launches the same Rust library as Tauri. On macOS and
Linux it uses the host's Ruby and the packaged Ruby libraries. For a native Windows check, run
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

Install stable Rust with rustup and
[Trunk 0.21.14](https://github.com/trunk-rs/trunk/releases/tag/v0.21.14).
Put `trunk` on `PATH`. On macOS and Linux, `nix develop` also provides
the web build tools. If you already have the version of `wasm-bindgen`
pinned in `Cargo.lock`, skip the `cargo install` step.

```sh
rustup target add wasm32-unknown-unknown
cargo fetch --locked
cargo install wasm-bindgen-cli --version 0.2.127 --locked --jobs 1
```

On macOS or Linux, run the following command.

```sh
CARGO_BUILD_JOBS=1 RAYON_NUM_THREADS=1 trunk build --locked --dist target/preview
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
Command Line Tools and Ruby with RubyGems. Make sure
`ruby` and `gem` are on `PATH`. [Build the browser editor](#build-the-browser-editor)
first. You can build the Mac app independently of the Windows package.

From the repository root in zsh or bash, install the PDF publisher once
in the development folder.

```sh
gem install --no-document --install-dir "$PWD/target/tauri-dev/runtime/gems" asciidoctor:2.0.26 asciidoctor-pdf:2.3.28
```

Build the Tauri host, copy the web files next to it,
and start the executable.

```sh
cargo build --locked --jobs 1 --manifest-path src-tauri/Cargo.toml --target-dir src-tauri/target
app="$PWD/target/tauri-dev"
runtime="$app/runtime"
mkdir -p "$runtime/web"
cp -R target/preview/. "$runtime/web/"
cp src-tauri/target/debug/asciidoc-editor-review "$app/AsciiDoc Editor"
"$app/AsciiDoc Editor"
```

Choose the project root and a manual inside it. Saving writes to the
folder you selected. Use **File → Open project…** to open another folder.
Choose **Quit** to stop the app. To launch it again from the repository
root, run `"target/tauri-dev/AsciiDoc Editor"`.

Rebuild and copy the executable after changing Tauri, the Rust project
service or its embedded Ruby helpers. Rebuild and copy the web files
after editor changes. The development executable uses
the adjacent `runtime` folder. These steps don't create a Finder bundle
or a signed installer.

## Low-resource local checks

After [building the web files](#build-the-browser-editor), run the tests
and start the standalone server only for browser tests. Stop any running
project service first. For normal use, [open a project](#opening-a-local-project)
directly. The project service also serves the editor.

```sh
cargo test --locked -j 1 -- --test-threads=1
cargo test --locked --manifest-path service/Cargo.toml -j 1 -- --test-threads=1
cargo build --locked --manifest-path service/Cargo.toml --bins --examples -j 1
trunk serve --address 127.0.0.1 --port 8081 --locked
```

Open the [standalone editor](http://127.0.0.1:8081/). Use **Open file** to
import one document or **Open project** to grant access to a folder.
The [browser adapter](../assets/browser-folder.js) supplies the same file
operations as an embedding host. Project tabs share access in memory.
No local publisher runs in this setup. Use **Save .adoc** to download a copy. Press **Ctrl+C** in the terminal to stop the server.
Stop the watcher before starting another build.

Run the packaging tests with
`cargo test --locked --manifest-path tools/review/Cargo.toml -j 1 -- --test-threads=1`.

The HTTP regression tests use Python 3.10 or later as a test runner.
After building the service and its examples and installing the
[PDF publisher](#install-the-pdf-publisher), run
`python3 -B -m unittest discover -s tests -p 'test_*.py'` on macOS or Linux.

To create the single-file browser version and test it offline, run these
commands after the web build. The test needs [Playwright and Chrome](asciidoc-compatibility.md#browser-audit).

```sh
cargo review --from-dist target/preview
node tests/compatibility/offline-review-workflows.mjs
```

The test opens `target/review/AsciiDoc Editor.html`, edits a list, reloads
the draft, creates a book, adds a paragraph and page break, then saves and
reopens the file in a fresh browser profile.

## Opening a local project

After [building the web files](#build-the-browser-editor), run one server
for the whole project. `cargo project` builds and runs the
[Rust service](../service/src/main.rs). Use `cargo project --help` to
see all startup options. This example enables saves without requiring Ruby.
Replace the folder and manual with your own paths.

```sh
cargo project --dist target/preview \
  --project-root "/path/to/project" --document "docs/manual.adoc" \
  --no-pdf
```

Open the URL printed in the terminal. The project name appears
in the upper left. Click it to browse the folder. Each file opens
in a tab inside the editor. Use **Show included content** to expand topic references.

- **Save to project** and **Save included edits** update existing project
  files by default in the browser and in Tauri. The service still accepts
  `--edit-project-files` for existing launch scripts.
- Use `--read-only` to keep edits in browser drafts. To recover an earlier
  draft, run the service with that flag and open the same document at the
  original address. Choose **Save .adoc** to download a copy. Opening a
  writable project loads the file on disk and leaves old drafts untouched.
- `--no-pdf` skips the publisher. You can save project changes with or
  without PDF preview.
- The browser uses port 8081 by default. Change `--port` if another
  program needs it. Tauri and isolated tests use `--port 0` to allocate
  a private port automatically.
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

The browser service looks for `asciidoctor-pdf` on your `PATH`. If it
cannot find it there, it looks in `target/pdf-gems/bin`. Pass
`--asciidoctor-pdf` to select a specific installation.

## Previewing a publishing theme locally

Use a trusted project and the same Asciidoctor PDF installation, fonts and
extensions as your publishing process. The default Asciidoctor setting
(`--safe-mode unsafe`) allows the publisher to read local files. The service
accepts `--safe-mode` if you need a different setting.

This example opens an editable project with templates and PDF preview.
Stop the standalone test server first if it is running.

```sh
cargo project --dist target/preview \
  --project-root CustomerDocumentation \
  --document Documents/TEAA0547Y56A1_IM_Flush_Frame_en-GB.asc \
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

For `cargo project`, `--document` is relative to the project root.
`--working-directory` and `--template-directory` are relative to the folder
where you run the command, or you can use absolute paths. For
`cargo review --windows`, template folders are relative to the project root.

| Option | When to use it |
| --- | --- |
| `--discover` | Use the manual’s folder for publishing. Look for themes in the project's `_themes` and `themes` folders and the manual's `themes` folder. Save template copies in `.editor-templates` at the project root. |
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
node tests/compatibility/workspace-workflows.mjs --url=http://127.0.0.1:8081/
node tests/compatibility/preferences-workflows.mjs --url=http://127.0.0.1:8081/
node tests/compatibility/browser-folder-workflows.mjs --url=http://127.0.0.1:8081/
node tests/compatibility/local-project-workflows.mjs --url=http://127.0.0.1:8081/
node tests/compatibility/hosted-project-workflows.mjs --url=http://127.0.0.1:8081/
```

The first check covers four window sizes, navigation, keyboard controls,
Undo, property panels and embedded toolbars. The second check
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
