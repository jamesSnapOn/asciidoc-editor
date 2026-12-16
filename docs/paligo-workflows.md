# Desktop authoring benchmark

**Decision for review.** Use Paligo as the primary workflow benchmark. Start with one question a technical writer should always be able to answer. **Which manual am I looking at, and what else will change if I edit this?**

A writer can already see different values in two assembled manuals. Opening the shared topic on its own loses that context. The first proposed change is **Preview as** for a specific use of a topic, followed by a variable picker and a way to inspect the effect of an edit. These are proposed controls. See the [editor specification](wysiwyg-editor-spec.md#variables-and-publication-context) for acceptance criteria.

## How to read the comparison

The middle column describes the current editor. The last column is a product requirement. **Next** covers variables and trustworthy proofs. **Editor** covers the remaining desktop authoring work. **CCMS** records a later decision about managing content across people and publications. The [formatting inventory](asciidoc-formatting-coverage.md) still tracks individual AsciiDoc operations.

## Write and assemble

| Workflow in Paligo | Current AsciiDoc editor | Requirement |
| --- | --- | --- |
| [Start from a publication template](https://docs.paligo.net/en/create-a-new-publication-based-on-a-template.html) with a predefined structure. | **New document** offers document types and publishing themes. | **Editor** — Preview the proposed sections before creating an independent draft. Choosing a different print layout must preserve authored sections. |
| [Find valid elements at the cursor](https://docs.paligo.net/en/add-elements.html) by searching a context menu. | **Insert** groups commands. **Properties** changes with the selection. | **Editor** — Search by writer terms such as “warning” and “step”. Show valid insertion points inside a list or table and explain an unavailable action. |
| [Use the same topic twice](https://docs.paligo.net/en/reuse-multiple-times-in-the-same-publication.html) and distinguish the two placements when linking. | The assembled outline includes headings from files. The project link picker lists available destinations. | **Next** — Identify each use by publication and section path. Show both locations when an address is ambiguous. Verify the destination after reordering and in the PDF. |
| [Share a paragraph or insert a copy](https://docs.paligo.net/en/insert-reusable-text-fragment.html). | File includes and tagged excerpts preserve their connection to the owner. Paste can create independent text. | **Editor** — Explain the difference between removing an inclusion, editing the original and copying its text. **CCMS** — Manage a searchable library of shared components and their permissions. |
| [Inspect usage](https://docs.paligo.net/en/find-where-text-fragments-are-reused.html) before [editing shared wording](https://docs.paligo.net/en/reuse-text-fragments.html). | In an editable project, mapped changes appear at repeated uses. A standalone file has no reverse lookup. | **Next** — Show affected locations and the file that would be saved. Distinguish “two uses in this manual” from “other manuals unknown”. **CCMS** — Track every managed consumer. |

## Adapt a guide to a product

| Workflow in Paligo | Current AsciiDoc editor | Requirement |
| --- | --- | --- |
| [Organize variable sets](https://docs.paligo.net/en/variable-sets.html) by variable and variant. Paligo distinguishes [text, image and translatable values](https://docs.paligo.net/en/types-of-variables.html). | **Document attributes** edits individual declarations. The manual can supply values to an included topic. | **Next** — Show effective values together with their origins. Start with text and image references. Treat translated content, rich fragments and shared set administration as separate requirements. |
| [Find and insert a variable](https://docs.paligo.net/en/insert-a-variable.html). | **Insert inline element** requires the author to know the attribute name. | **Next** — Search by label, value or original name. Insert a live reference. Reopen it from the canvas and distinguish changing one reference from editing the value at its origin. |
| [Preview a particular variant](https://docs.paligo.net/en/preview-variables.html) and [save combinations of variables and filters](https://docs.paligo.net/en/create-a-favorite-profile--preview-tab-.html). | Each configured manual supplies its context. **Preview variant** offers only attributes used in conditions. | **Next** — Choose the manual and placement from the topic. **Editor** — Recall named preview settings, show overrides and reset to publication defaults without changing a file. |
| [Filter content by market](https://docs.paligo.net/en/filter-attributes-and-filter-values.html). | The condition editor and temporary overrides already support alternative branches in the canvas and PDF. | **Editor** — Explain why content is hidden. Test two audiences with the same product and two products with the same audience. Preserve edits to inactive branches. |

## Check and deliver

| Workflow in Paligo | Current AsciiDoc editor | Requirement |
| --- | --- | --- |
| [Validate structure](https://docs.paligo.net/en/validation.html) and inspect errors at their locations. | Publishing warnings offer repairs for some missing images and references. Unresolved fields can remain visible as text. | **Next** — **Review → Check document** should locate unresolved fields, assets, includes and link targets in the chosen manual, explain the consequence and offer a visual repair. Recheck after changes. |
| [Choose a preview layout](https://docs.paligo.net/en/set-preview-layouts.html) and [select values for publishing](https://docs.paligo.net/en/choose-variable-sets-for-publishing.html). | The configured Asciidoctor PDF service renders a root draft with a theme and condition overrides. Unsaved edits in included files need separate handling. | **Next** — Identify the manual, active choices and draft state on the proof. Detect an outdated proof before a writer relies on its page numbers. **Editor** — Check explicit breaks, links, figures and pagination after a layout change. |
| [Discuss feedback and record its outcome](https://docs.paligo.net/en/respond-to-feedback-comments.html). | **Review** manages hidden AsciiDoc comments. | **Editor** — Keep local notes navigable and out of the proof. **CCMS** — Define participants, replies, assignments, decisions and approval history. |
| [Release a snapshot](https://docs.paligo.net/en/release-process.html) and protect it while work continues. | Local files have save, reopen, undo and conflict checks. | **CCMS** — Specify revisions, release snapshots, translations, access, reuse across versions and distribution separately. |

## Why the placement matters

A field can have different values in two sections of the same manual. The [OASIS DITA standard on key scopes](https://docs.oasis-open.org/dita/dita/v1.3/errata01/os/complete/part1-base/dita-v1.3-errata01-os-part1-base-complete.pdf#page=73) describes a comparable reuse problem. [Oxygen Web Author](https://www.oxygenxml.com/doc/versions/28.1.0/ug-webauthor/topics/WA-dita-topic-doc-type.html) lets writers choose a map and filtering context. [MadCap Flare](https://help.madcapsoftware.com/flare2026/Content/Flare/Interface-Files/Window-Panes/Preview-Window-Pane.htm) lets them change the target and try conditions in preview.

Our file contract stays AsciiDoc. Resolve each use with its enclosing [includes](https://docs.asciidoctor.org/asciidoc/latest/directives/include/), the declarations active at that point, the configured [attribute precedence](https://docs.asciidoctor.org/asciidoc/latest/attributes/assignment-precedence/) and the processor’s [missing-value policy](https://docs.asciidoctor.org/asciidoc/latest/attributes/unresolved-references/). A theme governs appearance. A filter governs inclusion. A variable supplies a value. One AsciiDoc attribute can serve more than one of those purposes. Keep its original spelling and ownership.

## Reference exercise

One [identification topic](../tests/fixtures/publication-context/topics/identification.adoc) appears three times. No customer files or custom theme are needed.

| Publication and location | Product | Station | Guide number | Carrying case sentence |
| --- | --- | --- | --- | --- |
| [Studio](../tests/fixtures/publication-context/studio.adoc) → Front desk | Atlas | Reception | ST-10 | Hidden |
| Studio → Print room | Atlas | Production | ST-10 | Hidden |
| [Travel](../tests/fixtures/publication-context/travel.adoc) → Field kit | Nova | Mobile | TR-20 | Visible |

**Verified starting from each manual.** The [browser workflow](../tests/compatibility/publication-context-workflows.mjs) edits the product, checks the rich text and downloaded draft, uses Undo and Redo, proofs the unsaved value in the PDF, then saves and reopens the project. It checks the other manual and topic byte for byte. It runs with Source hidden on a temporary copy. With the [browser and publishing tools](asciidoc-compatibility.md#checking-the-writer-matrix) configured, run `node tests/compatibility/project-profiles.mjs publication-context`.

**Next review starting from the topic.** Ask a writer to show all three uses, explain the different station names, change only the product for Studio and prove the Travel guide still says Nova. Have them try a different value and cancel. Record whether they can name the affected files before saving. This exercise stays open until a writer can complete it without knowing the attribute names or opening Source.
