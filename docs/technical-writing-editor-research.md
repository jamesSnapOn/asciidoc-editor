# Organizing tools for desktop technical writing

The writer needs to find a command, predict what it will change and return to the
same place in the document. The [desktop editor specification](wysiwyg-editor-spec.md)
sets the requirements. The [review guide](#technical-writer-review) tests whether
the organization works for a writer.

## What other editors do

| Editor | How the writer finds a tool | Design implication |
| --- | --- | --- |
| Oxygen XML Author | The outline tracks edits and lets the writer jump to a node. Attributes for the current element have a separate view and an in-place editor. [Outline view](https://www.oxygenxml.com/doc/versions/28.1/ug-author/topics/outliner-view-2.html) · [Editor perspective](https://www.oxygenxml.com/doc/versions/28.1/ug-author/topics/editor-perspective.html) | Keep navigation separate from properties. Show the selected object’s name above its controls, especially inside nested content. |
| MadCap Flare | Home groups frequently used formatting and lists. Table groups operations by cell, row, column and whole table, with a separate properties dialog. [Home ribbon](https://help.madcapsoftware.com/flare2026/Content/Flare/Interface-Files/Ribbons-Toolbars-Menus/Ribbons/Home-Ribbon.htm) · [Table ribbon](https://help.madcapsoftware.com/flare2026/Content/Flare/Interface-Files/Ribbons-Toolbars-Menus/Ribbons/Table-Ribbon.htm) | Keep routine writing tools within reach. Use explicit commands such as **Delete row** and **Delete table**. A generic trash icon can obscure the scope. |
| Adobe FrameMaker | Application menus, the document window, dockable designers and a status bar each have a distinct job. A structured document can show the current element’s ancestry in the status bar. [FrameMaker workspaces](https://helpx.adobe.com/framemaker/help/fm-workspaces.html) | Give document commands and selection tools predictable locations. Keep status feedback visible without adding a control row for each selection. |
| Microsoft Word | Word for Windows lets writers navigate and reorganize headings in a separate pane. A selected picture offers both sizing handles and precise measurements. [Navigation pane](https://support.microsoft.com/en-us/word/use-the-navigation-pane-in-word) · [Picture sizing](https://support.microsoft.com/en-us/word/change-the-size-of-a-picture-shape-text-box-or-wordart-in-word) | Treat the outline as a working aid independent of the printed contents. Pair quick visual changes with precise values in the same object’s properties. |

For additional layout comparisons, see [Plane](https://mobbin.com/screens/a9bf6376-1b3b-4efe-99f2-c9deb2db1462),
[Qatalog](https://mobbin.com/screens/93229b6d-9c26-49c4-a8de-9414de04c436)
and [Hashnode](https://mobbin.com/screens/a8be3897-d626-4394-b735-e5fded119dbf) on Mobbin.

## Where to find commands

| Writer’s task | Location |
| --- | --- |
| Manage the file and proof the result | Top row with **New document**, **Open**, **Save .adoc** and **PDF preview**. |
| Write and format | Second row with **Undo**, **Redo**, the current paragraph style, text styles, lists, links, tables and images. |
| Add structure or special content | **Insert** includes **Add section**, **Insert block…**, **Insert inline element…** and **Page break**. |
| Set publication options or review a draft | **Document** holds **Document settings** and **PDF publishing layout…**. **Review** holds comments and conditions. |
| Navigate or edit an object | The right panel has **Outline** for the headings and blocks of the document and **Properties** for the selection below it. Drag the borders to resize them. **Toggle side panel** hides or shows both. |

## Technical writer review

Save any existing work. Use a disposable draft with a working publishing
profile and template. Stay in **Rich text** with **Source** hidden. Start at
1100 × 640 and repeat any awkward steps in a wider window. Give the writer the
[task sheet](technical-writer-review.md) and keep the observations below for yourself.
Accept any route that produces the intended result.

| Ask the writer | Observe without coaching |
| --- | --- |
| Make a two-section guide from a template. Include a table of contents and rename a section. | They find **Template** in **New document** and **New section** in **Outline** or **Add section**. The outline and contents reflect the rename. |
| Write two bullets, add one between them, then undo and redo. | **Insert item after** or Enter preserves both neighbors and the list level. |
| Add a link and picture. Change the destination. Try a different picture width and cancel. | The pencil opens the chosen link with its values filled in. Escape closes **Edit image** with the picture unchanged. |
| Insert a row above a populated table row. Leave a review comment. | They distinguish cell, row and table actions in **Properties**, preserve existing cells and find **Review comments…**. |
| Start the second section on a fresh page. Check the layout, return to writing and reopen a saved copy. | They place **Page break** after the preceding block, verify pagination and template in **PDF preview**, use **Back to editor** and recover the same content. |

Repeat one task by keyboard. Check **Alt+F10** from the writing area, arrow
keys in a menu and Escape to dismiss it. Record the first command attempted,
misleading labels, unexpected changes, lost focus and any help required.
