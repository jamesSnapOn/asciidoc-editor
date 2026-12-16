# AsciiDoc Editor

Write technical manuals in **Rich text** and save them as AsciiDoc files.
Open a manual to see its text, pictures and reusable sections together.
Choose a publishing template and check the page breaks in **PDF preview**.
You can leave **Source** closed.

We're testing the desktop app with technical writers. We'd like to know
which tasks you can finish on your own and where you need help.

- **Writers** · [Start on Windows](#start-on-windows) · [Skriva och redigera en manual](docs/authoring.md) · [Prova AsciiDoc Editor](docs/technical-writer-review.md)
- **Developers** · [Build the Windows app](#build-the-windows-app-with-tauri) · [Run Tauri on macOS](docs/development.md#run-tauri-on-macos) · [Run the tests](docs/development.md#low-resource-local-checks)

![A writer editing a bulleted list with the list controls open in Properties](docs/images/desktop-workspace.png)

## Start on Windows

Ask the person organizing the test for **AsciiDoc Editor Windows x64.zip**.
This compressed folder contains the app and the tools it uses to create PDFs.
The sender can include a copy of a project in the same ZIP.

You'll need a Windows PC (x64) with the Microsoft Edge WebView2 Runtime.
You don't need to install any programming tools.

1. In File Explorer, right-click **AsciiDoc Editor Windows x64.zip** and
   select **Extract All…**. Choose a folder you can write to and click **Extract**.
2. Open the extracted folder and double-click **AsciiDoc Editor.exe**.
   Keep the other files and folders beside it, including **runtime**.
3. Follow the instructions for the screen you see.

| What you see | What to do |
| --- | --- |
| A manual opens | The ZIP included a project. You can try changes in the extracted copy. |
| The app asks you to choose a folder | The ZIP came without a project. For practice, make a copy of a trusted project folder first. Select that copy, choose a manual inside it and click **OK**. Saving changes the files in the folder you select. |

A **project** is a folder that holds manuals, reusable sections (called
*topics*), images and publishing templates. If you're working with
`CustomerDocumentation`, select that folder first. Then choose a manual
inside `Documents`. Selecting only `Documents` leaves out the topics,
images and templates.

To open another manual in the same project, click the project name in the
toolbar. To open another folder, choose **File → Open project…**.
The **Open** button is for a single file.

Click the globe in the toolbar to switch between **English** and **Svenska**.
Choose **System** to follow your computer’s appearance, or select **Light**
or **Dark**. The page stays white. The app remembers your choices on this
computer. Changing the menus leaves your manual and its PDF unchanged.

If the app won't start, check that you extracted the entire ZIP. This test
build is unsigned. If Windows blocks it or the window stays blank, report
the message to the person who sent you the file.

## Edit, save and check a manual

1. Edit the text directly on the page. To see which topics the manual uses,
   choose **Show included refernces**. Click a topic to open it in a separate
   window. In the manual, choose **Show included content** to read it in place.
2. Save your changes before closing the window. Use both project save
   commands if you changed the manual and its topics.

   | What you changed | What to choose | Where the change goes |
   | --- | --- | --- |
   | The manual itself or a topic in its own window | **Save to project** | Updates the file open in that window. |
   | A topic edited inside the manual | **Save included edits** | Updates the topic file. Other manuals that use the topic will show the change too. |
   | A new document or a separate copy | **Save .adoc** | Downloads one file. Linked images and topics stay in the project. |

3. Choose **Document → Document settings** to check the template. Save
   included edits before opening **PDF preview**. The preview uses your
   current manual draft and the last saved version of each topic.
4. Check the cover, contents, illustrations and page breaks. Choose
   **Back to editor** to make changes, then open **PDF preview** again.
   If a picture or template changes while the preview is open, choose
   **Refresh PDF**.

To start from a blank page, choose **New document**, enter a title and author,
pick a template and choose **Create document**. Use **Save .adoc** to keep
the file and **Open** to reopen it. The [writing guide](docs/authoring.md)
covers lists, links, images, tables, reusable text and page layout.

## Current status and roadmap

We checked included text and images in 19 CustomerDocumentation manuals
and previewed the Flush Frame installation manual with Asciidoctor PDF.
These checks used the files from the Windows ZIP on macOS. We still need
to run the app on Windows and watch a writer use it.

1. **Get feedback from a technical writer.** Try the [checklist](docs/technical-writer-review.md)
   with Source closed. Record where the writer needed help or a saved
   document changed unexpectedly.
2. **Make editing more reliable.** Fix the most disruptive problems first.
   Repeat each task and check the saved file after reopening it. The
   [coverage list](docs/asciidoc-formatting-coverage.md) tracks known limits.
   Some text stays read-only when editing it could damage the formatting.
3. **Check publication quality.** Compare PDFs with the production output
   for the same manuals, templates, fonts and images.
4. **Connect shared services.** Add version history, shared component
   management and an image library through the [project interfaces](docs/editor-architecture-decision.md).

## Build the Windows app with Tauri

Run the commands for your operating system from the root of this repository.
The [build script](tools/build-review.py) compiles the web editor and the
[Tauri 2 desktop app](src-tauri/) with one Cargo job at a time. It packages
them with Python, Ruby and Asciidoctor PDF. Building the Rust executable
alone leaves out files the app needs at startup.

**Output** · `target/review/AsciiDoc Editor Windows x64.zip`

By default, the app asks the writer to choose a project folder. To have
it open a manual automatically, [include a project](#include-a-project-in-the-zip)
when you run the final command.

### On Windows

Install the [Windows build tools for Tauri](https://v2.tauri.app/start/prerequisites/),
including the C++ tools and WebView2, plus stable Rust for x64 MSVC,
Python 3.10 or later, [Trunk 0.21.14](https://github.com/trunk-rs/trunk/releases/tag/v0.21.14)
and 7-Zip. Make sure PowerShell can find `python`, `cargo`, `trunk` and `7z`.

```powershell
rustup target add wasm32-unknown-unknown x86_64-pc-windows-msvc
python tools/build-review.py --windows
```

### On macOS or Linux

To build the same Windows ZIP, install stable Rust, Python 3.10 or later,
Trunk 0.21.14, Ruby with RubyGems, and either bsdtar or 7-Zip.
Put [LLVM-MinGW](https://github.com/mstorsjo/llvm-mingw/releases) in
`target/local-tools/llvm-mingw/` or put `x86_64-w64-mingw32-clang` on `PATH`.
The web build runs offline on these systems. Fetch the Rust dependencies
first and install the version of `wasm-bindgen-cli` that matches `Cargo.lock`.

```sh
rustup target add wasm32-unknown-unknown x86_64-pc-windows-gnullvm
cargo fetch --locked
cargo install wasm-bindgen-cli --version 0.2.127 --locked --jobs 1
python3 tools/build-review.py --windows
```

### Include a project in the ZIP

After setting up the tools above, use this command **instead of** the final
build command. Both builds write the same ZIP filename. Move an earlier ZIP
elsewhere if you need to keep it.

This example requires a separate checkout of `CustomerDocumentation` in
the repository root. It opens the DriveOver Flush Frame installation manual.
Use `python3` in place of `python` on macOS or Linux.

```powershell
python tools/build-review.py --windows --project-root CustomerDocumentation --document Documents/TEAA0547Y56A1_IM_Flush_Frame_en-GB.asc --template-directory _themes
```

For another project, set `--project-root` to the folder containing its
manuals and resources. Give `--document` and each `--template-directory`
a path relative to that folder. Repeat
`--template-directory` for multiple folders. If omitted, the builder looks
for `_themes` and `themes` at the project root.

**Check the contents before sharing the ZIP.** The builder copies supported
files from the entire project folder, including unused images, archived
manuals, fonts and templates. Send the ZIP only to people who may see those
files.

The builder skips symbolic links and names beginning with a dot. That
excludes Git history and custom template copies in `.editor-templates`.
If a manual uses a custom copy, supply that file separately and restore it
at the same path in the extracted project before checking the PDF.

### Test the build

Extract the ZIP to a new folder on Windows. Open the app, check a topic
and an image, save a change in a test copy, reopen it and check the PDF.
The [Windows workflow](.github/workflows/windows-review.yml) automates a
startup and publishing check with a sample project. See the
[development guide](docs/development.md) for the CustomerDocumentation
checks, local development and PDF configuration.

The build also creates `target/review/AsciiDoc Editor.html`. This separate
file opens a single document in a browser. Use the Windows ZIP for project
folders, included files and PDF preview.

## Other references

- [Embed the editor in a web page](docs/embedding.md)
- [How the editor handles AsciiDoc and how to test it](docs/asciidoc-compatibility.md)
- [Comparing writer workflows with Paligo](docs/paligo-workflows.md)
- [MIT licence](LICENSE)
