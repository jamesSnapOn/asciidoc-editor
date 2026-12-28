# AsciiDoc Editor

AsciiDoc Editor runs in a browser and as a Tauri desktop app on Windows
and macOS. All three use the same Rust editor and project service.
You can open a folder of AsciiDoc files, edit text and images directly on
the page, choose a publishing template and check page breaks in
**PDF preview**. You can also save versions of a project, compare them page
by page and bring an earlier one back. The app saves your work as AsciiDoc
files. You can leave **Source** closed.

We're inviting technical writers to try the app. Tell us which tasks you
can complete on your own and where you need help. The writing guide and
feedback checklist are in Swedish.

- **Writers** · [Windows](#open-the-editor-on-windows) · [Mac](#open-the-editor-on-a-mac) · [Open a project](#open-a-project) · [Skriva och redigera en manual](docs/authoring.md) · [Prova AsciiDoc Editor](docs/technical-writer-review.md)
- **Developers** · [Quick start](#quick-start-from-a-checkout) · [Run the browser editor](#run-the-editor-in-a-browser) · [Build the apps](#build-the-desktop-apps) · [Releases](docs/development.md#desktop-releases) · [Run the tests](docs/development.md#low-resource-local-checks)

![A writer editing a bulleted list with the list controls open in Properties](docs/images/desktop-workspace.png)

## Quick start from a checkout

These steps run the editor from this repository so you can try the start
screen and projects. Run every command from the repository root. The
commands are the same on Windows and Mac unless a step says otherwise.

### Set up once

1. Install the compiler tools for your system.
   - **Mac:** run `xcode-select --install`.
   - **Windows:** follow the
     [Tauri setup instructions](https://v2.tauri.app/start/prerequisites/#windows)
     to install the C++ build tools and WebView2.
2. Install [Rust with rustup](https://rustup.rs/).
3. Add the WebAssembly target and Trunk, which builds the web editor:

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --version 0.21.14 --locked
```

### Run it in a browser

You need Chrome or Edge. Build the web editor, then start the project
service:

```sh
trunk build --locked --dist target/preview
```

```sh
cargo project
```

The first build takes a few minutes. When the terminal prints the address,
open [http://127.0.0.1:8081/](http://127.0.0.1:8081/). You see the start
screen. Press **Ctrl+C** in the terminal to stop the service.

After you change the editor's code, run the first command again and reload
the page. See [Run the editor in a browser](#run-the-editor-in-a-browser) for
other ways to start.

### Run it as a desktop app

On a Mac:

```sh
tools/run-mac-app.sh
```

On Windows:

```powershell
powershell -ExecutionPolicy Bypass -File tools\run-windows-app.ps1
```

The script builds the web editor and the app, puts them together in
`target/tauri-dev` and starts the app. The first build takes a few
minutes. The app opens the start screen. Choose **Quit** in the app to
stop it. After you change the code, run the script again.

You can edit and save without any other tools. If you click **PDF preview**
and it says that Asciidoctor PDF is missing, see
[Install the PDF publisher](docs/development.md#install-the-pdf-publisher).
[Versions](#keep-versions-of-your-project) need Git 2.31 or later on your
`PATH`. On a Mac, the compiler tools include it. On Windows, install
[Git for Windows](https://gitforwindows.org/).

### Try the start screen

1. The start screen shows **Open folder…**, **Create project…** and
   **Open file…**. **Recent projects** says **No recent projects.**
2. Click **Create project…**, type a **Project title** such as `Test` and
   **Your name**, click **Create** and choose an empty folder. The editor
   creates a `test` folder there and opens `test.adoc`. In the desktop app, the
   document opens in its own window and the start screen closes.
3. Go back to the start screen. In the desktop app, close the document's
   window. In a browser, open
   [http://127.0.0.1:8081/](http://127.0.0.1:8081/) again. The start screen
   shows **Test** in **Recent projects**.
4. Click **Test**. The document opens again.
5. Go back to the start screen, click the globe and choose **Svenska**.
   Quit the app, or reload the page, and open it again. The start screen is
   still in Swedish.

To try a folder of your own AsciiDoc files, click **Open folder…**. See
[Open a project](#open-a-project).

The desktop app and `cargo project` share one list. To start again with an
empty list, stop both and delete the
[settings file](docs/development.md#the-settings-file).

## Open the editor on Windows

You'll need a 64-bit Windows PC with the Microsoft Edge WebView2 Runtime.
Windows 11 includes it.

1. Download
   [AsciiDoc-Editor-Windows-x64.zip](https://github.com/jamesSnapOn/asciidoc-editor/releases/latest/download/AsciiDoc-Editor-Windows-x64.zip),
   or use the ZIP file that someone sent you.
2. In File Explorer, right-click the ZIP file and choose **Extract All…**.
3. Choose a folder where you can save files and click **Extract**.
4. Open that folder and double-click **AsciiDoc Editor.exe**. Keep the
   **runtime** folder and the other files alongside the app.
5. The app isn't signed, so Windows may show **Windows protected your PC**.
   Click **More info** and then **Run anyway**.
6. [Open a project](#open-a-project).

The ZIP file contains the editor and the tools it uses to create PDFs and to
keep versions. You don't need a terminal or a separate server. If the app
won't start, check that you extracted the whole ZIP file. If the window stays
blank, tell us what happened and include any message you saw.

## Open the editor on a Mac

You'll need a Mac with Apple silicon and macOS 11 or later, or macOS 13 or
later if your project keeps files with Git LFS. For a Mac with an Intel
processor, [run the app from a checkout](#quick-start-from-a-checkout).

1. Download
   [AsciiDoc-Editor-Mac-arm64.zip](https://github.com/jamesSnapOn/asciidoc-editor/releases/latest/download/AsciiDoc-Editor-Mac-arm64.zip)
   and double-click it in Finder to extract it.
2. Drag **AsciiDoc Editor.app** to your **Applications** folder and
   double-click it.
3. The app isn't signed, so macOS says that it can't verify the app. Click
   **Done**.
4. Open **System Settings → Privacy & Security**, scroll down to the message
   about AsciiDoc Editor and click **Open Anyway**. You do this once for each
   version you download.
5. [Open a project](#open-a-project).

The app contains the tools it uses to create PDFs and to keep versions.

## Open a project

A **project** is a folder that contains your AsciiDoc documents and the
files they use: other AsciiDoc files they include, images and, optionally,
publishing templates. The editor doesn't expect any particular folder
layout. Choose the top folder that holds everything your document refers
to, so that relative paths such as `../images/photo.png` stay inside the
project.

When the app starts, you see the start screen. It shows **Open folder…**,
**Create project…** and **Open file…**, with your **Recent projects**
below them. The first time, the list says **No recent projects.**

### Open a folder

1. Click **Open folder…** and select the project folder.
2. If the folder has a [`.asciidoc-editor.json`](#project-settings) file,
   the editor opens the main document it names. Skip to step 4.
3. Otherwise the start screen asks for the **Main document**. Choose the
   document to open first. If the folder has only one AsciiDoc document,
   it's already selected. **Save these settings in the project folder** is
   selected, so the editor writes `.asciidoc-editor.json` into the folder.
   The file names the main document. In the desktop app, it also lists the
   PDF theme folders the editor found. Clear the box to remember the choice
   on this computer only. Click **Open**.
4. The first time you open a folder in the desktop app, a confirmation
   window asks whether you trust the project. Check the folder and click
   **OK**. The app remembers this for that folder and doesn't ask again.
   If you click **Cancel**, nothing opens, and the app asks again next
   time. When you choose **Save to project**, the app updates the files in
   that folder.

The document opens in the editor. The project now appears at the top of
**Recent projects**. Next time, click its name in the list to open it.

### Create a project

1. Click **Create project…**.
2. Type a **Project title**, for example `Field guide`.
3. Type **Your name**. You can leave **Your email (optional)** empty. Both
   are kept with each version you save, and the app fills them in the next
   time.
4. Click **Create** and choose the folder to create the project in.

The editor creates a folder named after the title, for example
`field-guide`. Inside it, you'll find a document such as
`field-guide.adoc`, with the title as its heading, and a
`.asciidoc-editor.json` file. The new document opens, and the project
appears in **Recent projects**. The project has its
[first version](#keep-versions-of-your-project) from the start. If the form
asks only for a title, versions aren't available, and the project is created
without them. If the folder you chose already contains a
folder with that name, and it isn't empty, the editor shows a message.
Choose another title, or open that folder with **Open folder…**.

### Open a single file

Click **Open file…** and choose one AsciiDoc file (`.adoc`, `.asc`,
`.asciidoc`, `.ad` or `.txt`). The file opens without a project, and it
isn't added to **Recent projects**. The desktop app may first ask whether
you trust the file's folder. There, **Save to project** writes back to
that file.

### When a project is missing

If you move, rename or delete a project's folder, its row in **Recent
projects** shows **Unavailable**.

- Click **Locate…** and choose the folder where the project is now. The
  project opens from there, and the list remembers the new place.
- Click **Remove from list** to take the project off the list. This never
  deletes any files.

The [static browser build](#work-on-the-editors-own-code) can't tell that a
folder has moved. When you click the project, the start screen says that the
project folder is missing, and the row stays.

### Switch projects

**On Windows or Mac**, each project opens in its own window, and the start
screen closes. To show the start screen again, choose
**File → Open project…** on Windows, or **AsciiDoc Editor → Open project…**
on a Mac. If you choose a project that's already open, its window comes to
the front. When you close the last project window, the start screen
appears. Closing the start screen while no project is open quits the app.

If a document opens as soon as you start the app, the app came with a
project included, and you're working in that copy. That project isn't
listed in **Recent projects**. **Open project…** still shows the start
screen.

**In a browser**, a project opens in the same tab as the start screen. To
open another one, go back to the address where you started, such as
[http://127.0.0.1:8081/](http://127.0.0.1:8081/).

### Browse the project

Click the project name in the upper left to browse the project's folders,
documents and images, and open another document. Each document opens in a
tab inside the editor. If you see filenames in the document, turn off
**Show included references**. The toolbar's **Open file** button imports
one file. Use the project menu to keep the document connected to the files
it includes, its images and its templates.

To find a picture, click the project name and choose **Images**. The gallery
shows thumbnails from the current folder and its subfolders. Click a thumbnail
to see a larger preview. Choose **Insert image** to set its description and
size, or **Back to files** to keep browsing. Choose **Images** again to show
documents and folders.

Type part of a filename to narrow the results. A pattern such as `*.png`
finds both `.png` and `.PNG` files in this folder and its subfolders.
Switch between **Thumbnails** and **List view** without clearing the search.

### Add images and other files

You don't have to copy files into the project folder yourself.

- **From the project list.** Click the project name and open the folder the
  files belong in. Click **Import files…** and choose one or more files. The
  editor copies them into the folder. Images and documents appear in the
  list. Other files are copied too, and a message confirms it.
- **While you write.** Choose **Insert image**, then **Choose image…**, or
  paste or drop an image on the page. The form shows where the image is
  saved under **Save in project folder**. It suggests the document's image
  folder, or an `images` folder beside the document. Type another folder or
  click **Browse project folders…**. A folder that doesn't exist yet is
  created. Select **Embed in the document instead** to keep the image inside
  the AsciiDoc file.
- **In other forms.** Buttons such as **Choose project image…** open the
  same list, with the same **Import files…** button.

The original files stay where they are, and nothing in the project is
replaced. If a different file already has the name, the copy gets a number,
such as `pump-2.png`.

The project must be writable. A project opened with `--read-only`, or in a
browser that only allows reading, doesn't show these choices.

### Project settings

A project can keep its settings in a `.asciidoc-editor.json` file in the
project folder. The file travels with the folder, so the project opens the
same way on another computer or from a Git repository. **Create project…**
writes one, and **Open folder…** offers to. You can also write it
yourself:

```json
{
  "version": 1,
  "document": "docs/guide.adoc",
  "templates": ["pdf-themes"],
  "writerTemplates": ".editor-templates",
  "name": "Field guide",
  "versions": { "branch": "main" }
}
```

- `version` is the format version and is required. Use `1`. If a newer
  version of the editor wrote the file, this version opens the project
  read-only.
- `document` is the main document. It opens when you open the project.
- `templates` lists folders of PDF themes. It can be empty.
- `writerTemplates` is optional. It names the folder where writers save
  their own copies of themes.
- `name` is optional. It's the name of the project. The toolbar and **Show the
  whole project** show it. **Recent projects** shows it once you have opened
  the project with that name. The editor writes the name you give when you
  [turn on versions](#turn-on-versions).
- `versions.branch` is there when the project has versions. It says which
  line of the project's history they are on. The editor writes it, so leave
  it as it is.

Write paths relative to the project folder, with `/` between folder names.
Every path must stay inside the project folder. If a path leads outside it,
or the file isn't valid JSON, the project doesn't open, and the message
names `.asciidoc-editor.json`.

Opening a project never changes an existing `.asciidoc-editor.json`. The
editor changes it only when you turn on versions. It then adds
`versions.branch`, and `name` if the project had no history before. It keeps
your other settings, though their order can change. If there is no file, it
writes one. To change anything else, edit the file yourself.

Without the file, the desktop app looks for PDF themes in folders named
`_themes` or `themes` at the project root, and `themes` beside the main
document, if they exist. With the file, it uses only the folders listed in
`templates`. When the editor saves the file for you, it lists the theme
folders it finds then, and sets `writerTemplates` to `.editor-templates`
if there are any. The desktop app and the browser build use the same rule.
If you add a theme folder later, add it to `templates`.

### Choose the language and appearance

Click the globe in the toolbar or on the start screen and choose
**English** or **Svenska**. This changes the menus and controls. Your
document and its PDF keep their original language.

Choose **System** to follow your computer's display settings, or choose
**Light** or **Dark**. The page stays white in all three modes. The app
remembers your choices and your **Recent projects** on this computer. They
never go into a project folder. The desktop app and `cargo project` keep them
in the same [settings file](docs/development.md#the-settings-file).

## Edit, save and check a document

In **Rich text**, click where you want to write. Text from included files
appears in place, and you can edit it directly in the document. To work on
an included file separately, choose **Show included references** and
click its filename. Hover over the filename to see three actions.

- **Open included file** opens a tab or takes you to the existing tab.
- **Edit include** lets you change the file or choose which parts to include.
- **Remove reference** removes this occurrence from the document. The file
  stays in the project. Use **Undo** to put the reference back.

The side panel has the tabs **Edit** and **Versions** in a project that can
keep [versions](#keep-versions-of-your-project). Otherwise it shows what is
on **Edit**, without tabs. **Edit** has two sections. **Outline** lists the
headings and, under each one, its paragraphs, lists, tables, images and
other blocks. Click an entry to go to that part of the page. **Properties**,
below it, shows what you can change about that part. When you click on the
page instead, **Outline** highlights the part you clicked. In a long
document, choose **Headings only**.

Drag the panel's left border to change its width. Drag the border between
the two sections to give one of them more room. Double-click a border to
reset it. The editor remembers both sizes.

Each open file has a tab above the toolbar. Click a tab to return to a
draft. A dot marks unsaved changes. Click **×** to
close a tab. **Show included references** is highlighted while filenames
are visible. Click it again to read the assembled text.

To start with a blank page, choose **New document**. Enter a title. Under
**File name** and **Folder in project**, the editor suggests a name from the
title and the folder of the document you have open. Change them if you like.
Select a template and click **Create document**. The editor saves the file
in the project and opens it in a tab. It's also in the project list and in
Finder or File Explorer. If the name is taken, the editor asks for another
one. The
[writing guide](docs/authoring.md) covers lists, links, images, tables,
reusable text and page layout.

### Save your work

Save before closing the window. If you edited both the document and a
file it includes, use **Save to project** and **Save included edits**.
**⌘S** on a Mac, or **Ctrl+S**, saves both.

| What you edited | Choose | What happens when you save |
| --- | --- | --- |
| Any file open in its own tab | **Save to project** | The app updates the file open in that tab. |
| Text from an included file, inside the document that includes it | **Save included edits** | The app updates the included file. Other documents that include it will also show your changes. |
| A file you opened with **Open file** while a project is open | **Save to project…** | Choose a file name and a folder. The app saves a copy in the project, and you continue in that copy. The original file doesn't change. |
| A copy you want to keep separately | **Download a copy** | The app saves a single file in your download folder. Linked images and included files stay in the project. The Mac and Windows apps show where the copy is. |
| A document without a writable project | **Save .adoc** | The app saves a single file in your download folder. |

The desktop app isn't sandboxed. It saves project files directly in the
folder you opened, so other programs see them at once.

### Keep versions of your project

A version keeps the project as it was when you saved the version, with a note
about what changed. You can compare a version with today's document and
restore it. **Save to project** keeps only the latest text, so save a version
when you have finished a piece of work.

Versions stay on this computer, inside the project folder.

- **They aren't a backup.** If the disk breaks, the versions are gone too.
  If you delete the project folder, you delete its versions. Keep backing up
  the folder as you do today.
- They work in the desktop app and in the
  [browser editor that `cargo project` starts](#run-the-editor-in-a-browser).
  The [static browser build](#work-on-the-editors-own-code) has no versions.
  A file that you open with **Open file…** on the start screen has none
  either.

#### Turn on versions

A project that you make with **Create project…** already has versions. In
another project, you turn them on yourself. The editor never does it for you.

1. Open the project and choose **Versions** at the top of the side panel. The
   **Save version…** button in the toolbar leads to the same place.
2. Check the **Project name** and type **Your name**. You can leave
   **Your email (optional)** empty. Your name and email are kept with each
   version you save.
3. Click **Start keeping versions**. The panel says **Versions are turned on,
   and the first version is saved.** The timeline shows **First version**,
   which has the files in the project folder as they are now.

#### Save a version

1. Click **Save version…** in the toolbar or at the bottom of **Versions**.
   The editor first saves every open document. Then a window shows what has
   changed in the whole project.
2. Under **What changed?**, keep the suggested note or write your own.
3. Look through **Included in this version**. Clear the box beside a file to
   leave it out. The file keeps its changes and is in the list the next time.
4. Click **Save version**. The window closes, the status bar says **The
   version is saved.** and the version is in the timeline.

When there is nothing to save, the button is dimmed. Point to it to read
**Nothing has changed since the last version.**

If another program changes a file that you have open, the page keeps the older
text until you click **Open the project again** in the side panel, or close the
project and open it again.

#### Read the timeline

1. Choose **Versions** in the side panel. **Now** is at the top, with the
   newest version below it. **Now** says whether anything in the document
   has changed since the last version.
2. Click a version. You see the date and time, who saved it and how many
   files it changed. The page stays as it is.
3. Select **Show the whole project** to see every version. Otherwise you see
   only those that changed the document, its included files or its pictures.
4. If the list is long, click **Show earlier versions** below it.

A document that you rename or move starts a new timeline. You find its
earlier versions under **Show the whole project**. The editor can't show or
restore them for the document under its new name.

#### Compare versions

1. Click a version in the timeline and then **Compare with now**. The two
   pages show side by side, with the older one to the left. **Now** includes
   text that you haven't saved.
2. Look for the bars in the margin. New words are underlined and removed words
   are struck through. A picture with new content says **Picture replaced**,
   even if its file name is the same.
3. Click **Next** and **Previous** to go from change to change, or click one
   under **Changes** in the side panel. Both pages follow.
4. Click **Only changed sections** to hide the sections without changes. Click
   it again to show them.
5. To compare with another version, click it in the timeline. It takes the
   place of the highlighted page. To replace the other page instead, click the
   heading above that page first.
6. Click **Close**, or press **Esc**, to go back to your document.

The comparison shows pages as they look in the editor, not in the PDF. Some
changes can't be seen there, such as a comment or a setting that only the PDF
uses. A line at the bottom counts them, for example **1 change doesn't show on
this page**. A section that you moved shows as removed in one place and added
in another.

#### Restore a version

1. Click a version in the timeline and then **Restore…**. The button is also
   there while you compare.
2. A window lists the document, its included files and its pictures, if they
   differ from that version. Clear the box beside a file to keep it as it is
   now. If other documents use a file too, the list names them. They change
   as well.
3. Click **Restore**. The editor first saves today's text as a version called
   **Before restoring**. Then the files go back to how they were, and the
   status bar says **The files are restored.** If the page still shows another
   text of some files, the status bar names those files instead. The timeline
   has a new version, for example **Restored “First version”**.

Restoring removes no file and no version. A file that you added later stays in
the folder. You can't take back a restore with **Undo**. Restore the version
**Before restoring** instead. If nothing had changed since the last version,
there is no **Before restoring**, because that last version already has
today's text.

#### If you use Git

The versions are ordinary Git history in the project folder. If the folder is
already a Git repository, the editor shows its history, and saves versions to
the current branch once you click **Use it on this computer only**. It never
rewrites history, pushes, fetches or runs hooks, and it leaves your own Git
settings alone. In the project's `.git/config`, it adds a setting of its own,
and `core.autocrlf` if it made the history. If someone switches to another
branch, saving and restoring versions stop until the project is back on its own
branch. The downloaded apps bring their own Git. From a checkout, the editor
uses the Git on your `PATH`. The static browser build has no Git, so it can't
read or add to a history.

### Check the PDF

1. Choose **Document → Document settings** and check the publishing template.
2. Save any changes to included files. The preview uses the current draft
   of the document and the last saved version of each included file.
3. Choose **PDF preview** and check the cover, table of contents,
   illustrations and page breaks.
4. Choose **Back to editor** to make corrections. If an image or template
   changes while the preview is open, choose **Refresh PDF**.

In the desktop app, each document has its own **PDF preview** tab.
Switch between the document and its preview to compare the draft with
the rendered pages. Choose **Refresh PDF** after editing, or **Download PDF**
to save the displayed version. Closing a document also closes its preview.

## Current status and roadmap

On macOS, we tested the Rust project service in Chrome with the files
extracted from the Windows ZIP. Using a private sample project, we opened
19 documents and checked all 1,183 image placements. We saved an edit in
a file included two levels deep and verified that it appeared in PDF
previews with both the original template and a customized copy. We still
need to run the Windows executable on a writer's PC.

We tested versions in Chrome on macOS 27, and the Git that comes with the Mac
app on the same Mac. We haven't tried versions in the Mac app's own window, on
Windows, on an older macOS or with a screen reader.

1. **Get feedback from a technical writer.** Watch a writer work through
   the [checklist](docs/technical-writer-review.md) with **Source** closed.
   Record where they need help and whether any formatting changes when
   they reopen a saved file.
2. **Make editing more reliable.** Some passages are read-only because the
   editor can't yet preserve their formatting. Use the writer's feedback
   and the [coverage list](docs/asciidoc-formatting-coverage.md) to decide
   what to fix first. Repeat each affected task after the fix.
3. **Check publication quality.** Compare the editor's PDFs with the ones
   your existing publishing process produces. Use the same documents,
   templates, fonts and images for both.
4. **Connect shared services.** Versions stay on one computer today. Add a way
   to back them up and share them, shared component management and an image
   library through the [project interfaces](docs/editor-architecture-decision.md).

## Run the editor in a browser

The browser version is mainly for development and testing. It has the same
start screen, projects and PDF preview as the desktop app. Run the commands
from the repository root, after the
[quick start setup](#set-up-once).

### Start with the start screen

```sh
trunk build --locked --dist target/preview
```

```sh
cargo project
```

Open [http://127.0.0.1:8081/](http://127.0.0.1:8081/). The start screen
opens and creates projects, as described in [Open a project](#open-a-project).
Your computer's own dialogs ask for folders and files, and ask whether you
trust a project. If you don't see a dialog, look behind the browser window.

Each project gets its own address with another port number. Save your
changes and press **Ctrl+C** in the terminal to stop the start screen and
every project you opened from it.

### Start with one document

You can skip the start screen and go straight to a document. Replace both
paths with your own:

```sh
cargo project --project-root path/to/project --document guide.adoc
```

- `--project-root` is the project folder.
- `--document` is the document to open first, relative to that folder.

Use this form for scripts and tests, or when a project needs special
[publisher settings](docs/development.md#configure-the-publisher). It uses
only its command-line options and doesn't read the document or templates from
`.asciidoc-editor.json`. Add
`--discover` to offer the PDF themes in `_themes` and `themes` folders.

### Other options

- `--port` chooses another port if a program already uses 8081.
- `--read-only` lets you try edits without changing any project files.
- `--no-pdf` turns PDF preview off.
- `--git` names another Git to use for versions.

`cargo project --help` lists every option. **PDF preview** needs
[Asciidoctor PDF](docs/development.md#install-the-pdf-publisher). Without it,
projects still open, and **PDF preview** says what to install.

For a faster first look, developers can enable [Typst drafts](docs/typst-prototype.md)
alongside **PDF preview**. Use **PDF preview** for final checks. Typst can
change the layout and leave some document attributes unresolved.

### Work on the editor's own code

This command rebuilds the editor and reloads the page each time you save a
source file:

```sh
trunk serve --address 127.0.0.1 --port 8081 --locked
```

It serves only static files, without the project service. Chrome or Edge
opens the folders itself, asks you to allow access and keeps its own project
list. It has no PDF preview. A page holds one project, and reloading the page
returns to the start screen. See
[Run a standalone server](docs/development.md#low-resource-local-checks).

Save before switching addresses. Each hostname and port has its own
browser storage.

## Build the desktop apps

A maintainer starts the build that publishes both apps on the
[releases page](https://github.com/jamesSnapOn/asciidoc-editor/releases).
See [Desktop releases](docs/development.md#desktop-releases). To run the app
while you work on it, use the
[quick start](#run-it-as-a-desktop-app). Build a package yourself when you want
to include a project or test the packaging.

[`cargo review`](tools/review/src/main.rs) builds the web editor and the
[Tauri desktop app](src-tauri/), adds Ruby and Asciidoctor PDF, and writes
one ZIP file to `target/review`. It uses one build job, so that your
computer stays responsive. Add `--jobs 8` to build faster.

### Build the Mac app

You need a Mac with Apple silicon and the [quick start setup](#set-up-once).
The build runs offline after these two commands have fetched what it needs:

```sh
cargo fetch --locked
```

```sh
cargo install wasm-bindgen-cli --version 0.2.127 --locked
```

Build the app:

```sh
cargo review --mac
```

You'll find it in `target/review/AsciiDoc Editor Mac arm64.zip`. A copy that
you build yourself opens without a warning. A downloaded copy
[needs approval](#open-the-editor-on-a-mac).

### Build the Windows app on Windows

Do the [quick start setup](#set-up-once) and install 7-Zip. Make sure
PowerShell can find `cargo`, `trunk`, `curl.exe` and `7z`.

```powershell
cargo review
```

You'll find the package at `target/review/AsciiDoc Editor Windows x64.zip`.
Send the writer the entire ZIP file. The executable needs the other files to
run.

### Build the Windows app on macOS or Linux

Install stable Rust, Trunk 0.21.14, curl, Ruby with
RubyGems and either bsdtar or 7-Zip. Extract [LLVM-MinGW](https://github.com/mstorsjo/llvm-mingw/releases)
into `target/local-tools/llvm-mingw/` or add the directory containing
`x86_64-w64-mingw32-clang` to your `PATH`.

```sh
rustup target add wasm32-unknown-unknown x86_64-pc-windows-gnullvm
cargo fetch --locked
cargo install wasm-bindgen-cli --version 0.2.127 --locked --jobs 1
cargo review
```

### Include a project in the Windows ZIP

By default, the app shows the [start screen](#open-a-project). To give the
writer a working copy of a project instead, add the project options. When the
writer starts the app, it opens the chosen document from the extracted copy.
The included project isn't added to **Recent projects**. Each build
replaces the previous ZIP file, so move it first if you want to keep it.

```powershell
cargo review --project-root path/to/project --document guide.adoc
```

- `--project-root` is the project folder. The build copies it into the ZIP.
- `--document` is the document to open at startup, relative to the
  project folder.
- `--template-directory` adds a folder of PDF themes, relative to the
  project folder. Repeat it for each folder. If you leave it out, the
  build uses `_themes` and `themes` in the project folder when they exist.

**Check the contents before sharing the ZIP file.** The build copies
supported files from the entire project, including unused images, archived
documents, fonts and templates. Make sure the recipient has permission to
see everything in the ZIP file.

The build skips symbolic links and any file or folder whose name begins
with a dot. This excludes Git history, `.asciidoc-editor.json` and custom
templates saved in `.editor-templates`. The options above take the place
of `.asciidoc-editor.json` for the included project. If the document uses one
of those templates, send it separately. Place it in the same folder within
the extracted project before checking the PDF.

### Test a build

1. Extract the ZIP file to a new folder and start the app. You see the start
   screen, or the included project's document.
2. If you see the start screen, click **Open folder…** and open a test
   copy of a project. With **Source** closed, check that the document shows text
   from an included file and an image.
3. Edit the document title and choose **Save to project**. Then edit a
   sentence from an included file and choose **Save included edits**.
4. Choose **Quit** and start the app again. If the ZIP includes a
   project, it opens again by itself. Otherwise you see the start screen.
   Click the project in **Recent projects** to reopen it. Check both edits
   in the editor and in **PDF preview**.
5. Choose **Open project…** in the **File** menu on Windows, or in the
   **AsciiDoc Editor** menu on a Mac. The start screen appears. Open a
   different project. Check that it opens in a new window with its own
   project name and templates.

The [desktop workflow](.github/workflows/desktop.yml) checks both apps with a
small synthetic project before it publishes them.

## Other references

- [Embed the editor in a web page](docs/embedding.md)
- [How the editor handles AsciiDoc and how to test it](docs/asciidoc-compatibility.md)
- [Comparing writer workflows with Paligo](docs/paligo-workflows.md)
- [MIT licence](LICENSE)
