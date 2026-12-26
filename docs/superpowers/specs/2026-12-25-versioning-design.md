# Design: versions, backup and shared text (MVP)

Status: draft, waiting for approval · 2026-12-25

## Intent

A technical writer who has never used Git can keep named versions of their
documents, see what changed between two versions as rendered pages, go back
to an earlier version, and have everything backed up to Azure DevOps or
GitHub. The app uses Git for all of it and never shows Git to the writer.

The people who will use it are a support team's writers. In the MVP, each
project has **one writer who works alone** and looks after all its
documents. It should feel like something that works out of the box and is
used every day.

## Goals

1. **Save version** records the project with a short note.
2. A **timeline** per document lists its versions.
3. **Compare** shows two versions side by side as rendered pages with the
   differences highlighted. It never shows source code.
4. **Restore** brings an earlier version back without losing anything.
5. The writer signs in to Azure DevOps or GitHub **in their browser**, once.
6. The writer **finds and opens** their projects from either service.
7. Every version is **backed up** by itself when the project is connected.
8. When a change to shared text affects other documents, the app **says
   which ones** and lets the writer choose.
9. **Local projects keep working** as they do now, and can have versions
   without any account.

## Non-goals for the MVP

These come later. The design must not block them (see "Room for later").

- Publishing a local project to a new Azure DevOps or GitHub repository.
- Branches for documents or variants, and rules that carry changes between
  them.
- A guided tool that combines two similar files into one.
- Several writers in one project: reviews, approvals, pull requests, locks.
- Comparing PDFs. The comparison uses the page the editor shows.
- Azure DevOps Server and GitHub Enterprise Server on a company's own
  servers.
- Versions in the static browser build. They work in the desktop app and
  under `cargo project`, which share the project service.

## Anti-goals (a failure even if it technically works)

- The writer meets a Git word: commit, branch, push, pull, merge, rebase,
  HEAD, or a commit number. This includes error messages.
- Anything the writer has saved is lost, overwritten or rewritten without
  being asked.
- Work stops because the network or the service is unavailable.
- An access token reaches the page, a log, a settings file or the project
  folder.
- The app starts version history in someone's existing folder, or starts
  sending an existing folder's history to a service, without asking.
- The app rewrites history that has been backed up. It never force-pushes.

## Approaches considered

**A. One line of versions for the whole project (chosen).** Each version
records the whole project. A document's timeline is the part of that line
that touched the document or something it includes. Documents that differ
slightly share files and mark the differences with AsciiDoc conditions, so
a shared change reaches all of them at once. It is the least to build and
has nothing to merge when one writer works alone.

**B. One branch per document, with sub-branches for variants.** Rules in
the configuration would carry changes from a document to its variants. It
allows variants to differ freely, but every shared change must be copied
between branches, and a copy can conflict. Git also only carries changes
between versions of the *same* file, so each variant would have to keep the
same file names on its own branch. Not in the MVP. It stays possible later
for variants that conditions can't express.

**How the app reaches Git.** Chosen: run a bundled `git` program from the
project service. Rejected: `gix`, which can't push yet, and `git2`, which
can't fetch old pictures only when needed and doesn't include LFS.

**How the writer signs in.** Chosen: Git Credential Manager (GCM), which
comes with the bundled Git. It opens the browser, keeps the token in the
system's credential store and renews it. Rejected for now: our own app
registrations with Microsoft and GitHub. They would let the app list Azure
DevOps organizations by itself, but they need registering, maintaining and,
in some companies, an administrator's approval. Personal access tokens and
SSH keys are rejected: writers would have to make and renew them.

## What the writer sees

The sketches show content and wording, not the final look.

### Turning on versions

**A new project** made with **Create project…** has versions from the start.
The dialog gains the writer's name and email, filled in from last time.

**An existing local folder** without history opens as it does now. The
Versions panel offers to start:

```text
Versions
Keep a history of this project so you can compare
and restore earlier versions.

Project name   [ Field guide          ]
Your name      [ Kim Berg             ]
Your email     [ kim@example.com      ]

[ Start keeping versions ]
```

Starting records the first version, named **First version**. If the writer
declines, the project works as before.

**A folder that already has Git history** shows it at once, read-only. The
panel asks once before it adds anything:

```text
This project already has a history, and it is connected to
Azure DevOps (contoso / field-guides).

[ Use it and back up ]  [ Use it on this computer only ]
```

The same step asks for the writer's name if the app doesn't know it.
Starting versions in a folder without a settings file also creates one, with
the main document and themes that the app already found for it.

### Saving a version

**Save** works as it does today and writes the file. **Save version** first
saves all open documents and then records the project:

