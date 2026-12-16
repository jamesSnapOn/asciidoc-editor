# AsciiDoc Editor

AsciiDoc Editor runs in a browser and as a Tauri desktop app on Windows
and macOS. All three use the same Rust editor. You can open a project,
edit text and images directly on the page, choose a publishing template
and check page breaks in **PDF preview**. The app saves your work as
AsciiDoc files. You can leave **Source** closed.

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

**In a browser**, [start the project service](#run-the-editor-in-a-browser)
with the folder and manual you want.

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

Click the project name in the upper left to browse manuals and topics.
For example, click **CustomerDocumentation → Documents** and select
`ZEETD919AEA2_OM_Core-Flush_EMEA_en-GB.asc` for the Core-Flush operation manual.
If you see filenames in the manual, choose **Show included content**.
The toolbar's **Open** button imports one file. Use the project menu
to keep the manual connected to its topics, images and templates.

### Choose the language and appearance

Click the globe in the toolbar and choose **English** or **Svenska**.
This changes the menus and controls. Your manual and its PDF keep their
original language.

Choose **System** to follow your computer's display settings, or choose
**Light** or **Dark**. The page stays white in all three modes. The app
remembers your choices on this computer.

## Edit, save and check a manual

In **Rich text**, click where you want to write. You can edit a topic
directly in the manual. To open it in a separate window, choose
**Show included references** and click the topic's filename. In the
manual, choose **Show included content** to see the text again.

To start with a blank page, choose **New document**. Enter a title and
author, select a template and click **Create document**. The
[writing guide](docs/authoring.md) covers lists, links, images, tables,
reusable text and page layout.

### Save your work

Save before closing the window. If you edited both the manual and a topic
inside it, use **Save to project** and **Save included edits**.

| What you edited | Choose | What happens when you save |
| --- | --- | --- |
| A manual or a topic open in its own window | **Save to project** | The app updates the file open in that window. |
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

## Current status and roadmap

We tested the contents of the Windows ZIP file on macOS. We opened 19
manuals from `CustomerDocumentation`, checked their topics and images,
and generated PDFs of the Flush Frame installation manual with two
templates. We still need to test the app on a writer's Windows PC.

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

The project service runs the editor and gives it access to the folder
you choose. These examples use a trusted `CustomerDocumentation` checkout.
Run either command. In PowerShell, replace `python3` with `python` and use
backticks for line breaks in place of backslashes.

**To edit and preview PDFs**, [set up Asciidoctor PDF](docs/development.md#install-the-pdf-publisher)
and start the service with the project's publishing templates.

```sh
python3 tools/pdf-preview.py --dist target/preview --port 0 \
  --project-root CustomerDocumentation \
  --document Documents/TEAA0547Y56A1_IM_Flush_Frame_en-GB.asc \
  --edit-project-files \
  --working-directory CustomerDocumentation/Documents \
  --template-directory CustomerDocumentation/_themes \
  --writer-templates CustomerDocumentation/.editor-templates
```

**To edit without PDF preview**, you can skip the publisher setup.

```sh
python3 tools/pdf-preview.py --dist target/preview --port 0 \
  --project-root CustomerDocumentation \
  --document Documents/TEAA0547Y56A1_IM_Flush_Frame_en-GB.asc \
  --edit-project-files --no-pdf
```

Open the first URL printed in the terminal. Click **CustomerDocumentation**
to browse the project. Choose **Show included content** to expand topic
references. **Save to project** updates the open file. **Save included
edits** updates the topics you edited in the manual. Both commands write
to the selected project folder.

For another project, change the [folder, manual and publishing options](docs/development.md#opening-a-local-project).

### Choose a port and stop the editor

- **Browser** — Use `--port 0` to pick a free port, or choose one with
  `--port 8090`. The project service defaults to 8081 if you omit
  `--port`. Save your changes, then press **Ctrl+C** in the terminal
  that started the service. Closing a tab leaves the service running.
  To switch project folders, restart with the new paths.
- **Windows and Mac Tauri** — Each app starts its own service on a free
  port. Save your changes and choose **Quit** from the app menu to stop
  the app and its services.

### Why are there two localhost addresses?

You may see two addresses if you start a separate server for single-file
tests. For example, the command below serves just the editor on port 8080.

```sh
python3 -m http.server 8080 --bind 127.0.0.1 --directory target/preview
```

This example shows the **AsciiDoc** logo at [http://127.0.0.1:8080/](http://127.0.0.1:8080/).
Use **Save .adoc** to download a file. Change `8080` to choose another
port and press **Ctrl+C** to stop the server.

The server you start determines which tools you see. You can run the
project service on 8080 too, once that port is free. The project menu
takes the logo's place. If **Save to project** is missing for an existing
project file, check that you started the service with `--edit-project-files`.
Browser drafts stay with the address you used, including the port. Save
before you switch addresses.

## Build the Mac app with Tauri

Follow [Run Tauri on macOS](docs/development.md#run-tauri-on-macos) to build
the native window, prepare its local project service and launch the app
from Terminal. This development build uses the Mac's Python and Ruby.
It opens the project picker on startup.

## Build the Windows app with Tauri

These instructions are for developers preparing the Windows app for a
writer. Run the commands for your operating system from the root of this
repository.

The [build script](tools/build-review.py) compiles the web editor and the
[Tauri 2 desktop app](src-tauri/) with one Cargo job at a time. It bundles
the app with Python, Ruby and Asciidoctor PDF.

You'll find the finished package at
`target/review/AsciiDoc Editor Windows x64.zip`. Send the writer the entire
ZIP file. The executable needs the other files to run.

By default, the app asks the writer to choose a project folder. To open a
specific manual at startup, [include a project](#include-a-project-in-the-zip)
when you build the ZIP file.

### On Windows

Follow the [Tauri setup instructions](https://v2.tauri.app/start/prerequisites/)
to install the C++ build tools, WebView2 and stable Rust for x64 MSVC.
Install Python 3.10 or later, [Trunk 0.21.14](https://github.com/trunk-rs/trunk/releases/tag/v0.21.14)
and 7-Zip. Make sure PowerShell can find `python`, `cargo`, `trunk` and `7z`.

```powershell
rustup target add wasm32-unknown-unknown x86_64-pc-windows-msvc
python tools/build-review.py --windows
```

### On macOS or Linux

Install stable Rust, Python 3.10 or later, Trunk 0.21.14, Ruby with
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
python3 tools/build-review.py --windows
```

### Include a project in the ZIP

To give the writer a working copy of a project, replace the last command
for your operating system with the command below. Use `python3` on macOS
or Linux. Each build replaces the previous ZIP file, so move it first if
you want to keep it.

This example assumes you have cloned `CustomerDocumentation` into the root
of this repository. When the writer starts the app, it opens the DriveOver
Flush Frame installation manual from the extracted copy.

```powershell
python tools/build-review.py --windows --project-root CustomerDocumentation --document Documents/TEAA0547Y56A1_IM_Flush_Frame_en-GB.asc --template-directory _themes
```

For another project, set `--project-root` to the folder containing its
manuals and resources. Specify the paths for `--document` and
`--template-directory` relative to that folder. Repeat
`--template-directory` for each template folder. If you omit this option,
the script looks for `_themes` and `themes` in the project folder.

**Check the contents before sharing the ZIP file.** The script copies
supported files from the entire project, including unused images, archived
manuals, fonts and templates. Make sure the recipient has permission to
see everything in the ZIP file.

The script skips symbolic links and any file or folder whose name begins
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
