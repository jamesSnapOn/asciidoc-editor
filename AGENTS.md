# Instructions for agents

This file holds all agent instructions for this repository. There is no
separate `CLAUDE.md` or tool-specific file.

## Repository map

- `src/`: the editor, written in Rust with Leptos and compiled to
  WebAssembly with Trunk (`index.html`, `Trunk.toml`). `src/start/` is the
  start screen that both builds show at startup. It reaches projects
  through one workspace interface, with a browser adapter and a desktop
  adapter. `src/project_config.rs` reads `.asciidoc-editor.json`, and
  `src/user_settings.rs` reads the per-user settings. `src/versions/` is
  the **Versions** tab with its timeline, and the windows that save and
  restore a version. `src/compare/` shows two versions side by side and
  marks what changed.
- `assets/`: scripts, styles and data bundled into the web build. For
  example, `browser-folder.js` lets the static browser build open a local
  folder and keeps the browser's project list. `assets/git/` has the notice
  and the licences that go with the Git in the desktop packages.
- `service/`: the local project service. `cargo project` runs it. It serves
  the web build, reads and writes project files, and runs the PDF publisher.
  `service/src/launcher.rs` is the launcher: a mode with no project folder
  that serves the start screen and the project list. The desktop app uses it,
  and so does `cargo project` without `--project-root`
  (`service/src/start_screen.rs`). `service/src/versions/` keeps the
  versions of a project as Git history. In the service, only
  `service/src/versions/git.rs` starts Git, so that no program named by a
  project's settings can run. Tests may start it themselves, in their own
  temporary folders.
- `src-tauri/`: the macOS and Windows desktop app. It runs the launcher for
  the start screen and starts a project service for each project window.
- `tools/run-mac-app.sh` and `tools/run-windows-app.ps1`: build and start the
  desktop app from a checkout. Keep them doing the same thing.
- `tools/review/`: `cargo review`, which builds the portable Windows package,
  and with `--mac` the Mac app. `.github/workflows/desktop.yml` publishes both
  when someone runs it on `main`. It never starts by itself.
  `retry-desktop.yml` runs its jobs again when GitHub has no computer free for
  them.
- `publishers/typst/`: the experimental Typst draft publisher.
- `tests/`: Python HTTP tests and the Playwright workflows in
  `tests/compatibility/`.
- `docs/`: user and developer documentation. `docs/development.md` explains
  how to build and test.

## Writers never meet a Git word

Versions are for writers who don't know Git. No label, message or error in
the editor, and no guide for writers, uses words such as commit, branch,
repository, push, merge or a commit number. Say version, timeline and
history instead. The only exceptions are the messages that say Git or Git
LFS must be installed.

## The sample project is test data, not a spec

The repository root may contain a `CustomerDocumentation` folder. Git
ignores it. It's a private customer documentation set that happened to be
available for testing. Most readers of this repository won't have it, and
their projects won't look like it.

Don't treat its structure as a requirement or a convention of the editor.
That includes:

- folder names such as `Documents`, `_themes`, `_media` or `topics`
- file names, product names and document numbers such as
  `TEAA0547Y56A1_IM_Flush_Frame_en-GB.asc`
- the `.asc` extension. The editor also supports `.adoc`, `.asciidoc`,
  `.ad` and `.txt`.
- the idea that a project contains "manuals" made up of "topics." Many
  AsciiDoc projects are a single document, a book with chapters, or a
  folder of unrelated articles.

### In documentation

Write for someone who has just found this repository and has their own
AsciiDoc files.

- Use neutral placeholders in commands and paths, such as
  `--project-root path/to/project --document guide.adoc`. Explain what
  each option means in general before showing a specific case.
- Describe what the editor does with any project. Don't describe the
  layout of the sample.
- Use names from the sample only in records of past test runs, and call
  it "a private sample project" or similar. Don't tell readers to open it,
  clone it or choose it.
- When a check only works with the sample, mark it as an optional,
  maintainers-only local check and say what it needs.
- When a feature follows a naming convention, such as looking for themes
  in `_themes` or `themes`, describe it as an optional convention with a
  way to override it. Don't present it as the expected layout.

### In code and tests

- Don't hard-code folder names, file names or layout from the sample.
  Pickers, defaults and discovery must work with any folder layout.
- Tests use synthetic fixtures that they create themselves. Vary the
  layout from one fixture to the next, so a test doesn't quietly depend
  on `Documents/` or `_themes/`.
- A test that needs the sample must skip clearly with a short message when
  the folder is missing. It must never be part of the default test run or CI.
- Never commit sample content, or PDFs, screenshots or comparison output
  made from it.

## Browser tests: core and optional

`node tests/compatibility/core.mjs` runs the core browser checks. They
need only Node.js, Chrome, Playwright and this repository's own builds.
Keep it that way.

- A new browser test must pass on a machine that has only those tools.
- When a check needs anything else, such as Asciidoctor PDF, Poppler,
  Python with pypdf, ffmpeg or a Ruby gem, gate it. Use `pdfChecks`,
  `geometryChecks`, `pdfPython` and `skipped()` from `pdf-text.mjs`,
  `canPublish` and `publisherArgs` from `project-service.mjs`, or
  `available()`, `hasGem()` and `skipSuite()` from `tools.mjs`. The
  editing checks around it still run.
- A skipped check prints a line that starts with `Skipped` and names the
  tool and the variable or path that provides it. Don't fail, and don't
  skip silently.
- Don't fall back to a tool that might not exist. For example, don't
  default to `python3` or `pdftotext`. Use the tool only when its
  variable is set or it's found.
- Generate fixtures with Node, as `project-image-workflows.mjs` draws its
  PNG files, rather than with another language.
- Suites find the web build and the project service through
  `editorDist` and `projectService` in `project-service.mjs`. Don't
  hard-code `dist` or another build folder.
- Document a new optional tool in the table in `docs/development.md`.

## Writing style

The README and docs are read by technical writers as well as developers.
Use short sentences and present tense. Name the exact UI labels in bold,
for example **Open project**. Say what the reader will see after each step.