```text
Save version

What changed?  [ Updated the tipping warning           ]

Included in this version
☑ Safety chapter          text
☑ Operation guide         text
☑ hatch-lock.png          picture replaced

[ Save version ]   [ Cancel ]
```

- The note is filled in with a suggestion made from the changed section
  titles and pictures. It is required, but the suggestion is enough.
- Every changed file in the project is listed and ticked, also files that
  another program changed. An unticked file stays changed and is offered
  again next time.
- If nothing has changed, **Save version** is unavailable and says so.

### The timeline

```text
Versions · Field guide        ☐ Show the whole project
──────────────────────────────────────────────────────
● Now           Changes since the last version
○ Today 14:10   Updated the tipping warning
                Also changed 3 other documents
○ 12 Dec        New pictures for chapter 2
○ 3 Dec         First version

[ Compare ]  [ Restore… ]              ✓ Backed up
```

- The document's timeline has the versions that changed the document, the
  text it includes at any depth, or the pictures it shows.
- **Show the whole project** lists every version.
- It works out "includes" and "shows" from the document as it is now. A
  file that the document no longer uses appears only in the whole-project
  list. That is a known limit of the MVP.

### Comparing

Choosing a version and **Compare** compares it with **Now**. The writer can
choose another version for either side.

```text
12 Dec · New pictures for ch. 2  │  Now
─────────────────────────────────┼────────────────────────────────
Check the hatch                  │  Check the hatch
Make sure the hatch is [shut].   │  Make sure the hatch [locks].
[ old picture ]                  │  [ new picture ]
                                 │  [Never lift the hatch alone.]
─────────────────────────────────┴────────────────────────────────
Change 1 of 3   [ Previous ] [ Next ]       ☐ Only changed sections
```

- Both sides are the assembled document, with included text in place, drawn
  as in the rich text view and read-only. They scroll together.
- Added, removed and changed words are marked. Colour is never the only
  sign: marks also differ in shape or text for screen readers and
  colour-blind writers.
- Paragraphs, headings, list items, table rows and admonitions are matched
  first. Words are compared inside a matched pair. An unmatched block is
  shown as added or removed.
- **Pictures are compared by their content.** A picture replaced under the
  same name is a change. Both are shown.
- A moved section is shown as removed and added. Recognizing moves is not
  in the MVP.
- Changes that don't show on the page, such as a comment, are counted in one
  line: **2 changes don't affect the page**.
- Both sides use the preview settings from **Preview variant…**.

### Restoring

```text
Restore "12 Dec · New pictures for chapter 2"?

These files go back to how they were:
☑ Field guide
☑ Safety chapter      also used in 2 other documents:
                      Operation guide · Quick start
☑ hatch-lock.png

Your current text is saved as a version first.
[ Restore ]   [ Cancel ]
```

- Restore covers the document, its included text and its pictures as they
  were in that version. The writer can untick files.
- Changes that aren't in a version yet are first saved as one, named
  **Before restoring**. The restored content is then a new version. Nothing
  leaves the timeline.
- Files the old version didn't have are left in the folder.
- Open tabs show the restored text. If an open document has unsaved edits,
  they are saved first, so they are part of **Before restoring**.

### Signing in and finding projects

The start screen gains **Open from Azure DevOps or GitHub…**:

```text
Where is the project?
( ) Azure DevOps   Organization address [ dev.azure.com/contoso ]
( ) GitHub

[ Sign in with your browser ]
```

1. The writer signs in on the service's own page in the system browser. The
   app never sees the password. Next time, no sign-in is needed until the
   service asks for it.
2. Azure DevOps needs the organization's address once, because the sign-in
   depends on it. The app accepts any link from that organization, also
   `…visualstudio.com`, and remembers the address. GitHub needs nothing.
3. The app lists the projects the writer can open, with a search field. For
   Azure DevOps these are the repositories in the organization, shown under
   their project's name.

```text
Projects in contoso          Search [ field        ]
Support documentation
   field-guides
   quick-starts
Training
   field-exercises
[ Open ]
```

4. The app suggests a folder on this computer, the writer accepts or
   changes it, and the project downloads with visible progress. It then
   opens as any folder does today: the trust question, and a choice of main
   document if the project has no settings file.
5. The project appears in **Recent projects** and opens from there offline.
   Opening it again from the list finds the existing folder and doesn't
   download a second copy.

### Backup

Backup is automatic for a project that was opened from Azure DevOps or
GitHub in the app, and for an existing folder after the writer chose **Use
it and back up**.

| The panel says | When |
| --- | --- |
| **✓ Backed up** | Every version is at the service |
| **Backing up…** | Versions are being sent |
| **Waiting for a connection** | Offline. The app tries again by itself |
| **Sign in to back up** | The sign-in has expired. A button opens the browser |
| **Can't back up** | The service refused. The reason is in plain words, with what to do |
| **On this computer only** | The project isn't connected, or backup is off. If there is a reason, the panel says it |

