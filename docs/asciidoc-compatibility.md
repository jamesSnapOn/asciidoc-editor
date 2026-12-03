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

The current canvas uses the editor's HTML5 renderer. The documentation project uses Asciidoctor PDF themes. For a faithful PDF preview, render the current revision with the same converter version, theme, fonts, assets, includes and project root as the publication workflow. Verify the resulting pages for layout, page numbers, running headers and footers, and TOC entries. [Applying an Asciidoctor PDF theme](https://docs.asciidoctor.org/pdf-converter/latest/theme/apply-theme/)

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

The [starter fixtures](../tests/compatibility/cases.json) are standalone examples that use synthetic content. The [runner](../tests/compatibility/run.mjs) opens each fixture in a fresh browser session, checks its rendered target, downloads the untouched source, and tries a targeted visual edit. It compares the downloaded bytes with the expected file and checks that the edited target renders again after reopening. Separate toolbar cases exercise commands with undo and redo. All actions run in Rich text mode.

Run the audit from the editor repository with the local Trunk server running, Node.js, and Chrome installed. If Playwright is installed in the workspace, run `node tests/compatibility/run.mjs`. For an isolated installation, use the commands below. Playwright also supports selecting an installed Chromium-based browser with `BROWSER_CHANNEL`. [Playwright browser requirements](https://playwright.dev/docs/browsers)

```bash
npm install --prefix target/compatibility-tools playwright
PLAYWRIGHT_MODULE="$PWD/target/compatibility-tools/node_modules/playwright/index.mjs" \
  node tests/compatibility/run.mjs http://127.0.0.1:8080/
```

The default run reports the baseline. Add `--strict` to exit with a nonzero status when any measured check fails. Processor parity, full publishing builds, and complete visual authoring are follow-on measurements. The browser audit uses the Rust-backed preview and compares exact saves against hand-authored expectations.

### Measured baseline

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
fixtures with repeated `--case=<id>` options. In this follow-up run, 24 of 35
targeted edits saved exactly and rendered after reopening. The edited local
links also navigated within the preview, and all nine creation workflows
passed through undo and redo. The original source-ownership and compound quote
failures remain open.

## Coverage matrix to build

For every construct and profile, track preview, open/save identity, visual creation, editing content and properties, applicable structural operations, undo/redo, and reopening the saved files. Use `pass`, `fail`, or `untested` for each applicable action. Fixture cases should include ordinary syntax, equivalent spellings, combinations with adjacent constructs, and malformed or incomplete input during editing. Preservation by itself supplies evidence for the preservation column.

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
2. **Verify the first publishing profile.** Pin the modern Asciidoctor Ruby HTML5 version and options as the reference for the visual preview, alongside the Rust versions in `Cargo.lock`. Exercise Asciidoctor PDF with the same input and the actual theme settings because the documentation project uses that pipeline. Run fixture comparisons for semantics such as anchor targets, table structure and included content. A project fixture should include nested and shared partials, assets and conditional variants. Edit from the composed preview, assert the owning file changed, and undo the operation atomically. Expand to additional profiles with their own version pins and fixtures. [Current parser entry point](../src/render.rs#L117) · [Single-file Open and Save](../src/app.rs#L1036)
3. **Close visual workflow gaps by feature family.** Give the writer controls for properties and structure as well as text entry. Prioritize operations that are common or expose source loss, then add controls for complex tables, footnotes, document settings, cross-references, attributes, and project content. Treat any task requiring Source mode as an open authoring gap for its profile. A profile is ready for the writer when all required actions pass with Source mode unused, the saved files publish with the selected toolchain, and a writer completes representative tasks in the editor.

### Block deletion

The current image and table delete commands rebuild the document with LF line endings and keep both surrounding blank lines. A general **Delete block** action should identify the exact target in its label, such as **Delete paragraph** inside a quote or **Delete quote** for the whole enclosure. Verify a current parser-derived span against the owning file before removing it. Include metadata and fences that belong to the selected block. Preserve neighboring comments, directives, blank lines that separate other blocks, and their original bytes. [Current removal helper](../src/source.rs#L382)

Reparse the candidate before applying the edit. Adjacent lists can merge after removal, and a standalone list continuation marker can become detached. Sections need a distinct subtree operation because removing a heading can reparent its content. Verify that surviving siblings keep their structure and anchors, then apply one undoable change and move focus to a surviving block. Start with fixtures for a titled block amid CRLF and comments, a paragraph in a compound quote, a continued list item, and the final block in a file without a trailing newline.
