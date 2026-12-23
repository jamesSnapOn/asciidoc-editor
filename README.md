# AsciiDoc Editor

AsciiDoc Editor runs in a browser and as a Tauri desktop app on Windows
and macOS. All three use the same Rust editor and project service.
You can open a folder of AsciiDoc files, edit text and images directly on
the page, choose a publishing template and check page breaks in
**PDF preview**. The app saves your work as AsciiDoc files. You can leave
**Source** closed.

We're inviting technical writers to try the app. Tell us which tasks you
can complete on your own and where you need help. The writing guide and
feedback checklist are in Swedish.

- **Writers** · [Windows](#open-the-editor-on-windows) · [Mac](#open-the-editor-on-a-mac) · [Open a project](#open-a-project) · [Skriva och redigera en manual](docs/authoring.md) · [Prova AsciiDoc Editor](docs/technical-writer-review.md)
- **Developers** · [Quick start](#quick-start-from-a-checkout) · [Run the browser editor](#run-the-editor-in-a-browser) · [Build Windows Tauri](#build-the-windows-app-with-tauri) · [Build Mac Tauri](#build-the-mac-app-with-tauri) · [Run the tests](docs/development.md#low-resource-local-checks)

![A writer editing a bulleted list with the list controls open in Properties](docs/images/desktop-workspace.png)

## Quick start from a checkout

These steps run the editor from this repository so you can try the start
screen and projects. Run every command from the repository root.

### Set up once

Install [Rust with rustup](https://rustup.rs/). Then add the WebAssembly
target and the build tools:

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --version 0.21.14 --locked
cargo install wasm-bindgen-cli --version 0.2.127 --locked
```

### Run it in a browser

This is the fastest way to try the editor. You need Chrome or Edge.

```sh
trunk serve --address 127.0.0.1 --port 8081 --locked
```

The first build takes a few minutes. When the terminal prints the
server's address, open [http://127.0.0.1:8081/](http://127.0.0.1:8081/).
You see the start screen. The browser build has no PDF preview. Press
**Ctrl+C** in the terminal to stop the server.

### Run it as the Mac app

```sh
tools/run-mac-app.sh
```

The script builds the web editor and the app, puts them together in
`target/tauri-dev` and starts the app. The first build takes a few
minutes. The app opens the start screen. Choose **Quit** in the app to
stop it. After you change the code, run the script again. PDF preview
also needs Ruby and Asciidoctor PDF. See
[Run Tauri on macOS](docs/development.md#run-tauri-on-macos).

### Try the start screen

1. The start screen shows **Open folder…**, **Create project…** and
   **Open file…**. **Recent projects** says **No recent projects.**
2. Click **Create project…**, type a **Project title** such as `Test`,
   click **Create** and choose an empty folder. The editor creates a
   `test` folder there and opens `test.adoc`. In the Mac app, the
   document opens in its own window and the start screen closes.
3. Go back to the start screen. In the Mac app, close the document's
   window. In a browser, reload the page. The start screen shows **Test**
   in **Recent projects**.
4. Click **Test**. The document opens again. A browser may ask you to
   allow access to the folder again.
5. Click the globe and choose **Svenska**. Quit the app, or reload the
   page, and open it again. The start screen is still in Swedish.

To try a folder of your own AsciiDoc files, click **Open folder…**. See
[Open a project](#open-a-project).

To start again with an empty list in the Mac app, quit it and delete
`~/Library/Application Support/io.github.jamessnapon.asciidoc-editor.review/settings.json`.
In a browser, use the browser's site settings to clear the data for
`127.0.0.1:8081`.

## Open the editor on Windows

The file **AsciiDoc Editor Windows x64.zip** contains the editor and the
tools it uses to create PDFs. If you haven't received it yet, ask the
person running the test to send you a copy.

You'll need a 64-bit Windows PC with the Microsoft Edge WebView2 Runtime.

1. In File Explorer, right-click **AsciiDoc Editor Windows x64.zip** and
   choose **Extract All…**.
2. Choose a folder where you can save files and click **Extract**.
3. Open that folder and double-click **AsciiDoc Editor.exe**. Keep the
   **runtime** folder and the other files alongside the app.
4. [Open a project](#open-a-project). The Windows app includes the tools
   to edit documents and the files they include, view images, work with
   templates and preview PDFs. You don't need a terminal or a separate server.

If the app won't start, check that you extracted the whole ZIP file.
This version is unsigned. If Windows blocks the app or the window stays
blank, tell the sender what happened and include any message you saw.

## Open the editor on a Mac

If you have **AsciiDoc Editor.app**, double-click it in Finder. Keep it
alongside its **runtime** folder and any supplied project. To run the
editor from a checkout, see [Build the Mac app with Tauri](#build-the-mac-app-with-tauri).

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
2. Type a **Project title**, for example `Field guide`, and click
   **Create**.
3. Choose the folder to create the project in.

The editor creates a folder named after the title, for example
`field-guide`. Inside it, you'll find a document such as
`field-guide.adoc`, with the title as its heading, and a
`.asciidoc-editor.json` file. The new document opens, and the project
appears in **Recent projects**. If the folder you chose already contains a
folder with that name, and it isn't empty, the editor shows a message.
Choose another title, or open that folder with **Open folder…**.

### Open a single file

Click **Open file…** and choose one AsciiDoc file (`.adoc`, `.asc`,
`.asciidoc`, `.ad` or `.txt`). The file opens without a project, and it
isn't added to **Recent projects**. The desktop app may first ask whether
you trust the file's folder. There, **Save to project** writes back to
that file. In a browser, choose **Save .adoc** to download a copy.

### When a project is missing

**In the desktop app**, if you move, rename or delete a project's folder,
its row in **Recent projects** shows **Unavailable**.

- Click **Locate…** and choose the folder where the project is now. The
  project opens from there, and the list remembers the new place.
- Click **Remove from list** to take the project off the list. This never
  deletes any files.

**In a browser**, a row shows **Unavailable**, with **Locate…** and
**Remove from list**, only when the browser no longer holds access to the
project's folder. A moved or deleted folder still looks normal in the
list. When you click it, the
start screen says that the project folder is missing, and the row stays.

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

**In a browser**, a page holds one project. To open another, reload the
page. You see the start screen again. The browser build is
mainly for development and testing. It needs Chrome or Edge, which can
open local folders. When you reopen a project, the browser may ask you
again to allow access to its folder. For PDF preview and publishing
templates in the browser, [start the project service](#run-the-editor-in-a-browser).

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
  "writerTemplates": ".editor-templates"
}
```

- `version` is the format version and is required. Use `1`. If a newer
  version of the editor wrote the file, this version opens the project
  read-only.
- `document` is the main document. It opens when you open the project.
- `templates` lists folders of PDF themes. It can be empty.
- `writerTemplates` is optional. It names the folder where writers save
  their own copies of themes.

Write paths relative to the project folder, with `/` between folder names.
Every path must stay inside the project folder. If a path leads outside it,
or the file isn't valid JSON, the project doesn't open, and the message
names `.asciidoc-editor.json`. The editor never changes an existing
`.asciidoc-editor.json`. To change a project's settings, edit the file.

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
never go into a project folder. The desktop app keeps them in
`settings.json` in its configuration folder. A browser keeps them in its
own storage for that address.

## Edit, save and check a document

In **Rich text**, click where you want to write. Text from included files
appears in place, and you can edit it directly in the document. To work on
an included file separately, choose **Show included references** and
click its filename. Hover over the filename to see three actions.

- **Open included file** opens a tab or takes you to the existing tab.
- **Edit include** lets you change the file or choose which parts to include.
- **Remove reference** removes this occurrence from the document. The file
  stays in the project. Use **Undo** to put the reference back.

When you open a second file, the tabs appear above the toolbar. Click a
tab to return to a draft. A dot marks unsaved changes. Click **×** to
close a tab. **Show included references** is highlighted while filenames
are visible. Click it again to read the assembled text.

To start with a blank page, choose **New document**. Enter a title and
author, select a template and click **Create document**. The
[writing guide](docs/authoring.md) covers lists, links, images, tables,
reusable text and page layout.

### Save your work

Save before closing the window. If you edited both the document and a
file it includes, use **Save to project** and **Save included edits**.

| What you edited | Choose | What happens when you save |
| --- | --- | --- |
| Any file open in its own tab | **Save to project** | The app updates the file open in that tab. |
| Text from an included file, inside the document that includes it | **Save included edits** | The app updates the included file. Other documents that include it will also show your changes. |
| A new document or a copy you want to keep separately | **Save .adoc** | The app downloads a single file. Linked images and included files stay in the project. |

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
4. **Connect shared services.** Add version history, shared component
   management and an image library through the [project interfaces](docs/editor-architecture-decision.md).

## Run the editor in a browser

Run the commands from the repository root. Start by [building the Rust
editor for WebAssembly](docs/development.md#build-the-browser-editor).
The result in `target/preview` runs in a browser or inside Tauri.

### Open a project and save changes

The project service serves the editor and gives it access to one project
folder. Cargo builds the service on first use. Replace the two paths with
your own:

- `--project-root` is the project folder.
- `--document` is the document to open first, relative to that folder.

```sh
cargo project --dist target/preview --project-root path/to/project --document guide.adoc --discover
```

PDF preview needs [Asciidoctor PDF](docs/development.md#install-the-pdf-publisher).
If you haven't installed it, replace `--discover` with `--no-pdf` to skip
publishing. `--discover` publishes from the document's folder and offers
any PDF themes it finds in `_themes` or `themes` folders. See
[Configure the publisher](docs/development.md#configure-the-publisher)
for where it looks. The service runs on port **8081**.

Open [the editor](http://127.0.0.1:8081/). The document opens straight
away, without the start screen. `cargo project` uses only its command-line
options and doesn't read `.asciidoc-editor.json`. Click the project name in the
upper left to browse the project. Turn off **Show included references** to
expand included files. **Save to project** updates the open file. **Save
included edits** updates the included files you edited from within the
document. Both commands write to the project folder.

For read-only mode and other options, see
[Opening a local project](docs/development.md#opening-a-local-project).

For a faster first look, developers can enable [Typst drafts](docs/typst-prototype.md)
alongside **PDF preview**. Use **PDF preview** for final checks. Typst can
change the layout and leave some document attributes unresolved.

### Choose a port and stop the editor

- **Browser** — Use port **8081**. The project service serves the editor
  and the project at [http://127.0.0.1:8081/](http://127.0.0.1:8081/).
  Start just one server. Save your changes and press **Ctrl+C** in its
  terminal to stop it before switching projects. Closing the browser
  leaves the server running. If another program needs 8081, add
  `--port` followed by a free port number and use the address printed at startup.
- **Windows and Mac Tauri** — Each app starts its own service on a free
  port. Save your changes and choose **Quit** from the app menu to stop
  the app and release the port.

### Which command opens my files?

- **Open file…** on the start screen opens a single file. **Save .adoc**
  downloads a copy.
- **Open folder…** and **Create project…** on the start screen let the
  browser read and write a folder you choose. Chrome or Edge asks you to
  allow edit access. Without it, the project doesn't open. After a browser
  reload, you see the start screen. Click the project in
  **Recent projects** and allow access to its folder again if the browser
  asks.
- **The project service** connects a folder at startup. It can also
  provide PDF preview. **Save to project** writes to the original file
  by default. To try edits without changing project documents, start the
  service with `--read-only`.

Save before switching addresses. Each hostname and port has its own
browser storage.

## Build the Mac app with Tauri

Follow [Run Tauri on macOS](docs/development.md#run-tauri-on-macos) to build
the native window and launch the app from Terminal. The app shows the
[start screen](#open-a-project) when it starts. Tauri runs the Rust project service inside
the app. PDF preview uses Ruby.

## Build the Windows app with Tauri

These instructions are for developers preparing the Windows app for a
writer. Run the commands for your operating system from the root of this
repository.

[`cargo review`](tools/review/src/main.rs) builds the web editor
and the [Tauri desktop app](src-tauri/) with one Rust job at a time.
It packages the app with Ruby and Asciidoctor PDF. It still accepts
`--windows`, so existing scripts keep working.

You'll find the finished package at
`target/review/AsciiDoc Editor Windows x64.zip`. Send the writer the entire
ZIP file. The executable needs the other files to run.

By default, the app shows the [start screen](#open-a-project), where the
writer opens or creates a project. To open a specific document at startup
instead, [include a project](#include-a-project-in-the-zip) when you build
the ZIP file.

### On Windows

Follow the [Tauri setup instructions](https://v2.tauri.app/start/prerequisites/)
to install the C++ build tools, WebView2 and stable Rust for x64 MSVC.
Install [Trunk 0.21.14](https://github.com/trunk-rs/trunk/releases/tag/v0.21.14)
and 7-Zip. Make sure PowerShell can find `cargo`, `trunk`, `curl.exe` and `7z`.

```powershell
rustup target add wasm32-unknown-unknown x86_64-pc-windows-msvc
cargo review
```

### On macOS or Linux

Install stable Rust, Trunk 0.21.14, curl, Ruby with
RubyGems and either bsdtar or 7-Zip. Extract [LLVM-MinGW](https://github.com/mstorsjo/llvm-mingw/releases)
into `target/local-tools/llvm-mingw/` or add the directory containing
`x86_64-w64-mingw32-clang` to your `PATH`.

The web editor builds offline on macOS and Linux. The commands below fetch
the Rust dependencies and install the version of `wasm-bindgen-cli` that
matches `Cargo.lock` before starting the build.

```sh
rustup target add wasm32-unknown-unknown x86_64-pc-windows-gnullvm
cargo fetch --locked
cargo install wasm-bindgen-cli --version 0.2.127 --locked --jobs 1
cargo review
```

### Include a project in the ZIP

To give the writer a working copy of a project, add the project options to
the last command for your operating system. When the writer starts the
app, it opens the chosen document from the extracted copy instead of the
start screen. The included project isn't added to **Recent projects**. Each build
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
of `.asciidoc-editor.json` for the included project. If the document uses one of those templates, send it
separately. Place it in the same folder within the extracted project
before checking the PDF.

### Test the build

1. Extract the ZIP file to a new folder on Windows and start the app.
   You see the start screen, or the included project's document.
2. If you see the start screen, click **Open folder…** and open a test
   copy of a project. With **Source** closed, check that the document shows text
   from an included file and an image.
3. Edit the document title and choose **Save to project**. Then edit a
   sentence from an included file and choose **Save included edits**.
4. Choose **Quit** and start the app again. If the ZIP includes a
   project, it opens again by itself. Otherwise you see the start screen.
   Click the project in **Recent projects** to reopen it. Check both edits
   in the editor and in **PDF preview**.
5. Choose **File → Open project…**. The start screen appears. Open a
   different project. Check that it opens in a new window with its own
   project name and templates.

The [Windows workflow](.github/workflows/windows-review.yml) creates a small
synthetic project, builds the ZIP with it and checks that the app starts
and generates a PDF. The [development guide](docs/development.md) explains
how to run the editor locally, configure PDF preview and run the other checks.

## Other references

- [Embed the editor in a web page](docs/embedding.md)
- [How the editor handles AsciiDoc and how to test it](docs/asciidoc-compatibility.md)
- [Comparing writer workflows with Paligo](docs/paligo-workflows.md)
- [MIT licence](LICENSE)