On opening a connected project, the app gets newer versions from the
service, for example those the writer made on another computer. When there
are new versions on both sides, the app places the ones that haven't been
sent after the ones from the service, so the line stays straight. If both
sides changed the same file, the writer sees both rendered versions and
chooses one per file. The other stays in the timeline.

Saved changes that aren't in a version yet are common, because **Save** and
**Save version** are separate. If newer versions change any of those files,
the app first records the changes as a version named **Before getting newer
versions**, and then does the same as above. If they don't, the changes stay
as they are.

A project in a subfolder of a larger repository has versions on this
computer only. Sending and getting always concern the whole repository, so
backup would reach files outside the project.

### Changing shared text

When the writer saves a file that other documents also include:

```text
This text is also used in 3 other documents:
Operation guide · Quick start · Training guide

[ Update all 4 ]   [ Only this document ]   [ Cancel ]
☐ Always update all in this project
```

- **Update all** saves the shared file. It is the default.
- **Only this document** keeps the old text for the others and the new text
  for this one, by placing a condition around the changed blocks. The page
  looks right in both, and the editor's **Content condition** can edit it.
- When a change can't be split that way, for example inside a table row,
  **Only this document** is unavailable and says why.
- "This document" is the main document whose assembled page the writer is
  editing. If the shared file is open in its own tab, only **Update all** and
  **Cancel** are offered.
- "Other documents" are the AsciiDoc files that no other file includes, and
  the project's main document.
- The question comes once per file until the document is closed. Later saves
  follow the same answer, and the status area says which one is in use.
- The tick box turns the question off for the project. A line in the status
  area still says **Updated 4 documents**.
- A file with an include that the app can't work out might be used in more
  places. The app then adds **and possibly others**.

## Settings

Project settings live in `.asciidoc-editor.json` and travel with the
project. `version` and `document` are required, as today. The new fields are
optional, so existing files stay valid at `version: 1`, and older apps keep
fields they don't know.

```json
{
  "version": 1,
  "document": "docs/guide.adoc",
  "name": "Field guide",
  "versions": {
    "branch": "main",
    "backup": "automatic",
    "sharedText": "ask"
  }
}
```

| Field | Meaning |
| --- | --- |
| `name` | The project's display name. The folder name is used if it's missing |
| `versions.branch` | The one Git branch the app uses. Set when versions start or the project is first opened |
| `versions.backup` | `automatic` or `off`. Without it, the app asks, except for projects it downloaded |
| `versions.sharedText` | `ask` or `updateAll` |

The settings file is part of the history, so another branch may not have it.
The app therefore keeps a copy of `versions.branch` in the repository's own
local Git settings and trusts that one. Opening a project never changes the
settings file. The app writes it when versions start, or as part of the next
version.

If the folder is on another branch than `versions.branch`, because someone
used Git directly, the app doesn't switch. Versions become read-only, and
the panel says that the project was changed by another tool and offers
**Go back to the project's own versions** if no files have changed.

The writer's name, email, Azure DevOps organization and download folder are
personal. They go in the per-user `settings.json`.

## How it fits the code

- **Project service** (`service/`): a new module owns everything about Git
  behind an interface in the app's terms: status, save version, list
  versions, read a file from a version, restore, get, send. Only it runs
  `git`. Each service still reaches one project folder only.
- **Launcher** (`service/src/launcher.rs`): signing in, listing projects and
  downloading one. These run before a project exists.
- **Editor**: a new optional `Versions` port beside `Reader` and `Writer` in
  `src/project.rs`. A host that doesn't supply it shows no version controls.
- **Old versions** are read through the existing `Reader` interface. They are
  never opened in the editor: a main document without a revision is still
  editable there, as a local draft. Their pictures come from a read-only
  address in the project service.
- **Compare** is its own component. It must not be added to `App`. It uses
  `src/page_view.rs` in its read-only form. Equations are
  drawn only by the editable view today, so the comparison needs that step
  too.
- **The start screen** goes through the `Workspace` interface in
  `src/start/port.rs`. The browser adapter reports that it can't connect,
  and the button is hidden.

### Running Git safely

- Tokens: `git credential fill` gives the service a token for its calls to
  the Azure DevOps and GitHub APIs. It stays in memory and is never logged.
- GCM is set to use the service's own sign-in (`azreposCredentialType=oauth`)
  so that it never creates a personal access token.
- A project folder's own Git settings can name programs to run, or send data
  somewhere else. On every call the app overrides or refuses hooks, file
  monitors, credential helpers, SSH and signing commands, filters other than
  LFS, custom diff and merge programs, and rewritten addresses. Git never
  asks questions in a terminal.
