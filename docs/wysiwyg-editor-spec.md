# Desktop WYSIWYG AsciiDoc editor specification

**Status** Draft for desktop authoring and preview. The [Paligo workflow comparison](paligo-workflows.md) separates existing controls, proposed editor features and later CCMS decisions.

## Product promise

A technical writer starts with a blank page, chooses the appropriate template, and creates a correctly structured AsciiDoc document using a keyboard and mouse. The writer can add, edit, move, and remove content directly, save and reopen the document, and verify its pagination and appearance in a read-only preview. Every required task works with Source mode hidden.

This phase covers the desktop editor and preview, including how existing local files appear in a manual. The writer changes content and layout in the editor and checks the result in the formatted preview. Files remain AsciiDoc. Touch is out of scope. A managed library of shared topics and components, versioning, permissions and release workflows belong to the later CCMS phase.

## Start a document and choose a template

1. **New document** opens a blank editing surface with a caret and visual controls to enter the title, select a template, and start writing. The app can also offer **New from template** when a template provides an optional starter structure. Sample text that is only a placeholder stays out of the saved document.
2. The template chooser shows available document types and a representative preview. Selecting a template applies its document defaults and corresponding preview theme. The writer can see which template is active and change it through document settings. Applying a different template preserves the authored text and structure. If a target template cannot represent a current setting, the writer can review that difference before applying it. [Word template chooser](https://support.microsoft.com/en-us/accessibility/word/use-a-screen-reader-to-work-with-templates-in-word)
3. The writer enters document properties such as title and author through fields and applies structural styles such as heading levels through editor controls. On save, these produce the AsciiDoc syntax and template settings expected by the selected format. The blank document and populated document both save and reopen as valid AsciiDoc.

A **template** supplies the defaults for a document type and the style used to preview it. A **preview theme** supplies the rendered typography, page size, margins, cover, running content, and other layout settings. They can come from the same package or be configured together. The writer chooses the template by name.

## Desktop interaction contract

- **Act on the selected object.** Hovering a link or block reveals its local actions. Keyboard focus exposes the same actions. A pencil opens the property form populated for that object. A trash action identifies what it will remove. A toolbar or outline provides a second route for common commands. [CKEditor link controls](https://ckeditor.com/docs/ckeditor5/latest/features/link.html) · [CKEditor block toolbar](https://ckeditor.com/docs/ckeditor5/latest/getting-started/setup/toolbar.html#block-toolbar)
- **Keep the page steady.** Place local controls in an editor overlay or gutter anchored to the object. Opening them leaves text wrapping and page geometry unchanged at the same viewport and zoom. The pointer can move into the actions without dismissing them. Keyboard focus is visible, Escape dismisses the controls, and icon buttons have accessible names such as **Edit link** and **Delete list item**. [WCAG content on hover or focus](https://www.w3.org/WAI/WCAG22/Understanding/content-on-hover-or-focus.html)
- **Keep navigation and editing deliberate.** A link's property action edits the selected link. Its **Open link** action follows the destination. Links in the read-only preview follow their rendered destinations. A property form returns focus to the object when saved or cancelled. Unlinking preserves the label text.
- **Make structural edits predictable.** Insert and remove actions name their target and position. The caret moves into a new item after insertion. After removal it moves to the next surviving item, the previous item, or the container when it is empty. Undo restores the object, its position, and its prior selection when available. Moving content supports keyboard actions as well as dragging. [WordPress block insertion](https://wordpress.org/documentation/article/adding-a-new-block/) · [Word heading navigation and reordering](https://support.microsoft.com/en-us/word/use-the-navigation-pane-in-word)

## Writer stories and acceptance criteria

| Writer story | Acceptance criteria |
| --- | --- |
| **Write and revise text.** | Type, select, replace, split, and join paragraphs. Find and replace in the document or a selection. Preserve existing line breaks and formatting. Apply or remove inline styles with the toolbar and keyboard. Copy, cut and paste supported rich text, including a list pasted from a word processor. Provide plain-text paste. Undo and redo typing and formatting with predictable grouping. |
| **Insert a bullet between existing bullets.** | At the end of the preceding item, Enter inserts a same-level item and places the caret in it, leaving the following item in place. Enter in mid-item splits the text at the caret. **Insert before** and **Insert after** are available from the item. Shift+Enter creates a line break within it. Enter on an empty item exits the list or one nested level, as appropriate. Existing child items stay attached to their parent. [Word list editing with a keyboard](https://support.microsoft.com/en-us/accessibility/word/use-a-screen-reader-to-create-bulleted-or-numbered-lists-with-word) |
| **Organize and remove list items.** | Indent, outdent, reorder, change list type, toggle a task, and delete an item. Show the scope when an item owns nested items or a continued block. Preserve neighboring items, numbering and list boundaries. Removing the last item leaves an editable location. |
| **Build and reorganize a section.** | Create a heading, insert a section before or after a selected section, change its level, and move it with its descendants through the outline or local commands. Headings, children and anchors move together. The generated contents reflects the new order. |
| **Delete a section, paragraph, or block.** | Use a contextual trash action or **Delete** menu item labeled for the selected object. Deleting a paragraph in a quote preserves the other paragraphs and quote wrapper. **Delete section** shows that it includes its descendants. When a same-document link points to a removed anchor, expose the impact and offer cancellation or a repair action. Undo restores the complete operation. |
| **Edit a particular link.** | Hover or focus the link and open the prefilled form using its pencil or keyboard action. Change label and destination independently, choose a local anchor by heading, test the destination, or unlink. Two links with the same label remain distinct targets. Saving preserves unrelated link options and nearby formatting. |
| **Configure the table of contents.** | Use visual controls to show or remove the contents and set its depth, position, and title where the template supports these. Hiding or resetting only the title preserves the entries. A contents-row pencil opens the corresponding section's title and anchor properties. Removing the contents leaves the sections intact. [AsciiDoc automatic table of contents](https://docs.asciidoctor.org/asciidoc/latest/toc/) |
| **Work with tables, media, and technical blocks.** | Insert and remove rows and columns around the current cell, navigate cells by keyboard, and edit headers, captions and supported span properties. Moving to a different cell closes the current typing group. Undo can reverse each cell edit and then the action that inserted the row. Insert and replace images from a file picker, and edit their size, caption and alt text. Create and change admonitions, quotes, code listings, callouts, and other supported block properties through local controls or the insert menu. |
| **Control page breaks and verify layout.** | Insert a page break at a selected location through the editor, and remove or move it through visual controls. The preview places the following content on the expected page. Add or remove text near a page boundary and check that automatic pagination updates. Review the template's paper size, margins, page numbers, running headers and footers, and placement of text and images. [Google Docs page break controls](https://support.google.com/docs/answer/11526892?hl=en-en) |
| **Save and reopen a document.** | Save the local AsciiDoc document, see whether it has unsaved changes, and reopen it with headings, lists, metadata, assets and template settings intact. A failed save or render can be retried while keeping the draft. |

## Variables and publication context

These are proposed requirements. The [reference exercise](paligo-workflows.md#reference-exercise) distinguishes the working manual view from the missing topic view.

### Choose what to preview

**Preview as** shows the manual and the section in which the current topic appears. If opened from a manual, start with that exact placement. If opened independently, offer **Standalone** and known uses in the connected project. If the editor cannot discover the parent, offer **Choose manual…**. A file opened without its project must remain usable. Never guess a parent from a filename or product name.

1. List repeated uses separately, with the path through the headings. If two paths have the same labels, distinguish their positions. A filtered or inaccessible use explains what is missing.
2. Resolve values, images, nested topics, links and conditions at the selected point in the assembly. Show the current choice outside the page. Return to the same editing position after switching. Keep unsaved work, document history and saved bytes unchanged.
3. Allow temporary product values and audience filters to be changed independently. Label overrides, prevent accidental changes to locked values, and restore the manual's settings on reset. Changing the print layout preserves the selected product and audience.

### Work with a field

| Writer action | Expected result with Source hidden |
| --- | --- |
| **Insert → Variable** | Search names, labels and values available here. Show a sample value and where it comes from. Insert a reference at the caret or wrap the selected replacement in its original styling. For a new field, ask for a human-readable name, value and owning document. |
| Hover or focus a resolved value | The page shows the actual wording. A pencil or Alt+Enter opens **Properties** with its label, current value, origin, scope and uses. Show a variable name on demand. These cues never change wrapping or appear in the proof. |
| **Change reference** | Choose a different field for this occurrence. **Remove reference** removes this use. **Convert to text** deliberately freezes the displayed value after explaining the loss of future updates. Other uses survive all three actions. |
| **Edit value** | Identify the declaration that supplies the value and show affected uses before applying it. Changing a manual's product updates each use governed by that declaration. A later local override stays intact. If the owner is read-only, computed or ambiguous, explain why and offer navigation to the owner where available. |
| **Find uses** | Show which publication or files were checked. Distinguish references in the text from repeated placements of the same reference. Jump to a result, then return to the edit. Report incomplete searches clearly. |
| Resolve a missing value | Expose a labeled placeholder with **Choose manual**, **Choose variable** or **Define value** as appropriate. Distinguish an empty defined flag, an explicit unset, an unknown name and a missing project. Literal braces, escaped examples and spans with substitutions disabled stay literal. |

Test ordinary and bold prose, a heading, a list, a table cell and an image using a variable path. Include two different variables with the same displayed value. Typing beside one must preserve both references. Escape cancels a pending change. Each applied edit is independently undoable. Saving and reopening preserves the reference, declaration scope and untouched files. Opening a topic must never copy the parent manual's values into that topic.

### Check the selected manual

**Review → Check document** lists active unresolved fields, unavailable required files and images, and broken or ambiguous links. Each result names the affected location, explains its effect and leads to a visual remedy. Explain intentionally excluded or optional content separately. Recheck after a repair and after changing the preview selection. Keep the draft saveable during repair.

The read-only PDF proof uses the chosen manual, active values, conditions, theme and draft content. A change to any input invalidates the previous proof. A late render must never replace a newer selection. If unsaved included edits cannot be rendered, label the proof as out of date, name the affected files and offer an explicit save and refresh. Never save a topic as a side effect of preview.

## Read-only preview

Render the current saved or unsaved document using its selected template and the configured renderer that defines its output. Show the template name, page count, and page navigation and zoom controls. Show when preview is rendering, current, stale after an edit or theme change, or failed with a useful diagnostic. Return to the editing position so the writer can adjust content or a page break and check the new result. Authoring controls stay out of the rendered pages. [Word print preview](https://support.microsoft.com/en-us/office/printing-and-print-preview) · [Asciidoctor PDF themes](https://docs.asciidoctor.org/pdf-converter/latest/theme/apply-theme/)

For supported templates, verify the preview against the configured renderer for the same document. Compare page sizes and count, page breaks, fonts, headers and footers, content order, image and table placement, and rendered link targets. Correct pagination means the renderer and preview agree after an explicit page break, after automatic reflow, and after undoing the edit. The preview stays read-only even when its renderer produces a PDF.

## Source contract

- Apply each visual edit to the intended source range. Preserve the bytes of untouched spans, including comments, delimiters, indentation, line endings and unfamiliar constructs. Saving an opened file without edits preserves its bytes.
- Reparse candidate structural changes to verify that surviving sections, lists and links still have the intended meaning. Treat each structural command and its necessary source updates as one undoable action.
- A construct that survives saving but cannot be created or edited visually remains an authoring gap for its supported format. Track that distinction in the [compatibility audit](asciidoc-compatibility.md).

The browser regression suite exercises insertion between list items when the preceding item has a nested child. It checks both Enter and the contextual command, including the saved AsciiDoc. In an enabled local project, a writer can open and save an included file in its own Rich text tab. The assembled canvas shows local includes in context. With project-file editing enabled, verified paragraph, heading, list item and table cell text can be revised directly, and repeated instances reflect the same source edit. The editor sends a save to the owning file. [Undo and Redo follow edits across files in the assembled draft](../tests/compatibility/project-content.mjs). Separate tabs keep independent histories. [AsciiDoc include behavior](https://docs.asciidoctor.org/asciidoc/latest/directives/include/)

## Release gate

A writer completes this journey in a fresh desktop session with the mouse and keyboard and with Source mode hidden. Engineering prepares the installed templates and baseline renderer used by the test.

1. Start from **New document** and a blank page. Choose a real template and enter a title and author through the editor. Create a multi-page document containing sections, paragraphs, a list, an image, a table, a contents block and a link.
2. Insert a bullet between existing ones both with Enter and through the contextual action. Repeat when the preceding bullet has a nested child. Edit a particular link through its local pencil. Move a section, delete it through its contextual action, then undo and redo. Verify the caret, outline, contents, anchors and neighboring source after each operation.
3. Preview the unsaved draft. Validate the selected template's layout and page numbering. Insert a page break before a section and verify where it starts. Then add content near a different page boundary to exercise automatic reflow. Undo the changes and verify that the preview returns to the previous pagination. Compare with the configured renderer's output for the same draft.
4. Save as AsciiDoc and reopen the file. Verify that its structure, content, assets, template settings and pagination persist. Repeat the workflow with a second template or a different page size to confirm that the result follows the selected configuration.
5. For publication-aware editing, start from the [shared topic exercise](paligo-workflows.md#reference-exercise). Switch between three placements, change one manual's value, repair a missing field and check the effect in both manuals. Verify that the topic retains its references and the second manual is unchanged.

## Implementation order

Use the [formatting coverage inventory](asciidoc-formatting-coverage.md) to track writer actions across the whole language. Count a story as complete when a writer can create it, edit it, undo the edit, and reopen the saved AsciiDoc with Source hidden. When a feature is output-specific, verify it in the configured converter as well.

1. Cover common desktop authoring across document settings, typography, block insertion, media properties, table structure, list organization, and section movement. Reuse the current browser form, canvas, and undo entry points.
2. Extend the same source-preserving operations to technical blocks, advanced table and list variants, inline semantic elements, references, and layout controls. Use the parser's verified source ranges for structural changes and the existing publishing renderer for output checks.
3. Verify equivalent spellings and combinations against the audited producer profiles. Make feature support visible in the matrix and track each missing authoring or publishing check until it passes.
