# AsciiDoc compatibility for a visual editor

## The language baseline

As of December 2026, the Eclipse Foundation lists the AsciiDoc Language project as incubating and the language website describes the specification as under development. The published AsciiDoc language guide is the pre-spec reference. It identifies Asciidoctor as the definition of modern AsciiDoc until the first specification is ratified. Pin the reference processor and version when reporting results, then revisit the baseline when Eclipse publishes a ratified version. [Eclipse project](https://projects.eclipse.org/projects/asciidoc.asciidoc-lang) · [Specification status](https://asciidoc.org/#specifications) · [Language guide](https://docs.asciidoctor.org/asciidoc/latest/)

The Eclipse Technology Compatibility Kit (TCK) checks parsing and some processor behavior against the specification. HTML, DocBook and other conversion output are outside its current scope, as are visual editor behavior and preservation of the original source. Track TCK results against a pinned revision and use the Eclipse process for any certification claim. [Eclipse TCK and certification process](https://gitlab.eclipse.org/eclipse/asciidoc-lang/asciidoc-tck)

## Processor families

| Target | Compatibility implications |
| --- | --- |
| Asciidoctor (Ruby) | Reference for modern AsciiDoc. The core Ruby gem provides a CLI and API. Its built-in backends include HTML5, DocBook 5 and man page output. [Asciidoctor](https://docs.asciidoctor.org/asciidoctor/latest/) · [Converters](https://docs.asciidoctor.org/asciidoctor/latest/convert/available/) |
| AsciidoctorJ | Java API and CLI backed by Asciidoctor running on JRuby. Match the bundled Ruby core version for parser comparisons. Check Java extensions, installed gems and resource resolution in the JVM environment. [Ruby runtime](https://docs.asciidoctor.org/asciidoctorj/latest/ruby-runtime/) · [Distribution](https://docs.asciidoctor.org/asciidoctorj/latest/project/project-layout/) |
| Asciidoctor.js | Versions through 3.x transpile Ruby via Opal. The 4.x line is a native JavaScript rewrite with asynchronous parsing and conversion and a changed extension interface. Test 4.x independently against the pinned Ruby reference and exercise resource loading in the actual browser or Node environment. [v3 to v4 migration](https://docs.asciidoctor.org/asciidoctor.js/latest/setup/migration-guide/) · [Installation](https://docs.asciidoctor.org/asciidoctor.js/latest/setup/install/) |
| AsciiDoc.py | The original Python processor handles an older dialect. The migration guide for 8.6 documents differences in backtick substitutions, the default XHTML 1.1 backend, `.conf` files and Python filters. Asciidoctor's deprecated `compat-mode` approximates some legacy syntax. A legacy compatibility claim needs its own pinned processor and configuration. [AsciiDoc.py](https://github.com/asciidoc-py/asciidoc-py) · [Migration guide](https://docs.asciidoctor.org/asciidoctor/latest/migrate/asciidoc-py/) |
| `asciidoc-parser` + `asciidoc-html5` (Rust) | These power the editor's parser and HTML renderer. The renderer aims for Asciidoctor HTML5 parity. The parser documents gaps that include book parts, `compat-mode`, two-line headings, inline attribute assignment, direct URL includes and extension processors. These need explicit cases even when the editor preserves their source. [Parser scope](https://docs.rs/asciidoc-parser/latest/asciidoc_parser/#no-planned-support-for-some-asciidoc-features) · [Extension scope](https://docs.rs/asciidoc-parser/latest/asciidoc_parser/#extensions) · [Renderer](https://docs.rs/asciidoc-html5/latest/asciidoc_html5/) |
| Other implementations | Eclipse Austen aims to provide an independent JVM implementation. The separate Rust `asciidocr` project reports passing its targeted TCK cases and still lists gaps including conditionals and tagged includes. Go libraries such as `libasciidoc` and `asciidoctor-go` document their own feature sets. Compare them on the subset each claims to handle. [Eclipse Austen](https://asciidoc-wg.eclipse.org/projects/eclipse-austen/) · [`asciidocr`](https://docs.rs/asciidocr/latest/asciidocr/) · [`libasciidoc`](https://github.com/bytesparadise/libasciidoc) · [`asciidoctor-go`](https://github.com/shuLhan/asciidoctor-go) |

## Reproducible processing profiles

Record the processor and core versions, backend, document type, embedded or standalone output, attribute overrides, base directory, include policy, available resources, extension versions and external tools. For example, an include expands before parsing and can select tagged lines or offset headings. A missing resource, changed base directory or different policy can change the resulting document model with identical source bytes. Ruby Asciidoctor defaults to `UNSAFE` from the CLI and `SECURE` from the API. Set the intended mode explicitly in comparisons. Apply a separate HTML sanitization policy to preview output from untrusted documents, since passthroughs and substitutions can emit raw markup. [API options](https://docs.asciidoctor.org/asciidoctor/latest/api/options/) · [Includes](https://docs.asciidoctor.org/asciidoc/latest/directives/include/) · [Safe modes](https://docs.asciidoctor.org/asciidoctor/latest/safe-modes/)

Antora resolves includes, cross-references and images using its component, version, module and resource catalog. The playbook can supply attributes and register extensions. Verify Antora behavior in a pinned site build with the relevant content sources and playbook. Likewise, PDF, EPUB and reveal.js need their configured converters. Extensions can change inputs, the parsed model or emitted output. Diagram extensions may require external rendering tools. [Antora resource IDs](https://docs.antora.org/antora/latest/page/resource-id/) · [Antora playbook settings](https://docs.antora.org/antora/latest/playbook/configure-asciidoc/) · [Converters](https://docs.asciidoctor.org/asciidoctor/latest/convert/available/) · [Extensions](https://docs.asciidoctor.org/asciidoctor/latest/extensions/) · [Asciidoctor Diagram](https://docs.asciidoctor.org/diagram-extension/latest/)

### Previewing publishing templates

Keep authoring commands and property forms outside the rendered document. With the viewport and styles held fixed, selecting a link or opening its form should leave the positions and dimensions of rendered content unchanged. A section insertion should update the document through ordinary section syntax and let the existing template and TOC settings determine its appearance.

The canvas uses the editor's HTML5 renderer. The optional [local PDF preview](development.md#previewing-a-publishing-theme-locally) renders the current draft with Asciidoctor PDF using a configured entry and publishing working directory. To verify a publishing profile, use its converter version, theme, fonts, assets, includes and project root. Compare the resulting pages with a direct publishing run for layout, page numbers, running headers and footers, and TOC entries. [Applying an Asciidoctor PDF theme](https://docs.asciidoctor.org/pdf-converter/latest/theme/apply-theme/)

## What the editor can promise and test

1. **Preserve source.** Keep open/save and no-op editing byte-stable for accepted input. Splice visual edits into the owning source ranges and verify that untouched text retains its bytes, including whitespace, delimiter choices, comments, unknown attributes and extension syntax. Resolve content for display without inlining includes or replacing directive text. Where the source location is ambiguous, keep the original region intact and mark it as preserved with limited editing.
2. **Verify visual authoring per feature.** For each advertised construct, exercise import, visual insertion, meaningful edits, undo, save and reopen. Validate both the saved source and the expected semantics after parsing it with the target processor. Report the level of support for each construct and profile, including when a region is merely preserved or a dependency is missing.
3. **Verify previews and publishing per profile.** Compare diagnostics and a normalized document or HTML structure under matched options. Compare output bytes only where the profile promises that, with volatile values such as timestamps controlled. Use the actual backend or site pipeline for any output claim.

That contract lets an unknown or future construct survive editing until a processor or editor adapter supports its semantics. A compatibility report can show precisely what was edited, parsed and rendered for a given profile. Support for every future syntax or arbitrary extension cannot be established by a finite test suite.

## Upstream test and reference material

- Start with a pinned [Eclipse TCK revision](https://gitlab.eclipse.org/eclipse/asciidoc-lang/asciidoc-tck) for standardization work and identify the assertions it covers.
- Use [Asciidoctor Ruby tests and fixtures](https://github.com/asciidoctor/asciidoctor/tree/main/test), [Asciidoctor.js test guidance](https://github.com/asciidoctor/asciidoctor.js/blob/main/CONTRIBUTING-CODE.adoc) and [AsciiDoc.py tests](https://github.com/asciidoc-py/asciidoc-py/tree/main/tests) for processor-specific behaviors. Run external suites from pinned upstream checkouts or create minimal independent fixtures for the relevant behavior.
- Build the editor's feature and option matrix from the [syntax quick reference](https://docs.asciidoctor.org/asciidoc/latest/syntax-quick-reference/), [built-in document attributes](https://docs.asciidoctor.org/asciidoc/latest/attributes/document-attributes-ref/) and [Asciidoctor API options](https://docs.asciidoctor.org/asciidoctor/latest/api/options/). Add editor-specific source-preservation and authoring tests because the processor suites exercise their own public entry points.

## Browser audit

The [starter fixtures](../tests/compatibility/cases.json) are standalone examples that use synthetic content. The [runner](../tests/compatibility/run.mjs) opens each fixture in a fresh browser session, starting from **Open file…** on the start screen. It checks its rendered target, downloads the untouched source, and tries a targeted visual edit. It compares the downloaded bytes with the expected file and checks that the edited target renders again after reopening. Separate toolbar cases exercise commands with undo and redo. All actions run in Rich text mode.

To run this audit with the other core checks, run
`node tests/compatibility/core.mjs`. It needs only Node.js, Chrome,
Playwright and the builds in this repository. See
[Run the browser checks](development.md#run-the-browser-checks).

To run the audit on its own, serve the web build, for example with
`trunk serve --address 127.0.0.1 --port 8081`, and pass its address.
Playwright also supports selecting an installed Chromium-based browser
with `BROWSER_CHANNEL`. [Playwright browser requirements](https://playwright.dev/docs/browsers)

```bash
npm install --prefix target/compatibility-tools playwright
PLAYWRIGHT_MODULE="$PWD/target/compatibility-tools/node_modules/playwright/index.mjs" \
  node tests/compatibility/run.mjs http://127.0.0.1:8081/
```

The default run reports the baseline. With `--strict`, failures, unmeasured
imports and unknown workflow IDs cause a nonzero exit. The tests compare exact
saves with expected AsciiDoc. They watch for focus, input and visibility on
the Source pane during editing, preview, navigation and reopening.

### Checking the writer matrix

The [case index](../tests/compatibility/matrix.json) follows the row order
of the [writer matrix](asciidoc-formatting-coverage.md). Run
`node tests/compatibility/check-matrix.mjs --inventory` to detect missing rows
or stale case names without starting a browser. It checks registration only.

Build the Rust project service once with
`cargo build --manifest-path service/Cargo.toml --locked -j 1`.
The project checks launch the resulting binary with a temporary project
for each workflow. Set `EDITOR_PROJECT_SERVICE` to its absolute path if
you use a custom Cargo target directory.

### Optional: the full publishing run

The full run adds the published PDF to every check. It needs the optional
tools listed in [Run the browser checks](development.md#optional-checks).
Any check whose tool is missing prints `Skipped` and the tool it needs.

Run the browser checks sequentially on a static build. The tests serve
`target/preview` unless you set `EDITOR_DIST`. Set `ASCIIDOCTOR_PDF` to the
publishing executable if it isn't on `PATH` or in `target/pdf-gems`.
The full check uses Chrome, Playwright, Poppler, a Python interpreter with
Pillow and pypdf in `PDF_GEOMETRY_PYTHON`, and the configured Ruby
installations for Rouge, Mathematical, PlantUML and Graphviz. The full
media test generates short local clips with ffmpeg.
Select two working templates with `PDF_TABLE_TEMPLATE` and `PDF_SECOND_TEMPLATE`,
using the names shown in your test service's template picker.
Before starting the test service, copy `tests/compatibility/fixtures/running-fields-theme.yml`
into the disposable project's `_themes` directory to test editable footer fields.
In that same directory, create `invalid-theme.yml` containing `extends: [`
to check how the editor reports a broken theme.
Use a test service with its **own disposable writer template directory**.
The template workflow saves real copies there. Project tests use temporary
files and loopback publishers.

```sh
export PDF_TABLE_TEMPLATE='First template' PDF_SECOND_TEMPLATE='Second template'
export PDF_RUNNING_TEMPLATE_FILE=running-fields-theme.yml
export PDF_INVALID_TEMPLATE=Invalid PDF_INVALID_TEMPLATE_FILE=invalid-theme.yml
node tests/compatibility/run.mjs 'http://127.0.0.1:8082/?pdf-preview&writer-templates' --strict --report=target/editor.json
VERIFY_MATH_PDF=1 node tests/compatibility/project-profiles.mjs --report=target/projects.json
node tests/compatibility/publishing-profiles.mjs --report=target/profiles.json
TEST_GRAPHVIZ=1 node tests/compatibility/diagram-profile.mjs --report=target/diagrams.json
node tests/compatibility/check-matrix.mjs --html=target/writer-coverage.html target/editor.json target/projects.json target/profiles.json target/diagrams.json
```

Open the optional HTML report locally to search for a writer action and
expand its results. It contains case names and outcomes without document
contents. Each registered case must have a result and belong to at least
one story. The overall count includes each case once. A checkpoint from an
interrupted run is marked incomplete. To rerun a case, pass `--case=ID` to
the editor runner or a positional name to the project or profile runner.
Use `--list` to find valid names. Save reruns in separate files and pass
those files last. A later result for the same ID supersedes the earlier one.
Keep the reports to distinguish a complete run from targeted retesting.
The checker rejects unknown IDs, duplicates within a report, unfinished runs
and standalone editor results that could omit the PDF assertions.

### Checking a project for protected prose

With a standalone editor running locally, the optional corpus check imports
each AsciiDoc file into an isolated Chrome session and keeps Source hidden.
It blocks network requests after startup and never writes to the project.

```sh
PLAYWRIGHT_MODULE="$PWD/target/compatibility-tools/node_modules/playwright/index.mjs" \
  node tests/compatibility/audit-prose.mjs --strict --exercise /path/to/project > target/prose-audit.json
```

Set `AUDIT_ORIGIN` to choose another local standalone server. The report
separates include references from author text and code samples from exposed
block macros. It checks individual text nodes for editability. An editable
paragraph whose words are all locked fails inspection. An include link with
no mapped directive is flagged for review. A deliberately authored link
with an include role can also trigger this check.

Use `--exercise` for one trial insertion per file with editable prose or
`--exercise-all` to type into each visible editable paragraph in batches
of up to 20. Both modes check the exact byte changes on Save, Undo to the
original file, reopening and exporting again. Chrome discards temporary
downloads. Add `--check-includes` to open each mapped include in its
property form, verify the populated target against the original directive,
press Escape and check that saving retains the original bytes. Omitting
all three flags checks only the rendered document. The workflow runner and
project check monitor Source visibility and input
while the writer works. The project check alone cannot certify edits
inside each text style, list, heading or table.

### Checking the publishing preview

Generate a reference PDF using the normal publishing command for the
document configured in the running local preview service. With `pypdf`,
`mutool` and `pdftotext` installed, run the comparison against that file.

```sh
python3 tests/compatibility/compare-preview.py --port 8081 path/to/published.pdf
```

The check sends the profile’s own saved document back to the same loopback
service. It compares page boxes, text including page breaks, link rectangles
and destinations, and page pixels at 72 DPI. It processes the two PDFs
sequentially and retains only checksums of the rendered pages.

### Desktop checks on 15 December 2026

*Sample A* and *Sample B* below are two PDF templates from a private sample project that isn't part of this repository.

Chrome 159 exercised all 34 [writer stories](asciidoc-formatting-coverage.md)
with Source hidden. The editor checks combine a full run, added workflows
and focused reruns after changes. Only the latest result for an ID counts.
The matrix counts each test once even if it is useful for several stories.

| Scope | Passed | What the check exercised |
| --- | ---: | --- |
| Editor | 585 | 35 imported fixtures with exact exports, 10 toolbar and history checks, 540 canvas and publishing workflows |
| Isolated projects | 70 | File selection and ownership, project links, included documents, media, alternative profiles and saving |
| Publishing profiles | 11 | Template copies, style inheritance, printed media, covers, columns, icons, source listings and fallback behavior |
| Diagram families | 2 | PlantUML sequences and Graphviz graphs, including nested record fields and named connections |

After deploying the final deletion changes, Chrome passed 47 targeted
standalone checks and 99 project checks. These included
the startup introduction with a hard break, generated contents, existing
bullets, cancelling image edits, cutting full paragraphs and removing
figures in table cells with and without incoming links. These reruns do
not add to the distinct case count above.

The read-only audit imported 187 project files. In the 105 files with
visible prose, Chrome made 1,178 trial insertions, one in each visible
paragraph. It verified the exact surrounding bytes, Undo and reopening.
All 465 include property forms opened with the expected path. Cancelling
and exporting preserved the originals. No protected paragraphs, exposed
block directives or unmapped includes were found in this collection. The
audit checks editing references in standalone files. Actual resolution
is covered separately by the project and PDF checks.

The read-only comparison of a 32-page document from the private sample project matched the direct publishing run
on all 32 pages and 46 links, including text, page boxes and 72 DPI
rendering. Two other documents from the same project produced usable previews.
The diagnostic test uses a deliberately malformed theme in a disposable project.

The results cover the named actions and configurations. Arbitrary extensions,
active HTML, ambiguous references, and other combinations outside these
fixtures require separate assessment. An exact unchanged export of an
unknown construct is evidence of preservation only.

### Historical baseline

Chrome 158 against the local Trunk server, with `asciidoc-parser` 0.31.1 and `asciidoc-html5` 0.2.2 from `Cargo.lock`.

| Check | Result |
| --- | ---: |
| Fixture target visible in preview | 34/34 |
| Open and save without editing preserves all bytes | 34/34 |
| Targeted edit saves exactly the expected bytes and the target renders after reopening | 21/34 |
| Visual creation, undo and redo for bold, italic, monospace, section heading and two list types | 6/6 |
| Removing the wrapper from a two-paragraph quote restores both paragraphs | 0/1 |

- **An edit can change the wrong source.** Editing a visible sentence changed its identical copy inside an inactive conditional. Removing quote formatting from the first of two paragraphs deleted the second paragraph.
- **Edits can rewrite other bytes.** Editing a paragraph converted the entire CRLF fixture to LF. Editing a cell rewrote separator spacing in neighboring cells. Changing a quote attribution altered the spacing in its attribute list. These and the conditional case account for four unexpected source changes in text edits.
- **Nine targeted text edits had no editable text run.** The gaps included numbered linked section titles, three list forms, a listing with a callout, a link label with options, a cross-reference label, conditional content, and inline passthrough. These checks cover the sampled forms and proposed visual actions.
- **Several earlier fixes passed their sampled cases.** The explicit `+` hard break survived editing, and changing a table of contents entry via its Rename button saved the section title and preserved its link target. The visual TOC title edit also passed.

The audit now also exercises the shared link form for paragraph links,
cross-references, and generated contents entries. Targeted runs can select
fixtures with repeated `--case=<id>` options. In the desktop authoring run,
all 35 fixtures saved unchanged when opened and saved without editing.
27 of 35 targeted edits saved the expected bytes and rendered after reopening.
All 10 toolbar checks and all six canvas checks passed. This run verifies
CRLF saves, edits around active and inactive conditionals, edits inside
AsciiDoc table cells, and unwrapping a compound quote without losing its other
paragraphs. Canvas checks cover link navigation, rollover geometry, creating
and reopening a blank document, insertion beside a nested list item, and
section deletion with undo and redo.

That earlier run identified numbered linked headings, explicit ordered lists,
list continuations, description lists, callouts, and inline passthrough as open
cases. It also exposed spacing changes when editing an escaped table separator
or a quote attribution.

The expanded authoring suite checks the new visual forms and structural
controls with Source hidden. Numbered linked headings, explicit ordered items,
continued list text, and description definitions now pass the edit, exact
export, and reopen checks. Focused Chrome reruns also verified that escaped
table separators and quote attributions retain their source spacing. The
single-text passthrough fixture now retains its original HTML wrapper when the
writer changes the displayed text. The [formatting inventory](asciidoc-formatting-coverage.md)
records the remaining writer workflows and the relevant converter checks.

An earlier Chrome run passed all 35 preview, exact-save, edit and reopen
fixtures. It also passed 10 visual toolbar checks and 30 document canvas
checks. The callout fixture verifies editing adjacent code while preserving
its marker. A separate callout workflow now exercises adding, moving,
renumbering and removing paired markers and explanations. The runner checks
that the Source pane is hidden and waits for each file to finish opening
before interacting with the canvas.

An earlier strict Chrome run passed 104 checks with Source hidden. The run
covered 35 import, preview, exact-save, edit and reopen fixtures, 10 toolbar
checks, and 59 canvas workflows. The canvas checks include typed and reopened
bullets with apostrophes, Escape from image editing, clearing formatting through
a link and editing it after reopen, compound block conversion, table imports and
spans, paired code callouts, conditional blocks, adjacent include links,
bibliography citations, and page-break orientation. The [coverage inventory](asciidoc-formatting-coverage.md)
records which variants and publishing behaviors still need work.

A strict Chrome run passed 225 checks with Source hidden, including
35 import fixtures, 10 toolbar workflows, and 180 canvas workflows. The
browser cases use actual mouse drags and Shift+Arrow across paragraph
boundaries. They clear formatting, copy and cut formatted text, and limit
replacements to the selected text. The same runner checks structural table
edits through spans, editable blocks within a table cell, renaming local
figure and contents destinations, and save and reopen from a blank themed
draft. It checks that converting a typed paragraph into bullets retains the
caret so Enter adds the next item in order. Separate fixtures exercise
managed includes, optional diagram and mathematical publishing profiles,
and the two-column PDF profile. A later focused run checks a legacy title
conversion and the full two-template draft and publishing workflows on the
same build. These checks cover named workflows and source
layouts. The formatting inventory tracks the combinations still open.

The full strict Chrome audit passed 318 workflows with Source hidden. Two
browser shards used the same build and pinned publishing profile. They
covered 35 import and editing fixtures, 10 toolbar and history checks, and
273 canvas and publishing workflows. The run covered the 5.4 MiB image
round trip, mixed line endings through visual movement and Undo, named
paper sizes, description-list layout, and hard breaks in native tables.
Separate browser fixtures cover managed includes and optional publishers.

The 454-case Chrome audit exercised 35 import and editing fixtures,
10 toolbar and history workflows, and 409 canvas and publishing workflows
with Source hidden against the pinned Asciidoctor PDF service. Two publishing
checks exceeded a short test timeout under parallel load and passed when
replayed against the same editor with the normal publishing timeout. The audit covered
independent cell Undo, formatted link creation, editing authored bullets,
Escape from image properties, and writing a themed document from a blank
page. Subsequent focused runs covered editing a manually placed table of
contents, moving or promoting sections, choosing a named figure, table,
listing, sidebar or bookmark destination, navigating a project cross-reference,
and copying an inline image with surrounding formatted text. The local
coverage inventory records current workflow limitations.

A later strict run passed 474 workflows with Source hidden across four Chrome
shards on one editor build and the pinned PDF profiles. This covered 35
import fixtures, 10 toolbar and history workflows, and 429 canvas and
publishing workflows. The inventory still tracks individual cases that
require more authoring or publishing coverage.

Later Source-hidden Chrome runs verified that the default sample’s opening
paragraph stays editable through its inline code, bold phrase, hard break,
and adjacent soft wrap. An imported disclosure keeps its trailing spaces
and authored hard break when its text is edited. Enter between two sentences
keeps both paragraphs inside the same disclosure. The tests save, undo and
reopen the exact AsciiDoc. Additional runs in Default and Sample A cover
pasting a multi-level outline into the first paragraph of a new Book and
editing nested list items stored inside a quoted CSV or TSV cell. Pinned
Sample A runs also verify the nested list when a preceding item owns a
compact admonition and when a peer list follows outside the cell.
Enter also splits a list item inside a quoted CSV or TSV cell. Chrome
checks focus, immediate typing, exact neighboring fields, Undo and reopen.
An Enter at the end of the last item creates an editable sibling. The
pinned Sample A PDF keeps the original item and its attachment in order.

Default and Sample A also pass moving an authored keyboard shortcut,
button label, menu path, or live document attribute through the clipboard.
The destination resolves the authored attribute in its local context and
the PDF prints the selected variant. Chrome verifies exact source, Undo,
reopen, and restoring each populated property form. Copying an attribute
into a paragraph that disables attribute processing leaves that paragraph
intact and keeps the original source available.

## Publishing preview check

*Sample A* and *Sample B* below are two PDF templates from a private sample project that isn't part of this repository.

The local preview and direct publishing command both used Asciidoctor PDF
2.3.28 with Asciidoctor 2.0.26 from the document's publishing working directory.
The sample document produced 32 A4 pages in both runs. Extracted text and
page breaks matched, all 32 pages had identical rendered pixels at 72 DPI,
and all 46 internal link annotations matched. The local publishing profile also
assembles all 17 directly and transitively included files in the HTML editing
canvas. The publishing and browser checks use the original project files without
changing them.

Chrome also rendered a PDF whose figure asset was missing. The preview showed
the converter's warning alongside the PDF. Removing the figure through Rich
text cleared the warning on the next render. Undo restored the figure and the
warning. A separate two-column PDF fixture verified that selecting **Next
column** placed the following paragraph in the right column of the same page.

A separate draft contained two native cross-references, including one whose
target only exists in PDF. The pinned preview flagged the unresolved link and
opened the existing link form with its label and target populated. Chrome
verified Escape, repairing it by choosing the destination, exact source,
the actual named PDF destination, Undo, and reopening.

A separate blank draft used the Sample A theme selected in **New document**.
Both test paragraphs appeared on page 1 before the edit. The second moved to
page 2 after inserting a page break in Rich text. The template, author, text,
and break survived saving and reopening the AsciiDoc file.

A second draft selected **Sample B**, A4, and landscape in the
visual settings. Its two paragraphs began on page 1. Adding a break moved
the second paragraph to page 2, and Undo returned it to page 1. The generated
PDFs had 2, 3, and 2 pages respectively, including the theme's additional
page, and each used the requested 841.89 × 595.28 pt landscape page size.

A publishing layout comparison used the private sample project's theme.
Changing the left and right margins to 30 mm moved the body text from
72.00 to 85.04 pt. Branded running content and the back cover still appeared.
The converter also verified omitting the cover, substituting a blank page
or an image, and restoring the original branded cover. A page rotated to
landscape measured 841.89 × 595.28 pt and used its separate 1.5 in margin.

Inline and displayed AsciiMath and LaTeX expressions save as standard AsciiDoc.
The canvas displays equation notation in an editable document. A separate
local PDF profile used Asciidoctor Mathematical 0.3.5, Mathematical 1.6.20,
and AsciiMath 2.0.6 with Asciidoctor PDF 2.3.28. Chrome kept Source hidden
while creating, editing, reopening and printing an inline equation. Poppler
confirmed vector paths for the inline LaTeX fraction and displayed AsciiMath
root in the printed page. The publisher without that extension displays
equation notation as text. [Asciidoctor PDF STEM support](https://docs.asciidoctor.org/pdf-converter/latest/stem/)

Run `node tests/compatibility/project-content.mjs --math` with those gems
available in the publishing installation and `pdftotext` and `pdftocairo`
on the test PATH. The fixture enables the extension and SVG output in a
temporary project and checks that generated files stay outside the project.

## Coverage requirements

The [formatting coverage matrix](asciidoc-formatting-coverage.md) tracks visual
authoring and publishing separately from preservation. Exercise creation,
editing, structural changes, Undo and Redo, and reopening with Source hidden.
Test ordinary syntax, equivalent spellings, combinations with adjacent
constructs, and incomplete input during editing.

| Area | Cases and writer actions to cover |
| --- | --- |
| Document structure | Articles, books and parts, discrete headings, IDs and roles, author and revision metadata, numbering, TOC placement and depth, index entries. Edit a generated TOC label through its section title and verify stable links. |
| Prose and inline content | Constrained and unconstrained formatting, nested formatting, substitutions and escapes, soft wraps and hard breaks, inline anchors, attribute references, footnotes, keyboard shortcuts, buttons, menus, math and Unicode. Test selection, paste and edits at formatting boundaries. |
| Lists and blocks | Nested ordered and unordered lists, explicit starts, description and check lists, continuation blocks, examples, sidebars, open blocks, admonitions, quotes, verse, thematic breaks and page breaks. Change types, nest, move and split items without losing siblings or attached metadata. |
| Verbatim and code | Literal, listing and source blocks, language and highlighting options, substitutions and callouts. Preserve indentation and change a callout and its description together. |
| Tables | Header, footer, caption, alignment, column widths, row and column spans, cell styles, escaped and custom separators, PSV/CSV/DSV/TSV, nested AsciiDoc cells. Edit cell text and properties, merge and split cells, and insert or remove rows and columns. |
| Links and media | Intra- and interdocument references, quoted link attributes, local and remote images, video, audio, alt text and captions. Change the target or asset without changing its label or unrelated options. |
| Project and preprocessing | Includes, tags and line ranges, offsets, relative paths, nested and shared parts, conditionals, attribute scope and overrides, and backend-dependent content. Preview the selected variant and write to the file that owns the visible text. |
| Publishing and extensions | Passthroughs, macros, custom converters, themes and generated content. Define compatible versions and options, then exercise the visual adapter and the publishing pipeline for each supported extension. |
| Source fidelity and recovery | LF, CRLF and mixed line endings, BOM, trailing whitespace, comments, unknown syntax, duplicate text, stale edits, and input with errors. Verify untouched bytes and safe retry or undo. |

## Implementation sequence

1. **Make edits target the source that produced the preview.** Represent the loaded document as original bytes keyed by file and revision. Give each editable field a verified source span and an operation that can express the intended edit. Validate source ownership and expected bytes before applying an atomic patch. Use parser provenance across every covered line and account for Unicode coordinate differences between the browser, parser and file. Protect text that belongs to a different file, inactive conditional branch, sibling node or block delimiter. Begin with ordinary paragraphs and shared commands that can replace whole blocks. [Paragraph marking](../src/wysiwyg.rs#L128) · [Wrapper command](../src/wysiwyg.rs#L983) · [Existing prose projection](../src/prose.rs#L38) · [Existing TOC patch](../src/toc.rs#L102)
2. **Verify the first publishing profile.** Pin the modern Asciidoctor Ruby HTML5 version and options as the reference for the visual preview, alongside the Rust versions in `Cargo.lock`. Exercise Asciidoctor PDF with the same input and the actual theme settings because the documentation project uses that pipeline. Run fixture comparisons for semantics such as anchor targets, table structure and included content. A project fixture should include nested and shared partials, assets and conditional variants. Edit from the composed preview, assert the owning file changed, and undo the operation atomically. Expand to additional profiles with their own version pins and fixtures. [Current parser entry point](../src/render.rs#L117) · [Single-file Open and Save](../src/app.rs#L6274)
3. **Close visual workflow gaps by feature family.** Give the writer controls for properties and structure as well as text entry. Prioritize operations that are common or expose source loss, then add controls for complex tables, footnotes, document settings, cross-references, attributes, and project content. Treat any task requiring Source mode as an open authoring gap for its profile. A profile is ready for the writer when all required actions pass with Source mode unused, the saved files publish with the selected toolchain, and a writer completes representative tasks in the editor.

### Block deletion

Choose the object to remove on the canvas. A section action addresses
the heading and its descendants. Within a container, the selected block
and the container have distinct actions. For an incoming local link, the
writer can choose a surviving destination or cancel the operation. The
removal and redirection share one Undo step.

The [block editor](../src/block_edit.rs) identifies the source range,
includes owned metadata and applicable continuation markers, and reparses
the candidate. The [table editor](../src/table_structure.rs) checks the
surviving rows, cells and nested blocks. Unclear ownership, a changed
neighboring structure or a link that cannot be redirected prevents the
operation. The [line ending layout](../src/line_ends.rs) restores the
document's physical line endings and byte order mark on save. The browser
checks compare the resulting bytes, including surrounding comments, blank
separators and an unterminated final line.
