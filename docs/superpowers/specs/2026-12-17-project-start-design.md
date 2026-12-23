# Design: start screen, projects and user settings

Status: approved · 2026-12-17

Decided with the project owner: the start-screen approach (A below), a
dot file for project config with a per-user settings file, the web build
being for development and testing, keeping single-file editing, and
dropping the single-file offline build.

## Intent

AsciiDoc Editor is meant to become a base editor for no-code AsciiDoc
authoring: feature parity with the AsciiDoc standard, working on projects
that manage included files, images and publishing templates.

Today the app never asks which project to work on in a way it can
remember:

- The web build opens straight into an untitled sample draft. **Open
  project** grants a folder for the current page only. A reload forgets it.
- The desktop app shows three native dialogs (folder, document, trust)
  before any window exists. Nothing is remembered between runs.
- The project service needs `--project-root` and `--document` at launch.
- A "project" is only a folder plus one main document. Nothing records it.

This design replaces that with a start screen. On launch, the writer opens
a project they've used before, opens an existing folder, or creates a new
project that they can reopen later. The app remembers the writer's
settings and their list of projects.

## Who uses which build

- **Desktop app (Tauri, macOS and Windows): the product.** Writers work
  here.
- **Web build: development and testing.** It may assume Chrome or Edge
  (the File System Access API), which is what the browser tests use. It
  may ask for folder permission again on each reopen.

## Goals

1. Both builds open to a start screen. There is no untitled draft or
   sample document at startup.
2. From the start screen the writer can:
   - reopen a project from their list
   - open an existing folder as a project
   - create a new project
   - open a single AsciiDoc file that isn't part of a project
3. A project carries its own configuration in a dot file at its root,
   so it travels with the folder or git repository.
4. A per-user settings file stores the writer's preferences and their list
   of projects. It never goes into a project.
5. Projects are reached through a source interface. A local folder is the
   only source now. A git repository source can be added later without
   changing the start screen.
6. The desktop app keeps its safety property: one project service process
   can only reach one project folder.

## Non-goals

- Git support. This design only leaves room for it (goal 5).
- Syncing settings between machines.
- Safari or Firefox support for writing to project folders in the web build.
- Collaboration features or sharing the project list.
- Changing the editor itself, beyond removing the startup draft.
- The single-file offline build (see "Removing the single-file build").

## Anti-goals (a failure even if it technically works)

- The start screen exists twice, once per build, and the two drift apart.
- Writer preferences or the project list end up in a project folder or
  repository.
- Project configuration ends up only in the per-user file, so a cloned
  repository opens differently on another machine.
- The app writes the dot file into someone's folder or repository without
  asking.
- One service process can read every project the writer has opened.
- Anything assumes a particular folder layout, file names or extension
  (see AGENTS.md).

## Approaches considered

**A. One start screen in the editor's Rust UI, behind a workspace interface
(chosen).** The start screen is a Leptos view in the existing editor. It
uses one interface for list projects, choose a folder, create a project,
open a project, and read and save settings. Each build supplies an adapter.
On the desktop, a launcher serves the start screen, and opening a project
still starts a dedicated project service. Chosen because there is one UI,
the existing browser tests can cover it, it follows the ports-and-adapters
direction the project wants, and it keeps the one-folder-per-process
safety property.

**B. A separate start page per build** (a native or bundled page in Tauri,
a JavaScript page on the web). It leaves the service unchanged, but there
are two UIs to maintain, and the desktop one is hard to test. Rejected:
it is the first anti-goal.

**C. One service that switches between projects.** It is simpler for the
desktop app, but one process would reach every opened project folder, and
it changes the service the most. Rejected: it is the fifth anti-goal.

## Decided

### Two stores

| | Project config | User settings |
| --- | --- | --- |
| Belongs to | the project | the writer, on one machine |
| Lives in | a dot file at the project root | the app's own storage |
| Travels with | the folder or repository | nothing |
| Holds | main document, template folders, publishing options | language, appearance, the project list |

### Project config: `.asciidoc-editor.json`

A JSON file at the project root, committed with the project.

```json
{
  "version": 1,
  "document": "docs/guide.adoc",
  "templates": ["pdf-themes"],
  "writerTemplates": ".editor-templates"
}
```

- `version` is required. A newer version than the app understands opens
  read-only, with a message.
- `document` is the main document, relative to the root, using `/`.
- `templates` are folders of PDF themes, relative to the root. It may be
  empty.
- `writerTemplates` is where customized theme copies go. It is optional.
- Paths must stay inside the project root, as `files.rs` already enforces
  for project files.
- Unknown fields are kept when the app rewrites the file.

Builder's call: which publishing options from the service's `Config`
(attributes, required extensions, fixed theme, working directory) move
into this file now, and which wait. They must have the same meaning as
the existing flags.

**A folder without the dot file** still opens. The app works out defaults
the way `--discover` does today. If the folder has exactly one AsciiDoc
document, that is the main document. Otherwise the writer chooses one.
The app then offers to save the dot file, and writes it only if the
writer agrees. If the writer declines, the choices are remembered in the
user settings for that project instead.

### User settings

One file per writer per machine:

```json
{
  "version": 1,
  "language": "en",
  "appearance": "auto",
  "projects": [
    {
      "id": "8f0c…",
      "name": "Field guide",
      "source": {"kind": "folder", "path": "/Users/writer/docs/field-guide"},
      "lastOpened": "2026-12-17T10:42:00Z",
      "document": null
    }
  ]
}
```

- `source.kind` is `folder` for now. A later `git` kind adds its own
  fields. The start screen treats every kind the same way.
- `document` overrides the main document only for folders without a dot
  file (see above).
