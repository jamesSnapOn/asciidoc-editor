# Build and test AsciiDoc Editor

For a writer testing the desktop app, use a [release](https://github.com/jamesSnapOn/asciidoc-editor/releases/latest) or [build the app](../README.md#build-the-desktop-apps).
For development, choose the setup that matches what you want to test.
Run commands from the repository root. The shell examples use macOS or
Linux. In PowerShell, use `python` for `python3` and put multiline shell
commands on one line without the trailing backslashes.

| What you want to test | Where to start |
| --- | --- |
| The app in its own window | [Run the desktop app from a checkout](#run-the-desktop-app-from-a-checkout) |
| The start screen and projects in a browser | [Open projects in a browser](#open-projects-in-a-browser) |
| The packages that writers download | [Check a package](#check-a-package) |
| How to publish a release | [Desktop releases](#desktop-releases) |
| The editor while you change its code | [Run a standalone server](#low-resource-local-checks) |
| The editor in Chrome, end to end | [Run the browser checks](#run-the-browser-checks) |
| The PDF publisher and its templates | [Preview a publishing theme](#previewing-a-publishing-theme-locally) |
| The JavaScript package | [Build the web package](#build-the-web-package) |

## Check a package

The [`cargo review`](../tools/review/src/main.rs) command runs Trunk, prepares the
publisher and compiles the [Tauri host](../src-tauri/src/main.rs) with its
own Cargo manifest and lockfile. The [publisher setup](../tools/review/src/publisher.rs)
checks download hashes, caches the downloads in `target/runtime-cache/` and
tests PDF generation with a template, nested includes and an image. The
[Git setup](../tools/review/src/git.rs) adds Git, which keeps the versions of a
project, so that writers don't install it. The first build needs internet access.

| | Windows ZIP | Mac app |
| --- | --- | --- |
| Command | `cargo review` | `cargo review --mac` |
| Ruby | RubyInstaller 3.3.14 | Homebrew's portable Ruby 3.3.8 |
| Publisher | Asciidoctor 2.0.26 and Asciidoctor PDF 2.3.28 | The same |
| Git | Git 2.56.1, Git LFS 3.8.1 and Git Credential Manager 2.9.1, from [dugite-native](https://github.com/desktop/dugite-native) | The same |
| `runtime` folder | Beside the executable | In `Contents/Resources` |
| Can include a project | Yes | No |

Stay on Ruby 3.3 when you update these versions. Ruby 3.4 no longer includes
the `bigdecimal` library, and PDFs with OpenType fonts then fail.

Git makes the packages larger. The Mac ZIP grew from about 24 to 88 MB, and the
Windows ZIP from about 37 to 98 MB.

The app and Git are built for macOS 11 or later, and Git LFS for
macOS 13 or later. So a project that keeps its pictures with Git LFS may need
that. We haven't tried it on an older Mac. We haven't tried versions on Windows
at all: the Windows package has been built, but its Git has never run.

### Update the packaged Git

Git is a separate program with its own licence. The package has the licences and
a notice in `runtime/git/licenses`. They come from [`assets/git`](../assets/git/).

1. Choose a [dugite-native release](https://github.com/desktop/dugite-native/releases)
   with an archive for Windows x64 and one for macOS arm64.
2. In [`tools/review/src/git.rs`](../tools/review/src/git.rs), change the address
   and SHA-256 hash of both archives in `WINDOWS` and `MAC`, and the versions in
   `GIT` and `GIT_LFS`. The build stops if a hash or a version is wrong.
3. In `assets/git/GIT-NOTICE.txt`, change the versions, the links to the source
   and the list of licence texts that are missing. Compare the licence files with
   those of the new versions.
4. Change the versions in the table above.
5. Build the Mac app and
   [test the project service with the packaged Git](#test-with-the-packaged-git).
   Then run the [desktop workflow](#desktop-releases) on a branch other than
   `main`. It checks both packages and publishes nothing.

### Before a public release

The owner of the repository has two things to do first:

- **Add the missing licence texts.** The packages contain programs and libraries
  whose licence texts aren't in them. `GIT-NOTICE.txt` names each one with a
  link, under "Licence texts that are not in this package". Many licences ask
  that their text comes with the program, so a link may not be enough.
- **Read the offer of source code** at the end of the notice. It's made in the
  name of the maintainers. For three years, anyone who received a package can
  ask for the source code of Git and of the other programs whose licence asks
  for it.

### Build and check

The command builds an optimized web editor in `target/preview-release`. This
takes several minutes. Use `--from-dist target/preview-release` to reuse it.
Rebuild it after changing the editor's code. Don't share a package made from
`target/preview`: that development build is far larger and slower.

Keep the entire Windows ZIP together, including `WebView2Loader.dll` when
present. The app starts a local service for each open project and finds its
files in the `runtime` folder.

To check a package as the release workflow does, extract it, build the check
program and give the script the package's `runtime` folder. The script opens a
copy of a small synthetic project and creates a PDF with the package's own tools.
Then it turns on versions, saves one and restores an old picture that Git LFS
keeps.

```sh
cargo build --manifest-path service/Cargo.toml --locked --examples
python3 tests/check_package.py project target/check-project
python3 tests/check_package.py runtime "path/to/AsciiDoc Editor.app/Contents/Resources/runtime" target/check-project
```

On a Mac, `tests/start-mac-app.sh "path/to/AsciiDoc Editor.app"` also starts
the app with the bare environment that Finder uses.

### Test with the packaged Git

The tests of the project service use the Git on your `PATH`. Tests that need
Git LFS, or a newer Git than yours, print a line that starts with `Skipped`. To
run all of them on a Mac, build the Mac app and extract it. Then put a small
script named `git` first on your `PATH`. It starts the packaged Git and tells it
where its own programs are. Set `PACKAGED_GIT` to the full path of the `git`
folder in the package:

```sh
mkdir -p target/packaged-git
cat > target/packaged-git/git <<'SCRIPT'
#!/bin/sh
: "${GIT_EXEC_PATH:=$PACKAGED_GIT/libexec/git-core}"
: "${GIT_CONFIG_SYSTEM:=$PACKAGED_GIT/etc/gitconfig}"
export GIT_EXEC_PATH GIT_CONFIG_SYSTEM
exec "$PACKAGED_GIT/bin/git" "$@"
SCRIPT
chmod +x target/packaged-git/git
export PACKAGED_GIT="/path/to/AsciiDoc Editor.app/Contents/Resources/runtime/git"
PATH="$PWD/target/packaged-git:$PATH" cargo test --locked --manifest-path service/Cargo.toml -- --nocapture
```

Cargo hides what passing tests print. With `--nocapture` you see the lines that
start with `Skipped`.

### Optional: check a ZIP built with the private sample project

This check is for maintainers who have a local copy of the private sample
project. It depends on that project's exact documents and text, so it
doesn't work with other projects. When the ZIP is missing or was built
with another project, the script prints `Skipped:` and exits. To check
your own project, follow [Test a build](../README.md#test-a-build) instead.

First [build the ZIP with the sample project included](../README.md#include-a-project-in-the-windows-zip).
Install Node.js, Playwright and Chrome as
described in the [browser audit](asciidoc-compatibility.md#browser-audit).
If you installed Playwright in `target/compatibility-tools`, set
`PLAYWRIGHT_MODULE` to the full path of its `node_modules/playwright/index.mjs`.

```sh
cargo build --manifest-path service/Cargo.toml --locked --example desktop_check -j 1
python3 tests/compatibility/desktop-review-zip.py
```

The check extracts a temporary copy. With Source closed, it opens every
`.asc` document in the same folder as the included document, checks
included files and images, saves a change in a file included two levels
deep and checks that the parent file stayed unchanged.
It previews PDFs with the original template and a customized copy. Set
`PDFTOTEXT` to the path of Poppler's `pdftotext` to check the revised wording
in the PDF. Set `BROWSER_CHANNEL=msedge` to use Edge.

The test harness launches the same Rust library as Tauri. On macOS and
Linux it uses the host's Ruby and the packaged Ruby libraries.

## Desktop releases

The [desktop workflow](../.github/workflows/desktop.yml) runs only when you
start it. A push doesn't test, build or publish the apps. To publish a release,
open **Actions → Desktop apps** on GitHub, choose **Run workflow**, keep the
branch `main` and confirm.

1. It tests the project service, the start screen and the packaging on
   Windows and on macOS. On macOS it also edits a document in the Mac app's
   web view.
2. It builds both packages, extracts them, creates a PDF with each one's own
   Ruby, keeps versions with each one's own Git and starts the apps.
3. If both platforms succeed, it publishes a release named
   `desktop-v<version>-build.<number>` with both ZIP files. If either one
   fails, nothing is published.

The links in the README always point to the newest release. Older builds stay
on the [releases page](https://github.com/jamesSnapOn/asciidoc-editor/releases).
Builds run one at a time. If you start several while a build runs, only the
newest one runs next.

A separate job, **Windows quick start**, runs
[`tools/run-windows-app.ps1`](../tools/run-windows-app.ps1) on a clean
computer. It doesn't hold up a release.

GitHub is sometimes short of Macs. It then cancels **Mac (Apple silicon)**
after about 15 minutes, before the job starts, and marks the run as failed. The
[retry workflow](../.github/workflows/retry-desktop.yml) runs the job again,
up to six attempts in all, and keeps the finished Windows package. It doesn't
retry a test or build that fails, or a run that a newer run replaces. If all
the attempts fail, open the run later and choose **Re-run jobs → Re-run failed
jobs**.

To build both packages without publishing them, choose another branch under
**Run workflow**. The packages are attached to the finished run.

To change the version, edit `version` in
[`tauri.conf.json`](../src-tauri/tauri.conf.json) and in the `Cargo.toml` files.

The workflow needs no secrets. The apps aren't signed, so
[Windows](../README.md#open-the-editor-on-windows) and
[macOS](../README.md#open-the-editor-on-a-mac) warn people who download them.
Removing the Mac warning needs an Apple Developer account, a Developer ID
certificate and notarization.

## Build the browser editor

The Rust editor runs as WebAssembly. Trunk compiles it and writes the
HTML, JavaScript and WebAssembly files to `target/preview`. A browser or
the Tauri window loads those files. The project service handles access to
the filesystem and the PDF publisher.

Install stable Rust with rustup and
[Trunk 0.21.14](https://github.com/trunk-rs/trunk/releases/tag/v0.21.14).
Put `trunk` on `PATH`. On macOS and Linux, `nix develop` also provides
the web build tools. If you already have the version of `wasm-bindgen`
pinned in `Cargo.lock`, skip the `cargo install` step. You can also skip it if
you're online: Trunk downloads a matching copy.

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

If your shell sets `NO_COLOR=1`, Trunk stops with an error about `--no-color`.
Run `export NO_COLOR=true` first, or `$env:NO_COLOR = "true"` in PowerShell.

Now [open projects in a browser](#open-projects-in-a-browser). After editing Rust or CSS, rerun the
build command and refresh the browser. Run one build at a time.

## Run the desktop app from a checkout

This builds a development version of the app. Do the
[quick start setup](../README.md#set-up-once) first. Then build the web editor
and the Tauri host, copy the web files next to the host, and start the app.

On a Mac:

```sh
tools/run-mac-app.sh
```

On Windows:

```powershell
powershell -ExecutionPolicy Bypass -File tools\run-windows-app.ps1
```

Each script ([Mac](../tools/run-mac-app.sh), [Windows](../tools/run-windows-app.ps1))
runs `trunk build`, builds the Tauri host and puts both in `target/tauri-dev`.
To build with one job on a low-memory machine, set `CARGO_BUILD_JOBS` to `1`
first. Run the script again after changing the editor, Tauri, the Rust project
service or its embedded Ruby helpers.

The app opens the start screen. Click **Open folder…**, **Create project…**
or **Open file…**, as described in [Open a project](../README.md#open-a-project).
The project opens in its own window, and the start screen closes. Saving
writes to the project folder. Choose **Open project…** in the
**AsciiDoc Editor** menu on a Mac or the **File** menu on Windows to
show the start screen again. When you close the last project window, the start
screen comes back. Choose **Quit** to stop the app. Your
projects stay in **Recent projects**.

To launch the app again without building, run
`"target/tauri-dev/AsciiDoc Editor"` from the repository root. On Windows,
run `& "target\tauri-dev\AsciiDoc Editor.exe"`.

PDF preview needs the [PDF publisher](#install-the-pdf-publisher). Everything
else works without it.

### The settings file

The desktop app and the start screen of `cargo project` keep your language,
appearance, side panel sizes, project list, trusted folders, and the name and
email for [versions](../README.md#keep-versions-of-your-project) in one
`settings.json` file:

- **macOS:** `~/Library/Application Support/io.github.jamessnapon.asciidoc-editor.review`
- **Windows:** `%APPDATA%\io.github.jamessnapon.asciidoc-editor.review`
- **Linux:** `~/.config/io.github.jamessnapon.asciidoc-editor.review`

The name and email are under `writer`. They aren't written to
`.asciidoc-editor.json` or to your Git settings, but each version you save has
them.

To start again with an empty list, stop the app and `cargo project`, and
delete the file. To leave your own list alone while you test, run
`cargo project --settings path/to/test-settings.json`. If the editor can't
read the file, it starts with the defaults and renames the file to
`settings.invalid.json`. If it can't rename the file either, it leaves the
file as it is and refuses to save changes. The start screen shows why.

### An included project

A `runtime/project.json` file, which `cargo review --project-root` adds to
the Windows ZIP, makes the app open that project at startup instead of the
start screen. The project isn't added to **Recent projects**.

## Low-resource local checks

After [building the web files](#build-the-browser-editor), run the tests
and start the standalone server only for browser tests. Stop any running
project service first. For normal use, [open projects with the project
service](#open-projects-in-a-browser), which also serves the editor.

```sh
cargo test --locked -j 1 -- --test-threads=1
cargo test --locked --manifest-path service/Cargo.toml -j 1 -- --test-threads=1
cargo build --locked --manifest-path service/Cargo.toml --bins --examples -j 1
trunk serve --address 127.0.0.1 --port 8081 --locked
```

Open the [standalone editor](http://127.0.0.1:8081/) in Chrome or Edge.
You see the start screen. Use **Open file…** to open one document, or
**Open folder…** or **Create project…** to grant access to a folder.
The [browser adapter](../assets/browser-folder.js) supplies the same file
operations as an embedding host. Project tabs share access in memory. A
page holds one project. Reload the page to return to the start screen.
No local publisher runs in this setup. Use **Save .adoc** to download a copy. Press **Ctrl+C** in the terminal to stop the server.
Stop the watcher before starting another build.

The browser keeps the project list, language and appearance in
`localStorage["ade_settings"]`, in the same format as the desktop app's
`settings.json`. Folder access lives in IndexedDB, in the
`asciidoc-editor-workspace` database. Both belong to the page's address,
so `localhost` and `127.0.0.1` have separate lists. The first start
copies the language and appearance from the `ade_language` and
`ade_theme` cookies of earlier versions. The editor no longer writes
those cookies.

Run the packaging tests with
`cargo test --locked --manifest-path tools/review/Cargo.toml -j 1 -- --test-threads=1`.

The HTTP regression tests use Python 3.10 or later as a test runner.
After building the service and its examples and installing the
[PDF publisher](#install-the-pdf-publisher), run these commands on macOS or
Linux. Two theme tests need `GEM_PATH` to find the publisher's libraries.

```sh
cargo build --manifest-path service/Cargo.toml --locked --bins --examples
GEM_PATH="$PWD/target/pdf-gems" python3 -B -m unittest discover -s tests -p 'test_*.py'
```

## Run the browser checks

The browser checks drive Chrome through the editor with Playwright. They
come in two tiers: core checks and optional checks.

### Core checks

The core checks need only Node.js, Chrome, Playwright and the builds in
this repository. Install Playwright once in a folder that Git ignores:

```sh
npm install --prefix target/compatibility-tools playwright
```

[Build the web files](#build-the-browser-editor), build the project
service, then run the core checks:

```sh
cargo build --manifest-path service/Cargo.toml --locked -j 1
node tests/compatibility/core.mjs
```

The runner serves the web build from `target/preview` on a free local
port. You don't need to start a server. It runs these checks one at a time:

- the writer matrix inventory
- the standalone fixtures
- the project workflows, each with its own temporary project
- the browser folder, hosted project, local project, preferences and
  workspace checks
- the start screen checks
- the version checks, which use Git when it is there
- on a Mac, text and table editing in the web view that the Mac app uses

At the end you see **PASS**, **FAIL** or **SKIP** for each group, with any
skipped optional checks listed under it. The standalone and project
results are saved in `target/core`. To run some groups only, name them,
for example `node tests/compatibility/core.mjs workspace preferences`.

The runner finds Playwright in `target/compatibility-tools` or in this
repository. If it's somewhere else, set `PLAYWRIGHT_MODULE` to the full
path of its `node_modules/playwright/index.mjs`. Set `EDITOR_DIST` to test
another build folder and `BROWSER_CHANNEL=msedge` to use Edge.

### Optional checks

Some checks need tools from outside this repository. When a tool is
missing, the check doesn't fail. It prints a line that starts with
`Skipped` and names what it needs. The rest of the suite still runs.

| Tool | What it adds | How the tests find it |
| --- | --- | --- |
| Asciidoctor PDF | PDF previews in the project workflows | `ASCIIDOCTOR_PDF`, `asciidoctor-pdf` on `PATH`, or [`target/pdf-gems`](#install-the-pdf-publisher) |
| Poppler's `pdftotext` | Checks of the text in published PDFs | `PDFTOTEXT`, or `pdftotext` on `PATH` |
| Python with pypdf and Pillow | Checks of page sizes, images and links in published PDFs | `PDF_GEOMETRY_PYTHON`, the full path of that Python |
| macOS and Apple's Command Line Tools | [Editing in the Mac app's web view](../tests/compatibility/mac-webview-workflows.mjs), which handles events differently from Chrome | `xcode-select` and `xcrun`. Install them with `xcode-select --install`. |
| Git | The version checks that keep and read a project's history. The checks without Git always run. The tests of the project service and the Python tests use it too. | `git` on `PATH` |
| Git LFS | Tests of the project service with pictures that Git LFS keeps outside the history | `git-lfs` where Git finds it, usually on `PATH`, or the [packaged Git](#test-with-the-packaged-git) |
| ffmpeg | The project media workflow | `FFMPEG`, or `ffmpeg` on `PATH` |
| The rouge gem | The code highlighting profile | the Ruby that runs Asciidoctor PDF |
| The asciidoctor-diagram gem and Java | The diagram profile | the Ruby that runs Asciidoctor PDF, and `java` on `PATH` |
| The Typst adapter | The Typst draft publisher check | `TYPST_ADAPTER`, or a release build in `publishers/typst` |

The publishing profiles, the diagram profile and the standalone fixtures
with `?pdf-preview` belong to the optional tier. The
[browser audit](asciidoc-compatibility.md#browser-audit) explains how to
run them with templates and produce the coverage report.

## Open projects in a browser

After [building the web files](#build-the-browser-editor), start the
[Rust service](../service/src/main.rs). `cargo project` builds it on first use.

```sh
cargo project
```

Open the URL printed in the terminal. The start screen is the one that the
desktop app shows. The service runs the same
[launcher](../service/src/launcher.rs) and opens your computer's own dialogs to
choose folders and files. On Linux, the dialogs need a desktop with XDG
portals. Each project opens in the same browser tab, served by its own project
service on a free port. That service can reach only that project's folder.

Options such as `--read-only`, `--no-pdf` and `--asciidoctor-pdf` apply to
every project you open from the start screen. `--settings` chooses another
[settings file](#the-settings-file). Use `cargo project --help` to see all
options.

[Versions](../README.md#keep-versions-of-your-project) use the Git on your
`PATH`, version 2.31 or later. `--git` names another one. Without Git, the
service starts as usual, and you can edit and save. **Versions** in the side
panel then says that versions need Git, and **Create project…** asks only for a
title. With `--read-only`, you can look at versions and compare them, but not
turn them on, save or restore.

### Opening a local project

To skip the start screen, name a project folder and a document. The document
path is relative to the project folder. Replace both with your own.

```sh
cargo project --project-root "/path/to/project" --document "guide.adoc"
```

This form uses only the command-line options. It doesn't read the document or
templates from `.asciidoc-editor.json` and doesn't change **Recent projects**.
Turning on versions still writes to that file. This form has no settings file,
so it asks for the name for versions again each time you start it. The options
for one project's templates and folders work only in this form.

Open the URL printed in the terminal. The project name appears
in the upper left. Click it to browse the folder. Each file opens
in a tab inside the editor. Turn off **Show included references** to expand included files.

- **Save to project** and **Save included edits** update existing project
  files by default in the browser and in Tauri. The service still accepts
  `--edit-project-files` for existing launch scripts.
- `POST /api/project-file` writes a new document and
  `POST /api/project-import` copies a file into a folder. Both make missing
  folders, and neither replaces a file. `--read-only` turns them off.
- Use `--read-only` to keep edits in browser drafts. To recover an earlier
  draft, run the service with that flag and open the same document at the
  original address. Choose **Save .adoc** to download a copy. Opening a
  writable project loads the file on disk and leaves old drafts untouched.
- `--no-pdf` turns PDF preview off. You don't need it when Asciidoctor PDF is
  missing. The project opens, and **PDF preview** says what to install.
- The browser uses port 8081 by default. Change `--port` if another
  program needs it. Tauri and isolated tests use `--port 0` to allocate
  a private port automatically.
- Save your work and press **Ctrl+C** in the terminal to stop the browser
  service. To change projects, use the start screen. Browser drafts
  are separate for each hostname and port, including `localhost` and
  `127.0.0.1`. Use the same address to recover a draft.

## Install the PDF publisher

The apps on the releases page already contain the publisher. Install it only
to preview PDFs from a checkout. You need Ruby 3.0 or later with RubyGems. The
Ruby 2.6 that comes with macOS is too old.

Run this command once from the repository root, on any system:

```sh
gem install --no-document --install-dir target/pdf-gems asciidoctor:2.0.26 asciidoctor-pdf:2.3.28
```

Then start `cargo project` or the desktop app from the repository root again,
and choose **PDF preview** in a document.

The editor uses the first publisher it finds:

1. the one that `--asciidoctor-pdf` names
2. in the desktop app, the one in its `runtime/gems` folder
3. `asciidoctor-pdf` on your `PATH`
4. `target/pdf-gems` in the folder where you start the editor

To publish with your project's own environment, make sure its `asciidoctor-pdf`
is on your `PATH`.

## Previewing a publishing theme locally

Use a trusted project and the same Asciidoctor PDF installation, fonts and
extensions as your publishing process. The default Asciidoctor setting
(`--safe-mode unsafe`) allows the publisher to read local files. The service
accepts `--safe-mode` if you need a different setting.

This example opens an editable project with templates and PDF preview.
Stop the standalone test server first if it is running. Replace the paths
with your own. Here the document is in a `docs` subfolder, the PDF themes
are in a `pdf-themes` folder, and the publisher runs from the document's
folder so that the document's relative paths resolve.

```sh
cargo project --dist target/preview \
  --project-root path/to/project \
  --document docs/guide.adoc \
  --working-directory path/to/project/docs \
  --template-directory path/to/project/pdf-themes \
  --writer-templates path/to/project/.editor-templates
```

If your themes are in `_themes` or `themes`, `--discover` finds them and
sets the other two folders for you. See the table below.

Open the printed URL and choose **PDF preview**. The project service writes
PDFs to a temporary directory. **Publishing warnings** can identify missing
images even if a PDF appears. After fixing the problem, choose **Refresh
PDF**. The Swedish writing guide explains how to
[check the page layout](authoring.md#kontrollera-sidlayouten-i-pdf).

### Configure the publisher

For `cargo project`, `--document` is relative to the project root.
`--working-directory` and `--template-directory` are relative to the folder
where you run the command, or you can use absolute paths. For
`cargo review`, template folders are relative to the project root.

| Option | When to use it |
| --- | --- |
| `--discover` | Publish from the document's folder. If you don't pass `--template-directory`, `--templates` or `--theme`, offer the themes in any of these folders that exist: `_themes` and `themes` at the project root, and `themes` beside the document. When it finds themes, save template copies in `.editor-templates` at the project root. Projects without these folders work too. Pass `--template-directory` to use other folders. |
| `--working-directory` | Set the folder you publish from so relative paths resolve correctly. The service defaults to the project root. The desktop app uses the document's folder. |
| `--asciidoctor-pdf` | Give the full path to a particular converter executable. |
| `--template-directory` | List YAML themes in the template picker. Repeat for more folders. |
| `--templates` | Supply a JSON file containing an array of templates. Each needs `id` and `label`. Optional fields are `doctype` (`article` or `book`), `theme` and `themesdir`. |
| `--writer-templates` | Allow writers to save new template copies in a separate writable folder. Without this option, the browser's library is read-only. |
| `--theme`, `--themes-dir` | Set a fixed publishing theme or theme directory when you don't offer a template picker. Otherwise the document's own settings apply. |
| `--fonts-dir`, `--attribute`, `--require` | Match the publisher's fonts, attributes and extensions. Repeat the last two options as needed. |

When you open a project in the desktop app, its `.asciidoc-editor.json`
file names the template folders and the writer template folder. See
[Project settings](../README.md#project-settings). Without that file, the
app uses the same discovery as `--discover`: `_themes` and `themes` at the
project root and `themes` beside the document, when they exist. With a
template folder available, writers can save copies in `.editor-templates`. Each copy
is a YAML theme that inherits from its original. Keep both files and their
relative paths. The editor saves the selected theme and document type as
AsciiDoc attributes.

When the start screen saves `.asciidoc-editor.json` for a folder without
one, it writes the folders that discovery found into `templates`. If there
are any, it also sets `writerTemplates` to `.editor-templates`. The project
then keeps its themes, because a dot file turns discovery off. The rule is
`theme_folders` and `discovered` in
[project_config.rs](../src/project_config.rs). `--discover` and the desktop
app use it through [config.rs](../service/src/config.rs). The browser build
uses it through `adeThemeFolders` and `adeDiscoveredConfig`, and its script
only reports which of those folders exist.

### Optional publishing extensions

- For sequence diagrams, install Asciidoctor Diagram and PlantUML in the
  publishing environment and pass `--require asciidoctor-diagram`.
- For supported AsciiMath and LaTeX equations, install Asciidoctor
  Mathematical and pass `--require asciidoctor-mathematical --attribute mathematical-format=svg`.
  Without the renderer, writers can still edit the notation.

## Desktop workspace check

The [core checks](#core-checks) include these checks. To run them on
their own, start the [standalone server](#low-resource-local-checks). In
another terminal, run these [Playwright checks](asciidoc-compatibility.md#browser-audit)
with Source hidden.

```sh
node tests/compatibility/workspace-workflows.mjs --url=http://127.0.0.1:8081/
node tests/compatibility/preferences-workflows.mjs --url=http://127.0.0.1:8081/
node tests/compatibility/browser-folder-workflows.mjs --url=http://127.0.0.1:8081/
node tests/compatibility/local-project-workflows.mjs --url=http://127.0.0.1:8081/
node tests/compatibility/hosted-project-workflows.mjs --url=http://127.0.0.1:8081/
node tests/compatibility/start-screen-workflows.mjs --url=http://127.0.0.1:8081/
```

The first check covers four window sizes, navigation, keyboard controls,
Undo, property panels and embedded toolbars. The second check
switches languages and appearance, reloads the editor and compares the
downloaded documents before and after the switch. The next three checks
cover temporary local projects and projects supplied by a host page. The
last check opens, creates, locates and removes projects on the start
screen, with folders that it creates in the browser's private storage.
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