- Turning off hooks also turns off the step that uploads LFS files. The app
  uploads them itself before it sends versions, and says **Backed up** only
  when both have arrived.
- A connected folder may use an SSH address. The app uses the matching HTTPS
  address for its own calls and doesn't change the folder's setting.
- Old files are read with their filters applied, so LFS pictures and line
  endings are the same as in the folder.
- The app passes the writer's name and email on each call. It doesn't change
  the computer's Git settings.
- Git locks and saving use one queue per project, so a file is never written
  while a version is being recorded.
- Versions apply to the project folder. If that is a subfolder of a larger
  repository, files outside it are never recorded or restored.
- Existing `.gitignore`, `.gitattributes` and LFS rules are respected. Line
  endings of untouched files don't change.
- The first download skips old file contents, so it is small. The app then
  gets old text in the background, and old pictures when they're needed.
  Azure DevOps can't skip files by size, so the app chooses by file type.
  Offline, Compare shows a placeholder for a picture that hasn't been
  downloaded, and Restore says which files need a connection and changes
  nothing.

### Packaging

The desktop packages include `dugite-native`, the Git distribution made for
GitHub Desktop. It has Git, Git LFS and GCM for Windows and macOS. `cargo
review` pins it by version and hash, as it does Ruby. It adds roughly
40–65 MB. Its licence texts and the offer of source code go in the package.
From a checkout, `cargo project` uses the `git` on `PATH`, or `--git` to
name one. Without Git, everything except versions works, and the panel says
what is missing.

## Stages

Each stage is useful by itself, gets its own plan, and can be released.

1. **Versions on this computer.** Start keeping versions, save, timeline,
   compare, restore, and the bundled Git. Works for every local project.
2. **Azure DevOps and GitHub.** Sign in, find and open projects, backup.
3. **Shared text.** The question on saving, and **Only this document**.

Stage 2 starts with a small test, before anything is built on it: sign in
with GCM on a Windows PC and a Mac in the real organization, list its
repositories with that token, download one without its old contents, and send
a version with an LFS picture. The documentation and
GCM's source say this works, but nobody has tried it for this app. If the
organization blocks it, the fallback is our own app registration.

## Risks

| Risk | What we do |
| --- | --- |
| A company's rules block the browser sign-in | Test first in stage 2. GitHub organizations may need an owner to approve GCM |
| The branch only accepts pull requests, so backup is refused | Say so in plain words and keep versions on the computer. Check the setting before rollout |
| Large edits look like everything changed | Match blocks before words, and test on documents with heavy edits |
| Someone uses Git directly in the same folder | Read the state fresh every time, and refuse rather than guess |

## Room for later

- **Publish a local project.** Stage 1 gives every local project a history,
  a name and an author. Publishing then creates a repository through the
  same sign-in, and sends what is there.
- **Branches for documents and variants.** `versions` can gain a list of
  documents, each with its own branch, the document it follows and a rule
  for carrying changes over. The Git module's interface takes the line of
  versions to work on as a parameter from the start, even though the MVP has
  only one.
- **Combining similar files** builds on the same conditions as **Only this
  document**.

## Constraints

- Follow AGENTS.md. No sample-specific names or layouts. Tests make their
  own projects, with varied folders, extensions and structures.
- The core browser checks can't assume Git. Checks that need it use
  `available("git")`, skip clearly, and are listed in `docs/development.md`.
- Tests use a repository in a temporary folder as the service, and a local
  stand-in for the Azure DevOps and GitHub APIs. They never need an account.
- Every new text is in English and Swedish (`assets/sv.tsv`).
- `docs/authoring.md` and the README describe versions in the writer's
  words.

## Decided by the project owner

- Git stays hidden. One straight line of versions, one writer per project.
- Azure DevOps and GitHub, with sign-in in the browser and project discovery.
- Local projects stay, and start with a `git init` and some project details.
- Publishing a local project to a new repository comes later.
- When shared text changes, the app names the other documents. Updating all
  of them is the normal case, and the behaviour is a setting.

## Settled during review (designer's calls)

- An existing folder with a history is asked about once before the app adds
  versions or sends anything. Projects downloaded in the app back up by
  themselves.
- Unversioned changes are recorded before newer versions are placed in the
  folder.
- A project in a subfolder of a repository isn't backed up in the MVP.
- **Only this document** needs the assembled document open.

## Left to the builder

- The look, within the existing editor styles, after mockups of the
  timeline and the comparison.
- How a condition identifies one document. A named attribute in the main
  document's header is preferred over the file name, so renaming is safe.
- The matching method in the comparison, and where it runs.
- How the list of documents that use a file is kept up to date.
- The addresses and formats between the editor and the services.
- How often the app looks for newer versions while a project is open.
