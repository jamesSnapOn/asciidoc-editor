# Compare Typst drafts with Asciidoctor PDF

Use **Typst draft** for a quick look while writing. Use **PDF preview**
to check the actual publication. You can also switch renderers in the
preview toolbar. Both use the current draft. Save edits to included
files before checking the whole document.

## Enable the prototype

Build the [browser editor](development.md#build-the-browser-editor) and
[install Asciidoctor PDF](development.md#install-the-pdf-publisher).
Use a current stable Rust toolchain (1.96 or later). Run these commands
from the repository root with a trusted project. Replace the project
folder and document with your own.

```sh
cargo build --manifest-path publishers/typst/Cargo.toml --release --locked -j 4
cargo project --dist target/preview --project-root path/to/project --document guide.adoc --discover --typst-adapter publishers/typst/target/release/asciidoc-typst
```

Open [the editor](http://127.0.0.1:8081/). Stop the service with Ctrl+C
before changing its options. For Windows, append `.exe` to the adapter path.
For a local Tauri build, set `ASCIIDOC_TYPST_ADAPTER` to the absolute path
of the executable before starting the app. The Windows package does not
bundle the experimental publisher.

The project service offers Typst when configured with a trusted executable
in the default trusted project mode. Leaving the option unset keeps the
usual Asciidoctor preview. Both renderers use the same local service.

## Inspect saved proofs

Open `pdf-comparison/index.html` in the checkout where the comparison ran.
Expand any document to open both PDFs or jump to the page for a section.
The page numbers count physical sheets starting with the front cover.
The comparison stores PDF files and timing records under
`pdf-comparison/manuals/`. Git ignores this folder, so PDFs made from
your documents stay out of the editor's history.

To rebuild the report from saved PDFs, put Node.js 22+, qpdf and Poppler
tools on your path. This command never starts a publisher.

```sh
node tests/compatibility/publisher-report.mjs pdf-comparison \
  'guide:1:1:Cover' 'reference:9:10:Parts table'
```

Each example after the folder is optional. It has the form
`prefix:page:page:caption`: a filename prefix that matches one document,
the page in the Asciidoctor PDF, the page in the Typst draft and a caption. The report also writes `comparison.json`.
Matching uses bookmark titles and counts repeated headings in order.
Text extraction can split words, miss text inside images or return
drawing labels. Inspect flagged pages visually.

## Update the saved comparison

On macOS or Linux, use the following commands to compare every
document in one folder of your project. Pass the project folder, the
output folder and the documents, relative to the project folder.
Use distinct filenames. The service runs read-only during this test.

```sh
cargo build --manifest-path service/Cargo.toml --locked
project=path/to/project
set -- "$project"/docs/*.adoc
# Pass paths relative to the project root.
PUBLISHER_JOBS=3 node tests/compatibility/compare-publishers.mjs "$project" pdf-comparison/manuals "${@#"$project"/}"
```

Run the report command again after new proofs are saved. The comparison
reuses a saved PDF after checking its checksum, the project contents and
the publisher version or adapter binary. Changing a single project file
invalidates the entire project snapshot because includes and artwork can
be shared. Set `PUBLISHERS=typst` to update only drafts. Use a separate
output folder if the installed fonts, extensions or service configuration
change, or for fresh timing runs. This cache serves the comparison only.
The editor always renders the current draft on request.

## What the prototype showed

These results come from 19 documents in a private sample project. Median preview time was 33.361 s
with Asciidoctor PDF 2.3.28 and 2.315 s with Typst 0.15.1. Each batch ran
up to three local workers. The Asciidoctor batch overlapped build work.
These timings measure one HTTP request per document through receipt of the
PDF and exclude the viewer. Use them as an indication of responsiveness.

- All 19 Typst requests finished sooner. Asciidoctor produced 848 pages
  across the documents and Typst produced 852.
- Seven documents kept the same page count. Of 533 matched section
  bookmarks, 78 changed pages. The drafts had 24 additional bookmarks.
- One 32-page installation manual kept all its pages. The revision
  table, heading weights, line wrapping and warning icons differ. The
  revision footer wraps onto a second line close to the paper edge.
- In one spare parts manual, page 9 contains the parts
  table in Asciidoctor and the assembly drawing in Typst.
- Text checks flagged possible unprocessed markup in 15 drafts.
  Examples include unresolved attributes in an indented note and a
  printed page break. Do not rely on the drafts for release approval.

## Implementation and tests

The optional Rust executable uses the editor's AsciiDoc parser and
include path helpers, a [local copy of adocers-typst](../vendor/adocers-typst/LOCAL-CHANGES.md)
and the embedded Typst compiler. It reads a JSON request on standard input,
writes PDF bytes on standard output and reports diagnostics on standard
error. The project service checks the selected document and variants and
applies its normal preview timeout. No additional listener is needed.

The adapter interprets a subset of theme settings for covers, page size,
margins, fonts, headers and footers. It uses installed fonts and Typst
fallbacks. Theme inheritance, custom extensions, diagrams, equations,
per-occurrence image sizing and complex print layouts need further work.

```sh
cargo test --release --locked --manifest-path publishers/typst/Cargo.toml
node tests/compatibility/typst-workflow.mjs
```

The browser test uses Chrome, Playwright and Poppler. It checks both
renderers with Source hidden using a temporary project and an unsaved edit.