- The list is ordered by `lastOpened`, most recent first.
- `language` and `appearance` replace today's `ade_language` and
  `ade_theme` cookies and the desktop app's `language` file. On first run,
  existing values are migrated.

Where it lives:

- **Desktop:** `settings.json` in Tauri's app config folder, the folder
  that already holds the `language` file.
- **Web:** IndexedDB, which can store folder handles. A folder project's
  `source` there holds a handle instead of a path.

### The workspace interface (the port)

The start screen talks to one interface. Operations, by meaning:

- read settings, save settings
- list projects, remove a project from the list
- choose an existing folder, and return what it contains: the dot file if
  there is one, otherwise candidate main documents
- create a project: a parent folder, a name and a title, returning the new
  project
- open a project, which moves the writer into the editor for it

Two adapters:

- **Desktop adapter.** It calls the launcher (below) over HTTP on
  loopback, the way the editor already calls the project service. Native
  folder dialogs are shown by the desktop app.
- **Browser adapter.** It uses `showDirectoryPicker` and IndexedDB, and it
  extends the existing `browser-folder.js` project adapter.

The editor's existing project interface (`project_adapter.rs`, with read,
save and list for project files) is unchanged. It is the seam where a git
source will plug in later.

### Desktop flow

1. The app starts a **launcher**: the project service in a no-project
   mode. It serves the web build, the start screen and the workspace API.
   It has no project folder, so it exposes no project files.
2. The start screen shows the project list and actions.
3. When the writer opens a project, the desktop app starts a project
   service for that folder only, as it does today, and opens a window for
   it. Opening the same project again focuses its existing window.
4. **File › Open project…** shows the start screen again.

Window lifetime (designer's call):

- The start screen window closes when a project opens from it.
- The launcher runs for as long as the app runs, so the start screen can
  reopen quickly. It holds no project files, so this costs no safety.
- Closing the last project window shows the start screen again.
  Closing the start screen while no project window is open quits the app.
  This works the same on macOS and Windows.
- Each project service still lives exactly as long as its window.

The trust question ("Open trusted project?") is asked the first time a
folder is opened. The answer is stored with the project in the user
settings, so it isn't asked again.

The bundled-project ZIP (`runtime/project.json`) keeps working as a
special case (designer's call). On every launch, the ZIP opens straight
into its bundled project, with its location worked out from the
executable as it is today, so moving the extracted folder still works.
It is not added to the project list. **File › Open project…** still
shows the start screen. The bundled branch of `Config::desktop` stays.

### Web flow

1. The page shows the start screen at `/`. There is no sample draft.
2. Reopening a project asks Chrome or Edge for folder permission if
   needed, then opens it in the existing tabbed workspace.
3. A project whose permission is denied stays in the list.
4. One page holds one project (designer's call). To switch, the writer
   returns to the start screen with the browser's back button or by
   reloading. The editor gets no new control for this.

### Creating a project

1. The writer enters a project title and chooses a parent folder.
2. The app creates a folder named from the title, a main document with
   the title as its level-0 heading, and the dot file. The document name
   is derived from the title, for example "Field guide" becomes
   `field-guide.adoc`.
3. The project is added to the list and opened.

Creating into an existing non-empty folder is refused. To use a folder
that already has files, the writer opens it instead.

### Removing the startup draft

The untitled sample draft and its autosave are removed from the desktop
and web startup paths. That also removes the hidden extra editor that
currently stays behind after a document opens. Browser tests then find
exactly one editor.

### Opening a single file

**Open file** on the start screen opens one AsciiDoc file in the editor
with no project. Included files and images outside it aren't available,
as with today's draft. The writer saves with **Save .adoc** in the web
build, and back to the same file on the desktop. A single file is not
added to the project list.

The browser tests keep loading documents this way, so the standalone
fixtures need only a new first step: choose **Open file** on the start
screen instead of using the draft's file input.

### Removing the single-file build

`cargo review` stops producing `target/review/AsciiDoc Editor.html`, and
the `data-asciidoc-review` startup, its bundled `assets/review.adoc`
draft, `offline-review-workflows.mjs` and the "Single-file editor" group
in `core.mjs` are removed. The Windows ZIP is unchanged. README and
`docs/development.md` stop describing the single-file build.

### Missing projects

A project whose folder no longer exists, or whose permission was revoked,
stays in the list, marked unavailable, with **Locate…** and **Remove from
list**. Removing a project from the list never deletes files.

## Constraints

- Follow AGENTS.md. Use no sample-specific names or layouts. Tests create
  their own synthetic projects with varied layouts. New browser checks
  must run in the core tier (`node tests/compatibility/core.mjs`).
- Keep the service's existing CLI (`--project-root`, `--document`). Scripts
  and tests use it. The no-project launcher mode is added beside it.
- Every new user-facing string is in English and Swedish (`assets/sv.tsv`).
- Docs follow the writing style in AGENTS.md.

## Settled during review (designer's calls)

- `cargo project --project-root … --document …` keeps opening straight
  into the editor, with no start screen.
- Desktop project windows read and write `settings.json` through their
  project service, so a language change in the editor is saved there.
- The browser folder walker, which skips dot files, lets
  `.asciidoc-editor.json` through.
- Options that run code, such as `require`, stay out of the dot file for
  now.

## Left to the builder

- How the launcher and the desktop app talk when a project is opened. One
  option is the callback the service already uses for language changes.
- Whether starting project services moves into the service crate, so that
  `cargo project` with no arguments can act as a launcher in development,
  or stays in the desktop app.
- The start screen's look, within the existing editor styles.
- How folder handles in IndexedDB are keyed and refreshed.
- How project ids are made, and how a folder already in the list is
  recognized.
- Which publishing options move into the dot file now (see above).
- Test structure, as long as it fits the core-tier rules.
