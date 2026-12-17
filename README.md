# AsciiDoc Editor

AsciiDoc Editor runs in a browser and as a Tauri desktop app on Windows
and macOS. All three use the same Rust editor and project service.
You can open a project, edit text and images directly on the page,
choose a publishing template and check page breaks in **PDF preview**.
The app saves your work as AsciiDoc files. You can leave **Source** closed.

We're inviting technical writers to try the app. Tell us which tasks you
can complete on your own and where you need help. The writing guide and
feedback checklist are in Swedish.

- **Writers** · [Windows](#open-the-editor-on-windows) · [Mac](#open-the-editor-on-a-mac) · [Open a project](#open-your-first-manual) · [Skriva och redigera en manual](docs/authoring.md) · [Prova AsciiDoc Editor](docs/technical-writer-review.md)
- **Developers** · [Run the browser editor](#run-the-editor-in-a-browser) · [Build Windows Tauri](#build-the-windows-app-with-tauri) · [Build Mac Tauri](#build-the-mac-app-with-tauri) · [Run the tests](docs/development.md#low-resource-local-checks)

![A writer editing a bulleted list with the list controls open in Properties](docs/images/desktop-workspace.png)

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
4. [Open a project](#open-your-first-manual). The Windows app includes
   the tools to edit manuals and topics, view images, work with templates
   and preview PDFs. You don't need a terminal or a separate server.

If the app won't start, check that you extracted the whole ZIP file.
This version is unsigned. If Windows blocks the app or the window stays
blank, tell the sender what happened and include any message you saw.

## Open the editor on a Mac

If you have **AsciiDoc Editor.app**, double-click it in Finder. Keep it
alongside its **runtime** folder and any supplied project. To run the
editor from a checkout, see [Build the Mac app with Tauri](#build-the-mac-app-with-tauri).

## Open your first manual

A **project** is a folder that contains manuals, reusable sections called
*topics*, images and publishing templates.

**In a browser**, click **Open project** in the upper left. Click
**Choose folder…**, select the whole project folder and click a manual.
It opens in a tab inside the editor. If you opened a single file first,
**Show included references** stays disabled and a red message in the footer
explains how to load its topics. Open the file through **Open project**.
The editor keeps the original draft in its tab and opens the project file
in a new one.

If you already see a project name in the upper left, click it to browse
that project. For PDF preview and publishing templates in the browser,
[start the project service](#run-the-editor-in-a-browser).

**On Windows or Mac**, the desktop app starts the service for you.
If a manual opens automatically, you're working in the project copy that
came with the app. To choose another folder, use **File → Open project…**.
If the folder picker is already open, follow these steps.

1. Select the folder that contains the whole project. For example, choose
   **CustomerDocumentation** so the editor can find the images and topics
   alongside **Documents**.
2. Choose a manual inside the project, usually in **Documents**.
3. Check the folder in the confirmation window. If you trust the project
   and want to work in that folder, click **OK**. When you choose
   **Save to project**, the app updates the file in that folder.

Click the project name in the upper left to browse manuals, topics and images.
For example, click **CustomerDocumentation → Documents** and select
`ZEETD919AEA2_OM_Core-Flush_EMEA_en-GB.asc` for the Core-Flush operation manual.
If you see filenames in the manual, turn off **Show included references**.
The toolbar's **Open file** button imports one file. Use the project menu
to keep the manual connected to its topics, images and templates.

To find a picture, click the project name and choose **Images**. The gallery
shows thumbnails from the current folder and its subfolders. Click a thumbnail
to see a larger preview. Choose **Insert image** to set its description and
size, or **Back to files** to keep browsing. Choose **Images** again to show
documents and folders.

Type part of a filename to narrow the results. A pattern such as `*.png`
finds both `.png` and `.PNG` files in this folder and its subfolders.
Switch between **Thumbnails** and **List view** without clearing the search.

### Choose the language and appearance

Click the globe in the toolbar and choose **English** or **Svenska**.
This changes the menus and controls. Your manual and its PDF keep their
original language.

Choose **System** to follow your computer's display settings, or choose
**Light** or **Dark**. The page stays white in all three modes. The app
remembers your choices on this computer.

## Edit, save and check a manual

In **Rich text**, click where you want to write. You can edit a topic
directly in the manual. To work on a topic separately, choose
**Show included references** and click the filename. Hover over the
filename to see three actions.

- **Open included file** opens a tab or takes you to the existing tab.
- **Edit include** lets you change the file or choose which parts to include.
- **Remove reference** removes this occurrence from the manual. The file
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

Save before closing the window. If you edited both the manual and a topic
inside it, use **Save to project** and **Save included edits**.

| What you edited | Choose | What happens when you save |
| --- | --- | --- |
| A manual or a topic open in its own tab | **Save to project** | The app updates the file open in that tab. |
| A topic within a manual | **Save included edits** | The app updates the topic's file. Other manuals that use the topic will also show your changes. |
| A new document or a copy you want to keep separately | **Save .adoc** | The app downloads a single file. Linked images and topics stay in the project. |

### Check the PDF

1. Choose **Document → Document settings** and check the publishing template.
2. Save any changes to included topics. The preview uses the current draft
   of the manual and the last saved version of each topic.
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
extracted from the Windows ZIP. We opened 19 manuals from
`CustomerDocumentation` and checked all 1,183 image placements. We saved
an edit in a nested topic and verified that it appeared in PDF previews
with both the original template and a customized copy. We still need to
run the Windows executable on a writer's PC.

1. **Get feedback from a technical writer.** Watch a writer work through
   the [checklist](docs/technical-writer-review.md) with **Source** closed.
   Record where they need help and whether any formatting changes when
   they reopen a saved file.
2. **Make editing more reliable.** Some passages are read-only because the
   editor can't yet preserve their formatting. Use the writer's feedback
   and the [coverage list](docs/asciidoc-formatting-coverage.md) to decide
   what to fix first. Repeat each affected task after the fix.
3. **Check publication quality.** Compare the editor's PDFs with the ones
   we publish. Use the same manuals, templates, fonts and images for both.
4. **Connect shared services.** Add version history, shared component
   management and an image library through the [project interfaces](docs/editor-architecture-decision.md).

## Run the editor in a browser

Run the commands from the repository root. Start by [building the Rust
editor for WebAssembly](docs/development.md#build-the-browser-editor).
The result in `target/preview` runs in a browser or inside Tauri.

### Open a project and save changes

If you have a `CustomerDocumentation` checkout inside the editor repository,
run the command below to open the Flush Frame manual. Cargo builds the
Rust project service on first use. The service runs on port
**8081** and serves both the editor and the project.
[Install Asciidoctor PDF](docs/development.md#install-the-pdf-publisher)
for PDF preview, or replace `--discover` with `--no-pdf` to skip publishing.

```sh
cargo project --dist target/preview --project-root CustomerDocumentation --document Documents/TEAA0547Y56A1_IM_Flush_Frame_en-GB.asc --discover
```

Open [the editor](http://127.0.0.1:8081/). Click **CustomerDocumentation**
to browse the project. Turn off **Show included references** to expand topic
references. **Save to project** updates the open file. **Save included
edits** updates the topics you edited in the manual. Both commands write
to the selected project folder.

For another project, change the [folder, manual and publishing options](docs/development.md#opening-a-local-project).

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

- **Open file** imports a single file. **Save .adoc** downloads a copy.
- **Open project** lets the browser read a folder you choose. In Chrome
  or Edge, grant edit access to save changes to existing files. If the
  browser only provides read access, use **Save .adoc** to keep a copy.
  After a browser reload, choose the folder again.
- **The project service** connects a folder at startup. It can also
  provide PDF preview. **Save to project** writes to the original file
  by default. To try edits without changing project documents, start the
  service with `--read-only`.

Save before switching addresses. Each hostname and port has its own
browser storage.

## Build the Mac app with Tauri

Follow [Run Tauri on macOS](docs/development.md#run-tauri-on-macos) to build
the native window and launch the app from Terminal. The app opens the
project picker on startup. Tauri runs the Rust project service inside
the app. PDF preview uses Ruby.

## Build the Windows app with Tauri

These instructions are for developers preparing the Windows app for a
writer. Run the commands for your operating system from the root of this
repository.

[`cargo review --windows`](tools/review/src/main.rs) builds the web editor
and the [Tauri desktop app](src-tauri/) with one Rust job at a time.
It packages the app with Ruby and Asciidoctor PDF.

You'll find the finished package at
`target/review/AsciiDoc Editor Windows x64.zip`. Send the writer the entire
ZIP file. The executable needs the other files to run.

By default, the app asks the writer to choose a project folder. To open a
specific manual at startup, [include a project](#include-a-project-in-the-zip)
when you build the ZIP file.

### On Windows

Follow the [Tauri setup instructions](https://v2.tauri.app/start/prerequisites/)
to install the C++ build tools, WebView2 and stable Rust for x64 MSVC.
Install [Trunk 0.21.14](https://github.com/trunk-rs/trunk/releases/tag/v0.21.14)
and 7-Zip. Make sure PowerShell can find `cargo`, `trunk`, `curl.exe` and `7z`.

```powershell
rustup target add wasm32-unknown-unknown x86_64-pc-windows-msvc
cargo review --windows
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
cargo review --windows
```

### Include a project in the ZIP

To give the writer a working copy of a project, replace the last command
for your operating system with the command below. Each build replaces
the previous ZIP file, so move it first if you want to keep it.

This example assumes you have cloned `CustomerDocumentation` into the root
of this repository. When the writer starts the app, it opens the DriveOver
Flush Frame installation manual from the extracted copy.

```powershell
cargo review --windows --project-root CustomerDocumentation --document Documents/TEAA0547Y56A1_IM_Flush_Frame_en-GB.asc --template-directory _themes
```

For another project, set `--project-root` to the folder containing its
manuals and resources. Specify the paths for `--document` and
`--template-directory` relative to that folder. Repeat
`--template-directory` for each template folder. If you omit this option,
the build looks for `_themes` and `themes` in the project folder.

**Check the contents before sharing the ZIP file.** The build copies
supported files from the entire project, including unused images, archived
manuals, fonts and templates. Make sure the recipient has permission to
see everything in the ZIP file.

The build skips symbolic links and any file or folder whose name begins
with a dot. This excludes Git history and custom templates saved in
`.editor-templates`. If the manual uses one of those templates, send it
separately. Place it in the same folder within the extracted project
before checking the PDF.

### Test the build

1. Extract the ZIP file to a new folder on Windows and start the app.
2. Open a test copy of a project. With **Source** closed, check that the
   manual shows an included topic and an image.
3. Edit the manual title and choose **Save to project**. Then edit a
   sentence in an included topic and choose **Save included edits**.
4. Choose **Quit**, launch the app again and reopen the same manual.
   Check both edits in the editor and in **PDF preview**.
5. Choose **File → Open project…** and open a different project. Check
   that the project name and available templates change.

The [Windows workflow](.github/workflows/windows-review.yml) checks that
the app starts and generates a PDF from a sample project. The
[development guide](docs/development.md) explains how to test the
`CustomerDocumentation` project, run the editor locally and configure PDF
preview.

The build also creates `target/review/AsciiDoc Editor.html` for offline
single-file editing. For browser access to the whole project, [start the
project service](#open-a-project-and-save-changes).

## Other references

- [Embed the editor in a web page](docs/embedding.md)
- [How the editor handles AsciiDoc and how to test it](docs/asciidoc-compatibility.md)
- [Comparing writer workflows with Paligo](docs/paligo-workflows.md)
- [MIT licence](LICENSE)
