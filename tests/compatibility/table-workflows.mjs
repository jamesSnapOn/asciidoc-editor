import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {extractPdfText} from "./pdf-text.mjs";

export function tableWorkflows({ open, save, assertSaved, documentBytes, preview, selectText, pdfPreview, pdfLinkReport }) {
    return [
        { id: "move-merged-table-columns", run: moveMergedColumns },
        { id: "duplicate-a-closed-spanned-column-group", run: duplicateSpannedColumns },
        { id: "duplicate-a-column-with-anchors-and-incoming-links", run: duplicateAnchoredColumn },
        { id: "duplicate-bookmarked-data-rows-columns-and-connected-records", run: duplicateAnchoredData },
        { id: "duplicate-independent-columns-in-native-tables", run: duplicateIndependentColumns },
        { id: "duplicate-connected-rows-in-nested-data-tables", run: duplicateConnectedDataRows },
        { id: "edit-and-move-rows-with-quoted-compound-fields", run: editAndMoveMixedRows },
        { id: "delete-spanned-table-column", run: deleteSpannedColumn },
        { id: "make-repeated-table-cells-independent", run: makeRepeatedTableCellsIndependent },
        { id: "protect-unplaced-repeated-table-cells", run: protectUnplacedRepeatedTableCells },
        { id: "duplicate-an-owned-table-row", run: duplicateOwnedTableRows },
        { id: "duplicate-a-closed-rowspan-group", run: duplicateClosedRowspanGroup },
        { id: "duplicate-a-packed-rowspan-group", run: duplicatePackedRowspanGroup },
        { id: "duplicate-a-psv-row-sharing-a-physical-line", run: duplicatePackedPsvRows },
        { id: "duplicate-a-psv-row-with-no-source-gap", run: (page) => duplicatePackedPsvRows(page, true) },
        { id: "protect-table-row-duplicates-with-shared-spans-or-anchors", run: protectTableRowDuplicates },
        { id: "organize-merged-table-rows", run: organizeMergedRows },
        { id: "select-and-merge-a-table-rectangle", run: selectAndMergeTableRectangle },
        { id: "clear-selected-table-cells", run: clearSelectedTableCells },
        { id: "copy-cut-and-paste-a-table-rectangle", run: copyCutPasteTableRectangle },
        { id: "paste-plain-spreadsheet-data-into-a-table-range", run: pastePlainSpreadsheetRange },
        { id: "paste-into-native-delimited-table-ranges", run: pasteIntoNativeDataRanges },
        { id: "paste-into-a-native-quoted-multiline-csv-range", run: pasteIntoNativeMultilineCsvRange },
        { id: "move-packed-vertical-span-groups", run: movePackedVerticalSpanGroups },
        { id: "move-vertical-span-groups-sharing-source-line", run: (page) => movePackedVerticalSpanGroups(page, true) },
        { id: "protect-ambiguous-shared-line-row-group", run: protectAmbiguousSharedLineRowGroup },
        { id: "insert-and-delete-spanned-table-rows", run: editSpannedRows },
        { id: "tab-to-new-row-after-merged-cell", run: tabToRowAfterMerge },
        { id: "leave-final-compound-table-cell", run: leaveFinalCompoundCell },
        { id: "edit-compound-asciidoc-table-cell", run: editCompoundCell },
        { id: "author-blocks-inside-table-cell", run: authorBlocksInCell },
        { id: "organize-blocks-inside-table-cell", run: organizeBlocksInCell },
        { id: "author-deeper-nested-table", run: authorDeeperNestedTable },
        { id: "edit-tab-prefixed-nested-psv", run: editTabPrefixedNestedTable },
        { id: "edit-native-delimited-nested-table", run: editNativeDelimitedNestedTable },
        { id: "edit-a-paragraph-inside-a-native-compound-cell", run: editNativeCompoundParagraph },
        { id: "edit-embedded-quotes-in-native-compound-cells", run: editQuotedNativeCompoundParagraph },
        { id: "guard-decoded-compound-cell-origin", run: guardDecodedNativeCompoundOrigin },
        { id: "edit-list-items-inside-native-compound-cells", run: editNativeCompoundListItems },
        { id: "edit-peers-after-compact-list-admonitions", run: editPeersAfterCompactAdmonition },
        { id: "split-list-items-inside-native-compound-cells", run: splitNativeCompoundListItems },
        { id: "organize-list-items-inside-native-compound-cells", run: organizeNativeCompoundListItems },
        { id: "edit-an-empty-native-compound-cell", run: editEmptyNativeCompoundCells },
        { id: "insert-blocks-in-native-compound-cells", run: insertBlocksInNativeCompoundCells },
        { id: "insert-admonitions-in-native-compound-cells", run: page => insertStructuredCellBlocks(page, true) },
        { id: "edit-compact-admonitions-in-native-compound-cells", run: editCompactCellAdmonitions },
        { id: "edit-titles-in-native-compound-cells", run: editNativeCellTitles },
        { id: "insert-containers-in-native-compound-cells", run: page => insertStructuredCellBlocks(page, false) },
        { id: "organize-blocks-in-native-compound-cells", run: organizeNativeCompoundBlocks },
        { id: "split-and-join-native-compound-cell-paragraphs", run: splitJoinNativeCompoundParagraphs },
        { id: "edit-padded-native-compound-paragraphs", run: editPaddedNativeCompoundParagraphs },
        { id: "append-keyboard-row-in-nested-table", run: appendKeyboardRowInNestedTable },
        { id: "convert-ragged-nested-data-table", run: convertRaggedNestedDataTable },
        { id: "preserve-incomplete-data-table-fields", run: preserveIncompleteDataTableFields },
        { id: "complete-native-data-table-final-row", run: completeNativeDataTableFinalRow },
        { id: "edit-native-cells-before-a-separate-incomplete-record", run: editNativeCellsBeforeIncompleteRecord },
        { id: "edit-native-cells-before-a-shared-incomplete-record", run: (page) => editNativeCellsBeforeIncompleteRecord(page, true) },
        { id: "range-edits-before-a-native-incomplete-record", run: rangeEditsBeforeIncompleteRecord },
        { id: "complete-final-row-after-reflowed-data-records", run: (page) => completeNativeDataTableFinalRow(page, {reflowed: true}) },
        { id: "complete-final-row-in-shared-data-record", run: (page) => completeNativeDataTableFinalRow(page, {reflowed: true, shared: true, formats: ["CSV", "TSV"]}) },
        { id: "complete-final-row-across-multiple-data-records", run: (page) => completeNativeDataTableFinalRow(page, {reflowed: true, shared: true, multiple: true, formats: ["CSV", "TSV"]}) },
        { id: "complete-final-row-with-a-multiline-quoted-record", run: (page) => completeNativeDataTableFinalRow(page, {reflowed: true, shared: true, multiple: true, quotedAcrossLines: true, formats: ["CSV", "TSV"]}) },
        { id: "complete-final-dsv-row-in-shared-and-split-records", run: async (page) => {
            const layout = {reflowed: true, shared: true, formats: ["DSV"]};
            await completeNativeDataTableFinalRow(page, layout);
            await completeNativeDataTableFinalRow(page, {...layout, multiple: true});
        } },
        { id: "edit-delimited-source-cells", run: editDelimitedCells },
        { id: "edit-multicharacter-delimited-cells", run: editMultiCharacterDelimitedCells },
        { id: "edit-native-tsv-with-terminal-tabs", run: editNativeTsvWithTerminalTabs },
        { id: "edit-quoted-multiline-data-cell", run: editQuotedMultilineCell },
        { id: "edit-a-padded-quoted-multiline-data-cell", run: editPaddedQuotedMultilineCell },
        { id: "edit-padded-hard-breaks-in-native-quoted-data-cells", run: (page) => editPaddedQuotedMultilineCell(page, true) },
        { id: "insert-hard-break-inside-quoted-csv", run: insertHardBreakInQuotedCsv },
        { id: "resume-typing-after-a-csv-hard-break", run: resumeTypingAfterQuotedCsvBreak },
        { id: "resume-typing-after-a-custom-tsv-hard-break", run: resumeTypingAfterCustomTsvBreak },
        { id: "insert-adjacent-hard-break-in-custom-tsv", run: insertAdjacentHardBreakInCustomTsv },
        { id: "resume-typing-after-a-native-dsv-hard-break", run: resumeTypingAfterNativeDsvBreak },
        { id: "resume-typing-after-a-default-dsv-hard-break", run: (page) => resumeTypingAfterNativeDsvBreak(page, ":", "+++<br>+++") },
        { id: "resume-typing-after-a-reflowed-dsv-hard-break", run: (page) => resumeTypingAfterNativeDsvBreak(page, "::", "pass:[<br>]", {reflowed: true}) },
        { id: "remove-native-dsv-hard-breaks", run: removeNativeDsvHardBreaks },
        { id: "edit-hard-break-in-dsv-field-with-escaped-separator", run: async (page) => {
            await resumeTypingAfterNativeDsvBreak(page, ":", "+++<br>+++", {escaped: true});
            await resumeTypingAfterNativeDsvBreak(page, "::", "pass:[<br>]", {escaped: true});
            await removeNativeDsvHardBreaks(page, true);
        } },
        { id: "edit-continued-dsv-escaped-field", run: editContinuedDsvEscapedField },
        { id: "edit-continued-dsv-field-with-padding", run: (page) => editContinuedDsvEscapedField(page, true) },
        { id: "edit-hard-break-inside-a-continued-dsv-field", run: editHardBreakInsideContinuedDsvField },
        { id: "protect-escaped-native-dsv-hard-break", run: protectEscapedNativeDsvHardBreak },
        { id: "render-continued-dsv-escaped-field", run: renderContinuedDsvEscapedField },
        { id: "render-native-tsv-with-terminal-tabs", run: renderNativeTsvWithTerminalTabs },
        { id: "render-authored-break-in-filtered-data-cell", run: renderAuthoredBreakInFilteredDataCell },
        { id: "remove-hard-breaks-inside-quoted-data-cells", run: removeHardBreaksInQuotedDataCells },
        { id: "edit-hard-break-in-reflowed-delimited-table", run: editHardBreakInReflowedDelimitedTable },
        { id: "add-rows-in-native-delimited-tables", run: addRowsInNativeDataTables },
        { id: "insert-rows-at-ragged-data-record-boundaries", run: insertRowsInRaggedDataTable },
        { id: "insert-row-inside-shared-data-record", run: insertRowInsideSharedDataRecord },
        { id: "insert-row-inside-shared-tsv-and-dsv-records", run: insertRowInsideSharedTsvAndDsvRecords },
        { id: "protect-shared-data-record-escapes", run: protectSharedDataRecordEscapes },
        { id: "move-native-reflowed-row-groups", run: moveNativeReflowedRowGroups },
        { id: "delete-native-reflowed-row-group", run: (page) => moveNativeReflowedRowGroups(page, true) },
        { id: "delete-selected-logical-row-in-a-shared-data-record", run: deleteSelectedLogicalDataRow },
        { id: "preserve-incoming-references-when-deleting-table-rows-and-columns", run: preserveIncomingTableReferences },
        { id: "move-selected-logical-row-in-a-shared-data-record", run: moveSelectedLogicalDataRow },
        { id: "protect-reflowed-table-header-footer-records", run: protectReflowedHeaderAndFooterRecords },
        { id: "preserve-dsv-terminal-escape-when-adding-rows", run: preserveDsvTerminalEscape },
        { id: "delete-rows-in-native-delimited-tables", run: deleteRowsInNativeDataTables },
        { id: "keep-native-data-headers-when-deleting-rows", run: keepDataHeadersWhenDeletingRows },
        { id: "move-rows-in-native-delimited-tables", run: moveRowsInNativeDataTables },
        { id: "preserve-native-data-boundaries-when-moving-rows", run: preserveDataBoundariesWhenMovingRows },
        { id: "insert-and-delete-native-data-columns", run: insertAndDeleteNativeDataColumns },
        { id: "preserve-native-data-boundaries-when-editing-columns", run: preserveDataBoundariesWhenEditingColumns },
        { id: "move-columns-in-native-delimited-tables", run: moveColumnsInNativeDataTables },
        { id: "move-columns-across-shared-data-records", run: moveColumnsAcrossSharedDataRecords },
        { id: "insert-delete-columns-across-shared-data-records", run: insertDeleteColumnsAcrossSharedDataRecords },
        { id: "preserve-native-data-boundaries-when-moving-columns", run: preserveDataBoundariesWhenMovingColumns },
        { id: "protect-ambiguous-delimited-cells", run: protectAmbiguousDelimitedCells },
        { id: "convert-delimited-source-tables", run: convertDelimitedTables },
        ...(pdfPreview ? [{ id: "verify-repeating-table-headers", run: verifyRepeatingTableHeaders }] : []),
    ];

    async function renderPdf(page) {
        const [response] = await Promise.all([
            page.waitForResponse((response) => new URL(response.url()).pathname === "/api/pdf-preview"
                && response.request().method() === "POST", { timeout: 90000 }),
            page.getByRole("button", { name: "PDF preview", exact: true }).click(),
        ]);
        assert(response.ok(), `PDF preview returned HTTP ${response.status()}: ${response.ok() ? "" : await response.text()}`);
        const pdf = await response.body();
        await page.getByRole("link", { name: "Open PDF", exact: true }).waitFor();
        await page.getByRole("button", { name: "Back to editor", exact: true }).click();
        return pdf;
    }

    async function selectAndMergeTableRectangle(page) {
        const heading = "Select and merge a two by two range";
        const body = '[cols="1,1,1",options="header,footer"]\n|===\n| Part | Notes | Action\n| *Bolt* | Check | Retain stock\n| Washer | Inspect | Retain records\n| Pin | Store | Keep nearby\n| End | Complete | Sign off\n|===\n\nAfter.\n';
        const bytes = (text) => documentBytes(heading, "", text, "crlf");
        const original = bytes(body);
        const expected = bytes(body.replace(
            "| *Bolt* | Check | Retain stock\n| Washer | Inspect | Retain records",
            "2.2+| *Bolt* Check Washer Inspect | Retain stock\n | Retain records"
        ));
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        for (const input of ["mouse", "keyboard"]) {
            await open(page, `select-table-rectangle-with-${input}`, original, heading);
            const table = preview(page).locator("table.tableblock");
            const first = table.getByRole("cell", { name: "Bolt", exact: true });
            const last = table.getByRole("cell", { name: "Inspect", exact: true });
            const selected = table.locator("[data-edit-table-range]");
            const originalSize = await table.boundingBox();
            const choose = async () => {
                if (input === "mouse") {
                    await last.click();
                    await first.click({modifiers: ["Shift"]});
                } else {
                    await first.click();
                    await page.getByRole("button", {name: "Select cells", exact: true}).focus();
                    await page.keyboard.press("Enter");
                    await page.keyboard.press("Shift+ArrowRight");
                    await page.keyboard.press("Shift+ArrowDown");
                }
                assert.deepEqual(await selected.allInnerTexts(), ["Bolt", "Check", "Washer", "Inspect"],
                    `${input} selects the four whole cells`);
                const currentSize = await table.boundingBox();
                assert.deepEqual([currentSize.width, currentSize.height], [originalSize.width, originalSize.height]);
            };
            await choose();
            await page.keyboard.press("Escape");
            assert.equal(await selected.count(), 0, "Escape clears the range highlight");
            assertSaved("selecting and dismissing the range preserves all source bytes", original, await save(page));
            await choose();
            if (input === "mouse") {
                await page.getByRole("button", {name: "Merge selected cells", exact: true}).click();
            } else {
                await page.keyboard.press("Enter");
            }
            const merged = table.getByRole("cell", { name: "Bolt Check Washer Inspect", exact: true });
            assert.equal(await merged.getAttribute("colspan"), "2");
            assert.equal(await merged.getAttribute("rowspan"), "2");
            assert(await merged.evaluate((cell) => cell.contains(cell.ownerDocument.activeElement)),
                "focus stays on the newly merged cell");
            assert.equal(await selected.count(), 0, "the merge clears the old selection");
            const saved = await save(page);
            assertSaved("merge every selected cell in reading order and preserve the rest of the table", expected, saved);
            await undo.click();
            assertSaved("one Undo restores all four original cells and their delimiters", original, await save(page));
            await open(page, `reopen-${input}-rectangular-table-merge`, saved, heading);
            await merged.locator("strong", {hasText: "Bolt"}).waitFor();
            await table.getByRole("cell", {name: "Retain records", exact: true}).waitFor();
            if (pdfPreview && input === "keyboard") {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Notes\s+Action[\s\S]*Bolt Check Washer Inspect[\s\S]*Pin\s+Store\s+Keep nearby[\s\S]*End\s+Complete\s+Sign off[\s\S]*After\./);
            }
            assert(await selectText(merged, "Check Washer Inspect", true), "the reopened merged cell stays editable");
            await page.keyboard.insertText("Verify seals");
            const revised = expected.toString().replace("Check Washer Inspect", "Verify seals");
            assertSaved("type in the merged cell without changing its span or adjacent cells", Buffer.from(revised), await save(page));
        }
        const partialSpan = bytes('[cols=3*,options=noheader]\n|===\n| Top left | Top middle | Top right\n2+| Already merged | Body right\n| End left | End middle | End right\n|===\n');
        await open(page, "protect-an-intersecting-table-span", partialSpan, heading);
        const table = preview(page).locator("table.tableblock");
        await table.getByRole("cell", { name: "Top middle", exact: true }).click();
        await table.getByRole("cell", { name: "End right", exact: true }).click({modifiers: ["Shift"]});
        await page.getByRole("button", { name: "Merge selected cells", exact: true }).click();
        await page.getByText("Include the whole of each existing merged cell.", {exact: true}).waitFor();
        assertSaved("refuse a partial span without changing any source", partialSpan, await save(page));
    }

    async function clearSelectedTableCells(page) {
        const heading = "Clear selected cells and keep table structure";
        const source = '[cols="1,2,2,1",options="header,footer"]\n|===\n| Part | Notes | Action | Record\n2.2+| *Inspect the joint* | Clear label | Keep red\n| Discard label | Keep blue\n| Pin | Store | Hold | Keep green\n| End | Cross | Ready | Archive\n|===\n\nAfter.\n';
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const original = bytes(source);
        const expected = bytes(source.replace("*Inspect the joint*", "").replace("Clear label", "").replace("Discard label", ""));
        const table = preview(page).locator("table.tableblock");
        const merged = table.locator('tbody td[colspan="2"][rowspan="2"]');
        const choose = async () => {
            await table.getByRole("cell", { name: "Discard label", exact: true }).click();
            await merged.click({modifiers: ["Shift"]});
            assert.equal(await table.locator("[data-edit-table-range]").count(), 3);
        };
        for (const action of ["Delete", "Clear selected cells"]) {
            await open(page, "clear-a-partially-merged-table-range", original, heading);
            await choose();
            if (action === "Delete") {
                await page.keyboard.press(action);
            } else {
                await page.getByRole("button", {name: action, exact: true}).click();
            }
            assert.equal(await table.locator("tbody").getByRole("cell", {name: "", exact: true}).count(), 3,
                `${action} clears the selected cell contents only`);
            assert.equal(await merged.count(), 1);
            assert(await merged.evaluate((cell) => cell.contains(cell.ownerDocument.activeElement)),
                "clearing keeps focus on the first selected cell");
            const saved = await save(page);
            assertSaved("remove all selected content and preserve formats and exact delimiters", expected, saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("one Undo restores every chosen value", original, await save(page));
            await open(page, "reopen-cleared-table-range", saved, heading);
            await table.getByRole("cell", {name: "Keep blue", exact: true}).waitFor();
            assert.equal(await merged.count(), 1);
            if (pdfPreview && action === "Delete") {
                const text = extractPdfText(await renderPdf(page));
                assert.doesNotMatch(text, /Inspect the joint|Clear label|Discard label/);
                assert.match(text, /Part\s+Notes\s+Action\s+Record[\s\S]*Keep red[\s\S]*Keep blue[\s\S]*Pin\s+Store\s+Hold\s+Keep green[\s\S]*End\s+Cross\s+Ready\s+Archive[\s\S]*After\./);
            }
        }
        await open(page, "protect-an-intersecting-span-while-clearing", original, heading);
        await table.getByRole("cell", {name: "Store", exact: true}).click();
        await table.getByRole("cell", {name: "Clear label", exact: true}).click({modifiers: ["Shift"]});
        await page.keyboard.press("Delete");
        await page.getByText("Include the whole of each existing merged cell.", {exact: true}).waitFor();
        assertSaved("clearing an intersecting span keeps exact contents", original, await save(page));
        const linked = bytes(source.replace("*Inspect the joint*", "[[joint]]*Inspect the joint*")
            + "\nRead <<joint,inspection note>>.\n");
        await open(page, "protect-an-incoming-table-cell-reference", linked, heading);
        await choose();
        await page.keyboard.press("Backspace");
        await page.getByText("Clearing the selected cells would break a link to “joint”.", {exact: true}).waitFor();
        assertSaved("clearing a referenced cell keeps the anchor and incoming link intact", linked, await save(page));
    }

    async function copyCutPasteTableRectangle(page) {
        const heading = "Move a formatted range between tables";
        const source = '.Source fields\n[cols="1,2,1",options=noheader]\n|===\n| *Fit seals* | link:guide.html[See instructions] | Keep source right\n| Find \\| mark | _Clean_ | Keep source lower\n|===\n\n.Target fields\n[format=psv,cols="1,2,1",separator="!",options=noheader]\n|===\n! Old first ! Old second ! Keep target right\n! Old third ! Old fourth ! Keep target lower\n|===\n\nAfter.\n';
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const original = bytes(source);
        const populated = (body) => body
            .replace("Old first", "**Fit seals**")
            .replace("Old second", "link:guide.html[See instructions]")
            .replace("Old third", "Find &#124; mark")
            .replace("Old fourth", "__Clean__");
        const cleared = source.replace("*Fit seals*", "")
            .replace("link:guide.html[See instructions]", "")
            .replace("Find \\| mark", "")
            .replace("_Clean_", "");
        const tables = preview(page).locator("table.tableblock");
        const modifier = process.platform === "darwin" ? "Meta" : "Control";
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        for (const command of ["c", "x"]) {
            await open(page, "select-a-table-clipboard-range", original, heading);
            const first = tables.first().getByRole("cell", { name: "Fit seals", exact: true });
            const last = tables.first().getByRole("cell", { name: "Clean", exact: true });
            await first.click();
            await last.click({modifiers: ["Shift"]});
            const mode = command === "c" ? "Copy" : "Cut";
            assert.equal(await tables.first().locator("[data-edit-table-range]").count(), 4);
            await page.keyboard.press(`${modifier}+${command}`);
            const beforePaste = command === "c" ? source : cleared;
            assertSaved(`${mode} affects only the intended source values`, bytes(beforePaste), await save(page));
            const target = tables.last();
            if (command === "c") {
                await target.getByRole("cell", {name: "Old third", exact: true}).click();
                await page.keyboard.press(`${modifier}+v`);
                await page.getByText("The clipboard table does not fit here.", {exact: true}).waitFor();
                assertSaved("a range that does not fit leaves the target unchanged", original, await save(page));
            }
            await target.getByRole("cell", {name: "Old first", exact: true}).click();
            if (command === "x") {
                await target.getByRole("cell", {name: "Old fourth", exact: true}).click({modifiers: ["Shift"]});
            }
            await page.keyboard.press(`${modifier}+v`);
            assert.equal(await target.locator("strong", {hasText: "Fit seals"}).count(), 1,
                "pasting into the target cell populates the rectangle with formatting");
            assert.equal(await target.getByRole("link", {name: "See instructions", exact: true}).getAttribute("href"), "guide.html");
            await target.getByRole("cell", {name: "Find | mark", exact: true}).waitFor();
            const saved = await save(page);
            assertSaved("populate the other table without changing its custom delimiter or unrelated fields", bytes(populated(beforePaste)), saved);
            await undo.click();
            assertSaved("one Undo rolls back the full paste", bytes(beforePaste), await save(page));
            if (command === "x") {
                await undo.click();
                assertSaved("a separate Undo restores all cut cells", original, await save(page));
            }
            await open(page, "reopen-a-pasted-table-rectangle", saved, heading);
            await target.locator("strong", {hasText: "Fit seals"}).waitFor();
            if (pdfPreview && command === "x") {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Keep source right[\s\S]*Keep source lower[\s\S]*Fit seals\s+See instructions\s+Keep target right[\s\S]*Find \| mark\s+Clean\s+Keep target lower[\s\S]*After\./);
            }
        }
    }

    async function pastePlainSpreadsheetRange(page) {
        const heading = "Paste a plain spreadsheet rectangle";
        const source = 'Before table.\n\n[format=psv,cols="1,2,1",separator="!",options=header]\n|===\n! Part ! Reading ! Action\n! Old first ! Old second ! Keep right\n! Old third ! Old fourth ! Keep lower\n|===\n\nAfter table.\n';
        const bytes = (text) => documentBytes(heading, "", text, "crlf");
        const original = bytes(source);
        const expected = bytes(source
            .replace("Old first", "Bracket")
            .replace("Old second", 'pass:[Keep "spare"<br>and check]')
            .replace("Old third", "A\\! B")
            .replace("Old fourth", ""));
        const previewTable = preview(page).locator("table.tableblock");
        const choose = async () => {
            await previewTable.getByRole("cell", {name: "Old fourth", exact: true}).click();
            await previewTable.getByRole("cell", {name: "Old first", exact: true}).click({modifiers: ["Shift"]});
            assert.equal(await previewTable.locator("[data-edit-table-range]").count(), 4);
        };
        const modifier = process.platform === "darwin" ? "Meta" : "Control";
        await page.context().grantPermissions(["clipboard-read", "clipboard-write"], {origin: new URL(page.url()).origin});
        await open(page, "paste-plain-tsv-from-the-desktop-clipboard", original, heading);
        await page.evaluate(() => {
            const frame = document.querySelector(".preview > iframe");
            window.pastedTypes = [];
            frame.contentDocument.addEventListener("paste", (event) => {
                window.pastedTypes = [...event.clipboardData.types];
            }, true);
        });
        const writeClipboard = (text) => page.evaluate((value) => navigator.clipboard.writeText(value), text);
        await writeClipboard('Bracket\t"Keep ""spare""\r\nand check"\r\n"A! B"\t\r\n');
        await choose();
        await page.keyboard.press(modifier + "+v");
        assert.deepEqual(await page.evaluate(() => window.pastedTypes), ["text/plain"]);
        assert.equal(await previewTable.getByRole("cell", {name: "Bracket", exact: true}).count(), 1,
            "a text-only clipboard fills the explicit range");
        assert.equal(await previewTable.getByRole("cell", {name: "A! B", exact: true}).count(), 1);
        assert.equal(await previewTable.locator("tbody").getByRole("cell", {name: "", exact: true}).count(), 1);
        const saved = await save(page);
        assertSaved("paste quoted multiline data and an empty cell with exact separators and neighbors", expected, saved);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the complete spreadsheet paste in one operation", original, await save(page));
        await open(page, "verify-ragged-and-csv-clipboard-fallback", original, heading);
        await writeClipboard("Bracket\tCheck\r\nUnfinished");
        await choose();
        await page.keyboard.press(modifier + "+v");
        await page.getByText("The clipboard needs complete rows with the same number of columns.", {exact: true}).waitFor();
        assertSaved("refuse a ragged clipboard without clearing or changing any selected field", original, await save(page));
        await writeClipboard("A,B\r\nC,D");
        await choose();
        await page.keyboard.press(modifier + "+v");
        await page.getByText("Paste a table or tab-separated spreadsheet data into selected cells.", {exact: true}).waitFor();
        assertSaved("plain comma-separated text does not overwrite the selected range", original, await save(page));
        const first = previewTable.getByRole("cell", {name: "Old first", exact: true});
        await writeClipboard("A,B");
        await first.click();
        assert(await selectText(first, "Old first", true));
        await page.keyboard.press(modifier + "+v");
        assertSaved("ordinary text paste still works at a normal cell caret", bytes(source.replace("Old first", "A,B")), await save(page));
        await open(page, "image-file-takes-precedence-over-spreadsheet-text", original, heading);
        await choose();
        await page.evaluate(() => {
            const frame = document.querySelector(".preview > iframe");
            const canvasDocument = frame.contentDocument;
            const view = canvasDocument.defaultView;
            const image = "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAGCAIAAABxZ0isAAAAEUlEQVR4nGMQ852EFTEMpAQAX2kt8fDq9f8AAAAASUVORK5CYII=";
            const bytes = Uint8Array.from(atob(image), (character) => character.charCodeAt(0));
            const clipboardData = new view.DataTransfer();
            clipboardData.setData("text/plain", "Another\tclipboard\nrow\tvalue");
            clipboardData.items.add(new view.File([bytes], "spreadsheet-preview.png", {type: "image/png"}));
            canvasDocument.activeElement.dispatchEvent(new view.ClipboardEvent("paste", {bubbles: true, cancelable: true, clipboardData}));
        });
        const imagePanel = page.getByRole("form", {name: "Insert image", exact: true});
        await imagePanel.waitFor();
        await imagePanel.getByRole("button", {name: "Cancel", exact: true}).click();
        assertSaved("an attached image opens the existing picker before spreadsheet text is considered", original, await save(page));
        await open(page, "reopen-plain-spreadsheet-cells", saved, heading);
        await previewTable.getByRole("cell", {name: "Bracket", exact: true}).waitFor();
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Part\s+Reading\s+Action[\s\S]*Bracket\s+Keep "spare"\s+Keep right[\s\S]*and check[\s\S]*A! B\s+Keep lower[\s\S]*After table\./);
        }
        const reading = previewTable.getByRole("cell", {name: /Keep "spare" and check/});
        assert(await selectText(reading, "and check", true), "the reopened quoted multiline value stays editable");
        await page.keyboard.insertText("then review");
        assertSaved("edit the reopened multiline cell and keep the original break",
            Buffer.from(expected.toString().replace("and check", "then review")), await save(page));
    }

    async function pasteIntoNativeDataRanges(page) {
        const heading = "Paste into native spreadsheet tables";
        const formats = [
            {
                name: "CSV",
                body: '[format=csv,cols="1,2,2",separator=";",options="header,footer"]\n|===\nPart;Reading;Action\n*Bolt*\n"Old first";"Old second";Washer;"Old third";"Old fourth"\nEnd;Complete;Sign off\n|===\n',
                replace: ['"Old first";"Old second";Washer;"Old third";"Old fourth"', '"A; B";"Keep ""spare""";Washer;"Native";""'],
                clipboard: '"A; B"\t"Keep ""spare"""\r\nNative\t\r\n',
                first: "A; B",
                last: "",
                print: /Bolt\s+A; B\s+Keep "spare"[\s\S]*Washer\s+Native/,
            },
            {
                name: "TSV",
                body: '[format=tsv,cols="1l,2,2",options="header,footer"]\n|===\nPart\tReading\tAction\t \nBolt\t"Old first"\tOld second\t \nWasher\tOld third\tOld fourth\t\t \nEnd\tComplete\tSign off\t \n|===\n',
                replace: ['"Old first"\tOld second\t \nWasher\tOld third\tOld fourth\t\t ', '"Bracket"\t"Keep ""spare"""\t \nWasher\tNative\t""\t\t '],
                clipboard: 'Bracket\t"Keep ""spare"""\r\nNative\t\r\n',
                first: "Bracket",
                last: "",
                print: /Bolt\s+Bracket\s+Keep "spare"[\s\S]*Washer\s+Native/,
            },
            {
                name: "DSV",
                body: '[format=dsv,cols="1,2,2",separator="::",options="header,footer"]\n|===\nPart::Reading::Action\nBolt::Old first::Old second::Washer::Old third::Old fourth\nEnd::Complete::Sign off\n|===\n',
                replace: ['Bolt::Old first::Old second::Washer::Old third::Old fourth', 'Bolt::**Fit**::link:guide.html[See instructions]::Washer::A&#58;:check::__Clean__'],
                first: "Fit",
                last: "Clean",
                print: /Bolt\s+Fit\s+See instructions[\s\S]*Washer\s+A::check\s+Clean/,
                rich: true,
            },
        ];
        const source = '[cols=2*,options=noheader]\n|===\n| *Fit* | link:guide.html[See instructions]\n| A::check | _Clean_\n|===\n\n';
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const modifier = process.platform === "darwin" ? "Meta" : "Control";
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        await page.context().grantPermissions(["clipboard-read", "clipboard-write"], {origin: new URL(page.url()).origin});
        for (const {name, body, replace, clipboard, first, last, print, rich} of formats) {
            const original = bytes((rich ? source : "") + body + "\nAfter table.\n");
            const expected = Buffer.from(original.toString().replace(replace[0].replaceAll("\n", "\r\n"), replace[1].replaceAll("\n", "\r\n")));
            await open(page, "native-range-paste-" + name, original, heading);
            const tables = preview(page).locator("table.tableblock");
            const table = tables.last();
            if (rich) {
                const sample = tables.first();
                await sample.getByRole("cell", {name: "Fit", exact: true}).click();
                await sample.getByRole("cell", {name: "Clean", exact: true}).click({modifiers: ["Shift"]});
                await page.keyboard.press(modifier + "+c");
                await table.getByRole("cell", {name: "Old first", exact: true}).click();
                await page.keyboard.press(modifier + "+v");
                await page.getByText("Select a matching range of native table cells before pasting.", {exact: true}).waitFor();
                assertSaved("require explicit geometry before pasting into native cells", original, await save(page));
            } else {
                await page.evaluate((text) => navigator.clipboard.writeText(text), clipboard);
            }
            if (name === "TSV") {
                await table.getByRole("cell", {name: "Old first", exact: true}).click();
                await page.getByRole("button", {name: "Select cells", exact: true}).focus();
                await page.keyboard.press("Enter");
                await page.keyboard.press("Shift+ArrowRight");
                await page.keyboard.press("Shift+ArrowDown");
            } else {
                await table.getByRole("cell", {name: "Old fourth", exact: true}).click();
                await table.getByRole("cell", {name: "Old first", exact: true}).click({modifiers: ["Shift"]});
            }
            assert.equal(await table.locator("[data-edit-table-range]").count(), 4, name + " selects the whole native range");
            assert.equal(await page.getByRole("button", {name: "Merge selected cells", exact: true}).count(), 0);
            await page.keyboard.press(modifier + "+v");
            await table.getByRole("cell", {name: first, exact: true}).waitFor();
            const bottom = table.locator(":scope > tbody > tr").last().locator(":scope > td").last();
            assert.equal((await bottom.innerText()).trim(), last);
            if (rich) {
                assert.equal(await table.getByRole("link", {name: "See instructions", exact: true}).getAttribute("href"), "guide.html");
            }
            const saved = await save(page);
            assertSaved(name + " preserves quotes, physical row boundaries and neighboring fields", expected, saved);
            await undo.click();
            assertSaved("one Undo restores every " + name + " field", original, await save(page));
            await open(page, "reopen-native-range-paste-" + name, saved, heading);
            await table.getByRole("cell", {name: first, exact: true}).waitFor();
            assert(await selectText(table.getByRole("cell", {name: first, exact: true}), first, false),
                name + " pasted cells stay editable after reopening");
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, print);
                assert.match(text, /End\s+Complete\s+Sign off[\s\S]*After table\./);
            }
        }
    }

    async function pasteIntoNativeMultilineCsvRange(page) {
        const heading = "Paste into an existing CSV line layout";
        const body = '[cols=1*,options=noheader]\n|===\n| New first +\nrecord\n| New second\n|===\n\n[format=csv,cols=3*,options=noheader]\n|===\nBolt,"Old first +\ncheck",Keep side\nWasher,"Old second",Keep lower\n|===\n\nAfter table.\n';
        const bytes = (source) => documentBytes(heading, "", source, "crlf");
        const original = bytes(body);
        const expected = bytes(body.replace("Old first +\ncheck", "New first +\nrecord").replace("Old second", "New second"));
        const shortcut = process.platform === "darwin" ? "Meta" : "Control";
        await open(page, "native-multiline-csv-target-range", original, heading);
        const tables = preview(page).locator("table.tableblock");
        const clipboard = tables.first();
        await clipboard.getByRole("cell", { name: /New first/ }).click();
        await clipboard.getByRole("cell", { name: "New second", exact: true }).click({ modifiers: ["Shift"] });
        await page.keyboard.press(shortcut + "+c");
        const native = tables.last();
        await native.getByRole("cell", { name: /Old first/ }).click();
        await native.getByRole("cell", { name: "Old second", exact: true }).click({ modifiers: ["Shift"] });
        await page.keyboard.press(shortcut + "+v");
        const cell = native.getByRole("cell", { name: /New first/ });
        assert.match(await cell.innerText(), /New first\nrecord/);
        const saved = await save(page);
        assertSaved("paste rich text into the same quoted CSV physical lines", expected, saved);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo both CSV cell writes together", original, await save(page));
        await open(page, "reopen-native-multiline-csv-paste", saved, heading);
        assert(await selectText(cell, "record", false), "the pasted CSV continuation is editable");
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Bolt[^\n]*New first[^\n]*Keep side\n(?:[ \t]*\n)* +record[\s\S]*Washer\s+New second\s+Keep lower/);
        }
    }

    async function deleteSelectedLogicalDataRow(page) {
        const heading = "Delete one displayed row in native data";
        const formats = [
            {
                name: "CSV",
                attrs: '[format=csv,cols=3*,options="header,footer"]',
                header: "Part,Notes,Action",
                body: 'Bolt,"Keep ""label""",Inspect,Washer\n"Discard, check",Done,Pin,Hold,Pack\n',
                remaining: 'Bolt,"Keep ""label""",Inspect\nPin,Hold,Pack\n',
                footer: "End,Complete,Sign off",
                removed: "Washer",
                focus: "Pin",
                printed: /Bolt\s+Keep "label"\s+Inspect[\s\S]*Pin\s+Hold\s+Pack/,
            },
            {
                name: "TSV",
                attrs: '[format=tsv,cols=3*,options="header,footer"]',
                header: "Part\tNotes\tAction",
                body: 'Bolt\tDiscard\tDelete\tWasher\t"Keep ""label"""\tInspect\t\t \nPin\tHold\tPack\n',
                remaining: 'Washer\t"Keep ""label"""\tInspect\t\t \nPin\tHold\tPack\n',
                footer: "End\tComplete\tSign off",
                removed: "Bolt",
                focus: "Washer",
                printed: /Washer\s+Keep "label"\s+Inspect[\s\S]*Pin\s+Hold\s+Pack/,
            },
            {
                name: "DSV",
                attrs: '[format=dsv,cols=3*,separator="::",options="header,footer"]',
                header: "Part::Notes::Action",
                body: "Bolt::Keep\\:: label::Inspect\nWasher::Discard::Drop::",
                remaining: "Bolt::Keep\\:: label::Inspect\n",
                footer: "End::Complete::Sign off",
                removed: "Washer",
                focus: "Bolt",
                printed: /Bolt\s+Keep:: label\s+Inspect/,
            },
        ];
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock");
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        const control = page.getByRole("button", {name: "Delete selected row only", exact: true});
        for (const {name, attrs, header, body, remaining, footer, removed, focus, printed} of formats) {
            const bytes = (rows) => documentBytes(heading, "", attrs + "\n|===\n" + header + "\n" + rows + footer + "\n|===\n\nAfter.\n", "crlf");
            const original = bytes(body);
            const expected = bytes(remaining);
            await open(page, "remove-one-shared-row-" + name, original, heading);
            await table.getByRole("cell", {name: removed, exact: true}).click();
            assert.equal(await control.count(), 1, name + " offers removal of just the selected logical row");
            await control.click();
            const nextCell = table.getByRole("cell", {name: focus, exact: true});
            assert(await nextCell.evaluate((cell) => cell.contains(cell.ownerDocument.activeElement)),
                "focus stays on a surviving body cell in its original column");
            const saved = await save(page);
            assertSaved(name + " removes only the selected logical row and keeps raw record boundaries", expected, saved);
            await undo.click();
            assertSaved("one Undo restores the original native logical row", original, await save(page));
            await open(page, "reopen-one-removed-native-row-" + name, saved, heading);
            await nextCell.waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, printed);
                assert.match(text, /End\s+Complete\s+Sign off[\s\S]*After\./);
                assert.doesNotMatch(text, new RegExp("\\b" + removed + "\\b"));
            }
        }
        const ambiguous = documentBytes(heading, "", '[format=tsv,cols=3*,options=header]\n|===\nPart\tNotes\tAction\nA\tKeep\t\tB\tDiscard\tNow\n|===\n', "crlf");
        await open(page, "protect-an-empty-terminal-tsv-field", ambiguous, heading);
        await table.getByRole("cell", {name: "B", exact: true}).click();
        assert.equal(await control.count(), 0, "a deletion that would hide the surviving empty field is unavailable");
        assertSaved("preserve TSV data when a surviving field would become invisible", ambiguous, await save(page));
    }

    async function preserveIncomingTableReferences(page) {
        const heading = "Table content with an incoming local link";
        const cases = [
            ["PSV row", '[cols=2*,options=header]\n|===\n| Part | Notes\n| [[washer]]Washer | Check twice\n| Bolt | Inspect\n|===\n', "Delete row"],
            ["CSV column", '[format=csv,cols=2*,options=header]\n|===\nPart,Notes\n[[washer]]Washer,Check twice\nBolt,Inspect\n|===\n', "Delete column"],
        ];
        for (const [name, source, action] of cases) {
            const original = documentBytes(heading, "", source + "\nSee <<washer,the washer instructions>>.\n", "crlf");
            await open(page, "preserve-referenced-native-table-content-" + name, original, heading);
            const canvas = preview(page);
            await canvas.locator("table.tableblock > tbody > tr:first-child > td:first-child").click();
            await page.getByRole("button", {name: action, exact: true}).click();
            assertSaved("preserve the table when a surviving link uses the deleted content", original, await save(page));
            const reference = canvas.getByRole("link", {name: "the washer instructions", exact: true});
            assert.equal(await reference.getAttribute("href"), "#washer");
            assert.equal(await canvas.locator("#washer").count(), 1, "the incoming link remains resolvable");
        }
    }

    async function moveSelectedLogicalDataRow(page) {
        const heading = "Move one displayed row in native data";
        const formats = [
            {
                name: "CSV",
                attrs: '[format=csv,cols=3*,options="header,footer"]',
                header: "Part,Notes,Action",
                body: 'Bolt,"Keep, label",Inspect,Washer\n"Check +\ntwice",Done,Pin,Hold,Pack\n',
                moved: 'Washer,"Check +\ntwice",Done,Bolt\n"Keep, label",Inspect,Pin,Hold,Pack\n',
                footer: "End,Complete,Sign off",
                first: "Bolt",
                movedPosition: 1,
                printed: /Washer\s+Check\s+Done\n(?:[ \t]*\n)* +twice[\s\S]*Bolt\s+Keep, label\s+Inspect[\s\S]*Pin\s+Hold\s+Pack/,
            },
            {
                name: "TSV",
                attrs: '[format=tsv,cols=3*,options="header,footer"]',
                header: "Part\tNotes\tAction",
                body: 'Bolt\tCheck\tInspect\tWasher\t"Keep ""label"""\tDone\t\t \nPin\tHold\tPack\n',
                moved: 'Bolt\tCheck\tInspect\tPin\tHold\tPack\t\t \nWasher\t"Keep ""label"""\tDone\n',
                footer: "End\tComplete\tSign off",
                first: "Washer",
                movedPosition: 2,
                printed: /Bolt\s+Check\s+Inspect[\s\S]*Pin\s+Hold\s+Pack[\s\S]*Washer\s+Keep "label"\s+Done/,
            },
            {
                name: "DSV",
                attrs: '[format=dsv,cols=3*,separator="::",options="header,footer"]',
                header: "Part::Notes::Action",
                body: "Bolt::Keep\\:: label::Inspect\nWasher::Check::Done::",
                moved: "Washer::Check::Done\nBolt::Keep\\:: label::Inspect::",
                footer: "End::Complete::Sign off",
                first: "Bolt",
                movedPosition: 1,
                printed: /Washer\s+Check\s+Done[\s\S]*Bolt\s+Keep:: label\s+Inspect/,
            },
        ];
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock");
        const rows = table.locator(":scope > tbody > tr");
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        const down = page.getByRole("button", {name: "Move selected row only down", exact: true});
        const up = page.getByRole("button", {name: "Move selected row only up", exact: true});
        const active = (locator) => locator.evaluate((element) => element.contains(element.ownerDocument.activeElement));
        for (const {name, attrs, header, body, moved, footer, first, movedPosition, printed} of formats) {
            const bytes = (records) => documentBytes(heading, "", attrs + "\n|===\n" + header + "\n" + records + footer + "\n|===\n\nAfter.\n", "crlf");
            const original = bytes(body);
            const expected = bytes(moved);
            await open(page, "move-one-shared-row-" + name, original, heading);
            const moving = table.getByRole("cell", {name: first, exact: true});
            await moving.click();
            assert.equal(await down.count(), 1, name + " offers moving just this logical row down");
            await down.click();
            const movedRow = rows.nth(movedPosition);
            assert(await active(movedRow.getByRole("cell", {name: first, exact: true})),
                "the selected cell follows its logical row");
            await page.keyboard.press("Tab");
            assert(await active(movedRow.locator(":scope > td").nth(1)), "Tab continues in the moved row");
            const saved = await save(page);
            assertSaved(name + " swaps the logical rows in place and preserves their raw fields", expected, saved);
            await up.click();
            assertSaved("swap back without reformatting the original physical records", original, await save(page));
            await undo.click();
            assertSaved("undo the swap back in one step", expected, await save(page));
            await undo.click();
            assertSaved("undo the original swap in one step", original, await save(page));
            await open(page, "reopen-one-moved-native-row-" + name, saved, heading);
            await movedRow.getByRole("cell", {name: first, exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, printed);
                assert.match(text, /End\s+Complete\s+Sign off[\s\S]*After\./);
            }
        }
        const ambiguous = documentBytes(heading, "", '[format=tsv,cols=3*,options=header]\n|===\nPart\tNotes\tAction\nA\tKeep\t\tB\tDiscard\tNow\n|===\n', "crlf");
        await open(page, "protect-a-tsv-field-from-a-row-swap", ambiguous, heading);
        await table.getByRole("cell", {name: "A", exact: true}).click();
        assert.equal(await down.count(), 0, "a swap that would lose a surviving empty field is unavailable");
        assertSaved("preserve TSV data when the swap would strip its empty field", ambiguous, await save(page));
    }

    async function tabToRowAfterMerge(page) {
        const heading = "Keyboard writing in a merged table";
        const body = '[cols="1,1,1",options=header]\n|===\n| Part | Reading | Notes\n\n.2+| Held across rows | First reading | First note\n2+| Last merged cell\n|===\n\nContinue outside the table.\n';
        const document = (text) => documentBytes(heading, "", text, "crlf");
        const original = document(body);
        const appended = document(body.replace("2+| Last merged cell\n", "2+| Last merged cell\n| | |\n"));
        await open(page, "keyboard-merged-table", original, heading);
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock");
        const rows = table.locator(":scope > tbody > tr");
        const firstNote = table.getByRole("cell", { name: "First note", exact: true });
        const merged = table.getByRole("cell", { name: "Last merged cell", exact: true });
        const active = (locator) => locator.evaluate((element) => element.contains(element.ownerDocument.activeElement));
        await table.getByRole("cell", { name: "First reading", exact: true }).click();
        await page.keyboard.press("Tab");
        assert(await active(firstNote));
        await page.keyboard.press("Tab");
        assert(await active(merged));
        await page.keyboard.press("Shift+Tab");
        assert(await active(firstNote));
        await page.keyboard.press("Tab");
        await page.keyboard.press("Tab");

        assert.equal(await rows.count(), 3, "Tab from the final merged cell appends a row");
        const newCells = rows.last().locator(":scope > td");
        assert.equal(await newCells.count(), 3);
        assert(await active(newCells.first()), "Tab focuses the first editable cell in the new row");
        assert.equal(await merged.getAttribute("colspan"), "2");
        assert.equal(await table.getByRole("cell", { name: "Held across rows", exact: true }).getAttribute("rowspan"), "2");
        assertSaved("Tab appends only the new CRLF table row", appended, await save(page));

        await newCells.first().click();
        await page.keyboard.insertText("New reading");
        const entered = await save(page);
        assertSaved("type directly in the new row", document(body.replace("2+| Last merged cell\n", "2+| Last merged cell\n|New reading | |\n")), entered);
        await newCells.first().click();
        await page.keyboard.press("Escape");
        assert(await active(canvas.getByText("Continue outside the table.", { exact: true })), "Escape moves to the next document block");
        assertSaved("leaving the table does not change it", entered, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the typing alone", appended, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the appended row in one step", original, await save(page));
        await open(page, "reopen-keyboard-table", entered, heading);
        await table.getByRole("cell", { name: "New reading", exact: true }).waitFor();
        assert.equal(await merged.getAttribute("colspan"), "2");
    }

    async function leaveFinalCompoundCell(page) {
        const heading = "Keyboard exit from the final table cell";
        const body = '[%noheader,cols=2*]\n|===\n| Lead cell\na| First paragraph.\n\nLast *compound* paragraph.\n|===\n';
        const original = documentBytes(heading, "", body, "crlf");
        await open(page, "leave-compound-table", original, heading);
        const canvas = preview(page);
        const paragraph = canvas.getByText("Last compound paragraph.", { exact: true });
        await paragraph.click();
        assert(await paragraph.evaluate((p) => p.ownerDocument.activeElement === p));
        await page.keyboard.press("Escape");
        const pending = canvas.locator("#content > p[data-edit-pending-paragraph]");
        assert(await pending.count() === 1 && await pending.evaluate((p) => p.ownerDocument.activeElement === p),
            "Escape gives the writer a blank paragraph below a table at the bottom of the document");
        assertSaved("leaving a final compound cell does not add source or remove its markup", original, await save(page));
    }

    async function editNativeCompoundParagraph(page) {
        for (const [format, separator] of [["csv", ","], ["tsv", "\t"]]) {
            const title = "Edit a compound " + format + " cell";
            const body = '[format=' + format + ',cols="1,a",options=header]\n|===\n'
                + 'Part' + separator + 'Instructions\n\n'
                + 'Valve' + separator + '"*First detail.*\n\n* Keep this step.\n* Keep the next step.\n\nLast detail, then continue."\n'
                + 'Tail' + separator + '"Other field."\n|===\n\nKeep this paragraph.  \n';
            const bytes = (source) => documentBytes(title, "", source, "crlf");
            const original = bytes(body);
            const edited = bytes(body.replace("*First detail.*", "*Confirm, then continue.*"));
            await open(page, "edit-compound-" + format + "-cell-paragraph", original, title);
            const table = preview(page).locator("table.tableblock");
            const paragraph = table.locator(".content > .paragraph > p").filter({hasText: "First detail."});
            await paragraph.click();
            assert(await paragraph.evaluate((p) => p.isContentEditable), "the native compound paragraph is directly editable");
            assert(await selectText(paragraph, "First detail.", true));
            await page.keyboard.insertText("Confirm, then continue.");
            assertSaved("rewrite only the selected paragraph in the original quoted field", edited, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the quoted field paragraph edit", original, await save(page));
            await open(page, "reopen-compound-" + format + "-cell-paragraph", edited, title);
            await table.locator("p > strong").filter({hasText: "Confirm, then continue."}).waitFor();
            await table.getByText("Keep this step.", {exact: true}).waitFor();
            await table.getByText("Keep the next step.", {exact: true}).waitFor();
            await table.getByText("Last detail, then continue.", {exact: true}).waitFor();
            await table.getByText("Other field.", {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Valve\s+Confirm, then continue\.[\s\S]*Keep this step\.[\s\S]*Keep the next step\.[\s\S]*Last detail, then continue\.[\s\S]*Tail\s+Other field\./);
            }
        }
    }

    async function editQuotedNativeCompoundParagraph(page) {
        for (const [format, separator] of [["csv", ","], ["tsv", "\t"]]) {
            const title = "Edit quoted text in a compound " + format + " cell";
            const body = '[format=' + format + ',cols="1,a",options=header]\n|===\n'
                + 'Part' + separator + 'Instructions\n\n'
                + 'Valve' + separator + '"*First detail.*\n\n* Keep this step.\n* Keep the next step.\n\nLast detail with ""quotes"" and a comma, then continue."\n'
                + 'Tail' + separator + '"Other field."\n|===\n\nKeep this paragraph.  \n';
            const bytes = (source) => documentBytes(title, "", source, "crlf");
            const original = bytes(body);
            const edited = bytes(body.replace('""quotes""', '""tags"" and ""limits""'));
            await open(page, "edit-quotes-compound-" + format, original, title);
            const table = preview(page).locator("table.tableblock");
            const paragraph = table.locator(".content > .paragraph > p").filter({hasText: "Last detail with"});
            assert.equal(await paragraph.textContent(), 'Last detail with "quotes" and a comma, then continue.');
            await paragraph.click();
            assert(await paragraph.evaluate((p) => p.isContentEditable));
            assert(await selectText(paragraph, '"quotes"', true));
            await page.keyboard.insertText('"tags" and "limits"');
            assertSaved("write only this paragraph with original CSV/TSV quote spelling", edited, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the quote-bearing paragraph edit", original, await save(page));
            await open(page, "reopen-compound-" + format + "-quotes", edited, title);
            assert.equal(await paragraph.textContent(), 'Last detail with "tags" and "limits" and a comma, then continue.');
            await table.getByText("First detail.", {exact: true}).waitFor();
            await table.getByText("Keep this step.", {exact: true}).waitFor();
            await table.getByText("Keep the next step.", {exact: true}).waitFor();
            await table.getByText("Other field.", {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Valve\s+First detail\.[\s\S]*Keep this step\.[\s\S]*Keep the next step\.[\s\S]*Last detail with "tags" and "limits" and a comma,\s+then continue\.[\s\S]*Tail\s+Other field\./);
            }
        }
    }

    async function guardDecodedNativeCompoundOrigin(page) {
        const title = "Keep compound cell editing in its own source";
        const list = '* Shared inspection point.\n* Check the fitting.\n';
        const source = documentBytes(title, "", list + '\n[format=csv,cols="1,a",options=header]\n|===\n'
            + 'Part,Instructions\n\nValve,"First detail.\n\n' + list
            + '\nLast detail with ""quotes"". "\nTail,"Other field."\n|===\n', "crlf");
        await open(page, "guard-different-source-for-compound-list", source, title);
        const canvas = preview(page);
        const firstItem = canvas.locator(".ulist li > p").filter({hasText: "Shared inspection point"});
        assert.equal(await firstItem.count(), 2);
        assert(await firstItem.first().evaluate((p) => p.isContentEditable));
        await firstItem.last().click();
        assert(await selectText(firstItem.last(), 'point', true));
        await page.keyboard.insertText('record');
        const paragraph = canvas.locator(".tableblock .content > .paragraph > p").filter({hasText: 'Last detail with "quotes"'});
        assert(await paragraph.evaluate((p) => p.isContentEditable));
        const edited = Buffer.from(source.toString().replace(
            'Valve,"First detail.\r\n\r\n* Shared inspection point.',
            'Valve,"First detail.\r\n\r\n* Shared inspection record.',
        ));
        assertSaved("typing in the table list preserves the identical document list", edited, await save(page));
    }

    async function editNativeCompoundListItems(page, compact = false) {
        for (const [format, separator, marker] of [["csv", ",", "*"], ["tsv", "\t", "."]]) {
            const title = "Edit a nested list in a compound " + format + " cell";
            const closing = format === "csv" ? 'End with ""manual"" notes.' : 'End with manual notes.';
            const body = '[format=' + format + ',cols="1,a",options=header]\n|===\n'
                + 'Part' + separator + 'Instructions\n\n'
                + 'Valve' + separator + '"First detail.\n\n'
                + marker + ' First *bolt*.\n' + marker.repeat(2) + ' Check the *gasket*.\n'
                + '+\nNOTE: Keep this attachment.\n' + (compact ? '' : '\n')
                + marker.repeat(2) + ' Keep the nested sibling.\n'
                + marker + ' Keep the final step.\n\n' + closing + '"\n'
                + 'Tail' + separator + '"Other field."\n|===\n\nLeave this paragraph.  \n';
            const bytes = (source) => documentBytes(title, "", source, "crlf");
            const original = bytes(body);
            const edited = bytes(body.replace('*gasket*', '*""spacer""*'));
            await open(page, 'native-compound-list-' + format, original, title);
            const table = preview(page).locator('table.tableblock');
            const item = table.locator('li > p').filter({hasText: 'Check the'});
            await item.click();
            assert(await item.evaluate((p) => p.isContentEditable), 'the nested item has a dedicated text editor');
            assert(await selectText(item, 'gasket', true));
            await page.keyboard.insertText('"spacer"');
            assertSaved('edit the nested item with the original list marker, CSV/TSV quotes, and attachment', edited, await save(page));
            await page.getByTitle('Undo (ctrl+Z)', {exact: true}).click();
            assertSaved('undo the nested item text edit', original, await save(page));
            await open(page, 'reopen-native-compound-list-' + format, edited, title);
            assert.equal(await item.locator('strong').textContent(), '"spacer"');
            await table.getByText('Keep this attachment.', {exact: true}).waitFor();
            await table.getByText('Keep the nested sibling.', {exact: true}).waitFor();
            await table.getByText('Keep the final step.', {exact: true}).waitFor();
            await table.getByText('Other field.', {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Valve\s+First detail\.[\s\S]*First bolt\.[\s\S]*Check the "spacer"\.[\s\S]*Keep this attachment\.[\s\S]*Keep the nested sibling\.[\s\S]*Keep the final step\.[\s\S]*Tail\s+Other field\./);
            }
        }
    }

    async function editPeersAfterCompactAdmonition(page) {
        const title = 'Continue a list after an attached note';
        const body = '* First *bolt*.\n** Check through the opening.\n+\nNOTE: Keep this attachment.\n'
            + '** Next *peer*.\n* Back to the parent list.\n\nAfter the list.  \n';
        const bytes = (source) => documentBytes(title, '', source, 'crlf');
        const original = bytes(body);
        const edited = bytes(body.replace('*peer*', '*inspection*'));
        await open(page, 'compact-list-admonition-peers', original, title);
        const canvas = preview(page);
        const items = canvas.locator('.ulist li > p');
        assert.deepEqual(await items.allTextContents(), [
            'First bolt.', 'Check through the opening.', 'Next peer.', 'Back to the parent list.',
        ]);
        await canvas.locator('.admonitionblock td.content').getByText('Keep this attachment.', {exact: true}).waitFor();
        const peer = items.filter({hasText: 'Next peer.'});
        await peer.click();
        assert(await selectText(peer, 'peer', true));
        await page.keyboard.insertText('inspection');
        assertSaved('edit the peer without changing the note, ancestor-level item, or list markers', edited, await save(page));
        await page.getByTitle('Undo (ctrl+Z)', {exact: true}).click();
        assertSaved('undo editing the item after the compact note', original, await save(page));
        await open(page, 'reopen-compact-list-admonition-peers', edited, title);
        assert(await items.filter({hasText: 'Back to the parent list.'}).evaluate((p) => p.isContentEditable));
        assert.equal(await items.filter({hasText: 'Next inspection.'}).locator('strong').textContent(), 'inspection');
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Check through the opening\.[\s\S]*Keep this attachment\.[\s\S]*Next inspection\.[\s\S]*Back to the parent list\./);
        }
        await editNativeCompoundListItems(page, true);
    }

    async function splitNativeCompoundListItems(page) {
        for (const [format, separator, marker] of [["csv", ",", "*"], ["tsv", "\t", "."]]) {
            const title = 'Split an item in a compound ' + format + ' cell';
            const nested = marker.repeat(2);
            const closing = format === 'csv' ? 'End with ""manual"" notes.' : 'End with manual notes.';
            const body = '[format=' + format + ',cols="1,a",options=header]\n|===\n'
                + 'Part' + separator + 'Instructions\n\n'
                + 'Valve' + separator + '"First detail.\n\n'
                + marker + ' First *bolt*.\n' + nested + ' Check the *front* panel.\n'
                + '+\n[NOTE]\n====\nKeep this attachment.\n====\n'
                + nested + ' Keep the nested sibling.\n'
                + marker + ' Keep the final step.\n\n' + closing + '"\n'
                + 'Tail' + separator + '"Other field."\n|===\n\nLeave this paragraph.  \n';
            const split = body.replace('*front* panel.', '*front*')
                .replace(nested + ' Keep the nested sibling.', nested + ' panel.\n' + nested + ' Keep the nested sibling.');
            const edited = split.replace(nested + ' panel.', nested + ' access panel.');
            const bytes = (source) => documentBytes(title, '', source, 'crlf');
            const original = bytes(body);
            await open(page, 'split-list-in-native-' + format, original, title);
            const table = preview(page).locator('table.tableblock');
            const item = table.locator('li > p').filter({hasText: 'Check the front panel.'});
            await item.click();
            assert(await selectText(item, 'front', false));
            await page.keyboard.press('Enter');
            const newItem = table.getByText('panel.', {exact: true});
            await newItem.waitFor();
            assert(await newItem.evaluate((p) => p.ownerDocument.activeElement === p));
            await page.keyboard.insertText('access ');
            assertSaved('split the list item, keep the continued NOTE on the original, and type in the new item', bytes(edited), await save(page));
            await page.getByTitle('Undo (ctrl+Z)', {exact: true}).click();
            assertSaved('undo typing while retaining the structural split', bytes(split), await save(page));
            await page.getByTitle('Undo (ctrl+Z)', {exact: true}).click();
            assertSaved('undo the structural split in one step', original, await save(page));
            if (format === 'csv') {
                await item.click();
                assert(await selectText(item, 'panel.', false));
                await page.keyboard.press('Enter');
                const starter = table.getByText('New item', {exact: true});
                await starter.waitFor();
                assert(await starter.evaluate(p => p.ownerDocument.activeElement === p
                    && p.ownerDocument.getSelection().toString() === 'New item'));
                await page.keyboard.insertText('Check the latch.');
                const added = body.replace(nested + ' Keep the nested sibling.',
                    nested + ' Check the latch.\n' + nested + ' Keep the nested sibling.');
                assertSaved('Enter at the end adds a sibling once the continued note ends', bytes(added), await save(page));
            }
            await open(page, 'reopen-split-list-in-native-' + format, bytes(edited), title);
            await table.getByText('Keep this attachment.', {exact: true}).waitFor();
            await table.getByText('access panel.', {exact: true}).waitFor();
            await table.getByText('Keep the nested sibling.', {exact: true}).waitFor();
            await table.getByText('Other field.', {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Check the front[\s\S]*Keep this attachment\.[\s\S]*access panel\.[\s\S]*Keep the nested sibling\.[\s\S]*Keep the final step\.[\s\S]*Tail\s+Other field\./);
            }
        }
    }

    async function organizeNativeCompoundListItems(page) {
        for (const [format, separator, marker] of [["csv", ",", "*"], ["tsv", "\t", "."]]) {
            const title = 'Organize a nested list in a compound ' + format + ' cell';
            const nested = marker.repeat(2);
            const first = nested + ' Keep the first sibling.\n';
            const selected = nested + ' Inspect the *valve*.\n+\nNOTE: Retain the ""torque"" notice.\n';
            const last = nested + ' Keep the final sibling.\n';
            const body = '[format=' + format + ',cols="1,a",options=header]\n|===\n'
                + 'Part' + separator + 'Instructions\n\n'
                + 'Valve' + separator + '"First detail.\n\n' + marker + ' First *bolt*.\n'
                + first + selected + last + marker + ' Finish the procedure.\n\nEnd of the field."\n'
                + 'Tail' + separator + '"Other field."\n|===\n\nLeave this paragraph.  \n';
            const moved = body.replace(first + selected, selected + first);
            const removed = moved.replace(selected, '');
            const bytes = (source) => documentBytes(title, '', source, 'crlf');
            const original = bytes(body);
            await open(page, 'organize-list-inside-native-' + format, original, title);
            const table = preview(page).locator('table.tableblock');
            const item = table.getByText('Inspect the valve.', {exact: true});
            await item.click();
            await page.getByRole('button', {name: 'Move item up', exact: true}).click();
            assert(await item.evaluate(p => p.ownerDocument.activeElement === p));
            assertSaved('move the selected item with its note and original quote spelling', bytes(moved), await save(page));
            await item.click();
            await page.getByRole('button', {name: 'Delete item', exact: true}).click();
            assertSaved('delete the selected item and its attachment without changing other items', bytes(removed), await save(page));
            assert.equal(await table.getByText('Retain the "torque" notice.', {exact: true}).count(), 0);
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert(!text.includes('Inspect the valve.') && !/Retain\s+the\s+"torque"/.test(text));
                assert.match(text, /Keep the first sibling\.[\s\S]*Keep the final sibling\.[\s\S]*Finish the procedure\.[\s\S]*Tail\s+Other field\./);
            }
            await page.getByTitle('Undo (ctrl+Z)', {exact: true}).click();
            assertSaved('undo deletion while keeping the moved position', bytes(moved), await save(page));
            await page.getByTitle('Undo (ctrl+Z)', {exact: true}).click();
            assertSaved('undo the movement', original, await save(page));
            await open(page, 'reopen-organized-native-' + format, bytes(moved), title);
            await table.getByText('Retain the "torque" notice.', {exact: true}).waitFor();
            await table.getByText('Other field.', {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Inspect the valve\.[\s\S]*Retain\s+the\s+"torque"(?:\s+NOTE)?\s+notice\.[\s\S]*Keep the first sibling\.[\s\S]*Keep the final sibling\.[\s\S]*Finish the procedure\.[\s\S]*Tail\s+Other field\./);
            }
            if (format === 'csv') {
                for (const [direction, replacement] of [
                    ['before', nested + ' Check the seal.\n' + first],
                    ['after', first + nested + ' Check the seal.\n'],
                ]) {
                    await open(page, 'insert-' + direction + '-native-compound-item', bytes(moved), title);
                    await table.getByText('Keep the first sibling.', {exact: true}).click();
                    await page.getByRole('button', {name: 'Insert item ' + direction, exact: true}).click();
                    const starter = table.getByText('New item', {exact: true});
                    await starter.waitFor();
                    assert(await starter.evaluate(p => p.ownerDocument.getSelection().toString() === 'New item'));
                    await page.keyboard.insertText('Check the seal.');
                    assertSaved('insert a sibling ' + direction + ' the selected item', bytes(moved.replace(first, replacement)), await save(page));
                }
                const linked = bytes('See <<nested-check,the selected item>>.\n\n'
                    + body.replace('Inspect the *valve*.', 'anchor:nested-check[]Inspect the *valve*.'));
                await open(page, 'protect-linked-native-compound-item', linked, title);
                await item.click();
                await page.getByRole('button', {name: 'Delete item', exact: true}).click();
                await page.getByText(/A link elsewhere in this document points to “nested-check”/).waitFor();
                assertSaved('preserve a list item with a surviving incoming reference', linked, await save(page));
            }
        }
    }

    async function editEmptyNativeCompoundCells(page) {
        for (const [format, separator] of [["csv", ","], ["tsv", "\t"]]) {
            const title = 'Write in a blank compound ' + format + ' cell';
            const record = 'Valve' + separator + '""' + separator + 'Retain this status';
            const body = '[format=' + format + ',cols="1,a,1",options=header]\n|===\n'
                + ['Part', 'Instructions', 'Status'].join(separator) + '\n\n'
                + record + '\n' + ['Tail', '"Other field."', 'Done'].join(separator) + '\n'
                + '|===\n\nOutside this table.  \n';
            const bytes = (source) => documentBytes(title, '', source, 'crlf');
            const writeField = (field) => bytes(body.replace(record,
                ['Valve', '"' + field + '"', 'Retain this status'].join(separator)));
            const original = bytes(body);
            const edited = writeField('Check ""seal"".');
            await open(page, 'blank-native-compound-' + format, original, title);
            const table = preview(page).locator('table.tableblock');
            const cell = table.getByRole('row').filter({hasText: 'Valve'}).locator('td').nth(1);
            await cell.click();
            assert(await cell.evaluate(td => td.contains(td.ownerDocument.activeElement)
                && td.ownerDocument.activeElement.isContentEditable));
            await page.keyboard.insertText('Check "seal".');
            assertSaved('write in the existing quoted compound field', edited, await save(page));
            await page.getByTitle('Undo (ctrl+Z)', {exact: true}).click();
            assertSaved('undo writing into the blank field', original, await save(page));
            await open(page, 'reopen-filled-native-compound-' + format, edited, title);
            const paragraph = cell.getByText('Check "seal".', {exact: true});
            await paragraph.click();
            assert(await selectText(paragraph, 'Check "seal".', true));
            await page.keyboard.press('Backspace');
            assertSaved('clear the only paragraph without deleting the quoted compound cell', original, await save(page));
            await open(page, 'reopen-published-native-compound-' + format, edited, title);
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Valve\s+Check "seal"\.\s+Retain this status[\s\S]*Tail\s+Other field\.\s+Done/);
            }
            if (format === 'csv') {
                const hadList = writeField('* Only item.');
                await open(page, 'native-compound-last-list-item', hadList, title);
                await cell.getByText('Only item.', {exact: true}).click();
                await page.getByRole('button', {name: 'Delete item', exact: true}).click();
                assert(await cell.evaluate(td => td.contains(td.ownerDocument.activeElement)
                    && td.ownerDocument.activeElement.isContentEditable));
                await page.keyboard.insertText('Ready now.');
                assertSaved('type a new paragraph immediately after deleting the last list item', writeField('Ready now.'), await save(page));
                await page.getByTitle('Undo (ctrl+Z)', {exact: true}).click();
                assertSaved('undo the typing and keep the field blank', original, await save(page));
                await page.getByTitle('Undo (ctrl+Z)', {exact: true}).click();
                assertSaved('undo the list deletion', hadList, await save(page));
            }
        }
    }

    async function insertBlocksInNativeCompoundCells(page) {
        for (const [format, separator, label, mark] of [['csv', ',', 'Bulleted list', '*'], ['tsv', '\t', 'Numbered list', '.']]) {
            const title = 'Add blocks inside a compound ' + format + ' cell';
            const body = '[format=' + format + ',cols="1,2a,1",options=header]\n|===\n'
                + ['Part', 'Instructions', 'Status'].join(separator) + '\n\n'
                + ['Valve', '"Check the ""mark""."', 'Retain status'].join(separator) + '\n'
                + ['Tail', '"Other field."', 'Done'].join(separator) + '\n|===\n\nOutside this table.  \n';
            const bytes = (source) => documentBytes(title, '', source, 'crlf');
            const field = (value) => bytes(body.replace('"Check the ""mark""."', '"' + value + '"'));
            const first = 'Check the ""mark"".';
            const paragraph = first + '\n\nConfirm ""manual"" settings.';
            const list = paragraph + '\n\n' + mark + ' First new item.\n' + mark + ' Second ""entry"".';
            const separate = list + '\n\n[]\n' + mark + ' A separate item.';
            await open(page, 'insert-blocks-in-native-compound-' + format, bytes(body), title);
            const table = preview(page).locator('table.tableblock');
            const insert = async (target, kind, value, newText) => {
                await table.getByText(target, {exact: true}).click();
                await page.getByRole('button', {name: 'Insert in table cell…', exact: true}).click();
                const form = page.getByRole('form', {name: 'Insert block', exact: true});
                const types = form.getByLabel('Block type', {exact: true});
                assert.deepEqual(await types.locator('option').allTextContents(), [
                    'Paragraph', 'Bulleted list', 'Numbered list', 'Note', 'Tip', 'Important', 'Caution',
                    'Warning', 'Quotation', 'Example', 'Collapsible block', 'Sidebar', 'Open block',
                ]);
                await types.selectOption({label: kind});
                await form.getByLabel(kind === 'Paragraph' ? 'Text' : 'Items, one per line', {exact: true}).fill(value);
                await form.getByRole('button', {name: 'Insert', exact: true}).click();
                const added = table.getByText(newText, {exact: true});
                await added.waitFor();
                assert(await added.evaluate(p => p.ownerDocument.activeElement === p && p.isContentEditable));
            };
            await insert('Check the "mark".', 'Paragraph', 'Confirm "manual" settings.', 'Confirm "manual" settings.');
            assertSaved('append a native compound paragraph without moving other fields', field(paragraph), await save(page));
            await insert('Confirm "manual" settings.', label, 'First new item.\nSecond "entry".', 'First new item.');
            assertSaved('append a native list with quoted text', field(list), await save(page));
            await insert('First new item.', label, 'A separate item.', 'A separate item.');
            assertSaved('append a distinct list without merging it with the previous one', field(separate), await save(page));
            await page.getByTitle('Undo (ctrl+Z)', {exact: true}).click();
            assertSaved('undo the second list as one insertion', field(list), await save(page));
            await open(page, 'reopen-appended-compound-blocks-' + format, field(separate), title);
            assert.equal(await table.locator('.content > :is(.ulist, .olist)').count(), 2);
            await table.getByText('Other field.', {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Check the "mark"\.[\s\S]*Confirm "manual" settings\.[\s\S]*First new item\.[\s\S]*Second "entry"\.[\s\S]*A separate item\.[\s\S]*Tail\s+Other field\.\s+Done/);
                if (format === 'tsv') {
                    assert.match(text, /1\. First new item\.[\s\S]*2\. Second "entry"\.[\s\S]*1\. A separate item\./);
                }
            }
        }
    }

    function structuredCellBytes(title, format) {
        const separator = format === "csv" ? "," : "\t";
        const row = (...fields) => fields.join(separator) + "\n";
        return payload => documentBytes(title, "", '[format=' + format + ',cols="1,3a,1",options=header]\n|===\n'
            + row("Part", "Instructions", "Status") + "\n"
            + row("Valve", '"' + payload.replaceAll('"', '""') + '"', "Keep status")
            + row("Tail", '"Other field."', "Done") + "|===\n\nOutside this table.  \n", "crlf");
    }

    async function insertStructuredCellBlocks(page, admonitions) {
        const types = admonitions
            ? ["Note", "Tip", "Important", "Caution", "Warning"].map(label =>
                [label, "[" + label.toUpperCase() + "]\n", "====", ".admonitionblock." + label.toLowerCase()])
            : [
                ["Quotation", '[quote,"Operator"]\n', "____", ".quoteblock"],
                ["Example", "", "====", ".exampleblock"],
                ["Collapsible block", "[%collapsible]\n", "====", "details"],
                ["Sidebar", "", "****", ".sidebarblock"],
                ["Open block", "", "--", ".openblock"],
            ];
        for (const format of ["csv", "tsv"]) {
            const title = "Structured " + format + " instructions";
            const bytes = structuredCellBytes(title, format);
            let payload = format === "csv" ? 'Check the "mark".' : "";
            await open(page, "structured-cell-" + format, bytes(payload), title);
            const table = preview(page).locator("table.tableblock");
            const cell = table.locator(":scope > tbody > tr").first().locator(":scope > td").nth(1);
            const form = page.getByRole("form", {name: "Insert block", exact: true});
            const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
            const redo = page.getByTitle("Redo (ctrl+shift+Z)", {exact: true});
            if (payload) await cell.getByText(payload, {exact: true}).click();
            else await cell.click();

            for (const [index, [kind, style, fence, wrapper]] of types.entries()) {
                const number = index + 1;
                const caption = "Check " + number;
                const text = "Keep part " + number + ".";
                const edited = "Retain part " + number + ".";
                const body = text + (index === 0 ? "\n\nInspect each label." : "");
                const initial = payload;
                await page.getByRole("button", {name: "Insert in table cell…", exact: true}).click();
                await form.getByLabel("Block type", {exact: true}).selectOption({label: kind});
                await form.getByLabel("Title", {exact: true}).fill(caption);
                if (kind === "Quotation") await form.getByLabel("Attribution", {exact: true}).fill("Operator");
                await form.getByLabel("Text", {exact: true}).fill(body);
                await form.getByRole("button", {name: "Insert", exact: true}).click();
                const paragraph = cell.locator(wrapper).getByText(text, {exact: true});
                await paragraph.waitFor();
                assert(await paragraph.evaluate(p => p.isContentEditable && p.ownerDocument.activeElement === p),
                    kind + " receives focus inside the selected cell");
                payload += (payload ? "\n\n" : "") + "." + caption + "\n" + style + fence + "\n" + body + "\n" + fence;
                assertSaved("insert " + kind + " with exact native quoting and CRLF", bytes(payload), await save(page));
                if (index === 0) {
                    await undo.click();
                    assertSaved("undo the first structured insertion", bytes(initial), await save(page));
                    await redo.click();
                    assertSaved("redo the insertion", bytes(payload), await save(page));
                }
                assert(await selectText(paragraph, "Keep", true));
                await page.keyboard.insertText("Retain");
                payload = payload.replace(text, edited);
                assertSaved("edit the new " + kind + " paragraph without losing its delimiters", bytes(payload), await save(page));
            }
            const saved = await save(page);
            await open(page, "reopen-structured-cell-" + format, saved, title);
            for (const [index, [kind, , , wrapper]] of types.entries()) {
                const container = cell.locator(wrapper);
                if (kind === "Collapsible block") {
                    await container.locator("summary").click();
                }
                const text = container.getByText("Retain part " + (index + 1) + ".", {exact: true});
                await text.waitFor();
                assert(await text.evaluate(p => p.isContentEditable), kind + " stays editable after reopening");
            }
            if (admonitions) {
                const second = cell.getByText("Inspect each label.", {exact: true});
                assert(await selectText(second, "Inspect", false));
                await page.keyboard.press("Enter");
                const split = payload.replace("Inspect each", "Inspect\n\neach");
                assertSaved("split a nested note paragraph", bytes(split), await save(page));
                const last = cell.getByText("each label.", {exact: true});
                // Home moves to the start of a visual line. The narrow note
                // can wrap, so position the caret before the first letter.
                assert(await selectText(last, "each", true));
                await page.keyboard.press("ArrowLeft");
                await page.keyboard.press("Backspace");
                payload = payload.replace("Inspect each", "Inspect\neach");
                assertSaved("rejoin only the note paragraphs", bytes(payload), await save(page));
            }
            await table.getByText("Keep status", {exact: true}).waitFor();
            await table.getByText("Other field.", {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page)).replace(/\s+/g, " ");
                for (let number = 1; number <= types.length; number++) {
                    assert(text.includes("Retain part " + number + "."), text);
                }
                assert.match(text, /Inspect each label\./);
                assert.match(text, /Tail Other field\. Done/);
                if (!admonitions) assert.match(text, /Operator/);
            }
        }
    }

    async function editCompactCellAdmonitions(page) {
        for (const format of ["csv", "tsv"]) {
            const title = "Compact " + format + " instructions";
            const bytes = structuredCellBytes(title, format);
            const word = format === "csv" ? '"threads"' : "threads";
            let payload = "Opening.\n\n.Handling\nNOTE:  Inspect the " + word + ".\n\n[TIP]\nCheck twice.\n\nWARNING: Keep clear.\n\nClosing.";
            const original = bytes(payload);
            await open(page, "compact-admonition-" + format, original, title);
            const table = preview(page).locator("table.tableblock");
            const note = table.locator(".admonitionblock.note td.content");
            const tip = table.locator(".admonitionblock.tip td.content");
            const warning = table.locator(".admonitionblock.warning td.content");
            assert(await selectText(note, word, true));
            await page.keyboard.insertText('"seal"');
            payload = payload.replace(word, '"seal"');
            assertSaved("keep the title and spaces after the compact note label", bytes(payload), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the note edit without leaving CSV escapes behind", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assert(await selectText(tip, "twice", true));
            await page.keyboard.insertText("again");
            payload = payload.replace("twice", "again");
            assert(await selectText(warning, "Keep", true));
            await page.keyboard.insertText("Stay");
            payload = payload.replace("Keep", "Stay");
            const saved = await save(page);
            assertSaved("preserve compact and styled labels as authored", bytes(payload), saved);
            await open(page, "reopen-compact-admonition-" + format, saved, title);
            await note.getByText("Handling", {exact: true}).waitFor();
            assert(await selectText(note, '"seal"', true));
            assert(await selectText(tip, "again", true));
            assert(await selectText(warning, "Stay", true));
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Handling[\s\S]*Inspect the "seal"\.[\s\S]*Check again\.[\s\S]*Stay clear\.[\s\S]*Closing\./);
            }
        }
    }

    async function editNativeCellTitles(page) {
        for (const format of ["csv", "tsv"]) {
            const title = "Rich " + format + " field titles";
            const bytes = structuredCellBytes(title, format);
            let payload = [
                format === "csv" ? 'Check "marks".' : "Check marks.",
                ".Notice\nNOTE: Keep this.",
                ".First example\n====\nInspect the label.\n====",
                ".Review\n****\nLook carefully.\n****",
                ".Step names\n* Verify the frame.\n* Return the frame.",
                ".Operator note\n[WARNING]\n====\nConfirm the reading.\n====",
            ].join("\n\n");
            await open(page, "native-cell-titles-" + format, bytes(payload), title);
            const table = preview(page).locator("table.tableblock");
            const edits = [
                [".admonitionblock.note td.content > .title", "Notice", 'Check "fit"'],
                [".sidebarblock .title", "Review", "Inspection"],
                [".ulist > .title", "Step names", "Frame checks"],
                [".admonitionblock.warning td.content > .title", "Operator note", "Operator check"],
                [".exampleblock > .title", "First example", "Setup guide"],
            ];
            let previous;
            for (const [selector, original, revised] of edits) {
                const heading = table.locator(selector);
                assert(await selectText(heading, original, true), selector + " is editable");
                await page.keyboard.insertText(revised);
                previous = payload;
                payload = payload.replace("." + original, "." + revised);
                assertSaved("edit only the authored text of " + original, bytes(payload), await save(page));
            }
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("restore the example title", bytes(previous), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            const saved = await save(page);
            assertSaved("redo the title edit without writing the generated caption", bytes(payload), saved);
            await open(page, "reopen-native-cell-titles-" + format, saved, title);
            const numbered = table.locator(".exampleblock > .title");
            assert.equal(await numbered.textContent(), "Example 1. Setup guide");
            assert.equal(await numbered.locator('[contenteditable="false"]').textContent(), "Example 1. ");
            for (const [selector, , revised] of edits) {
                assert(await selectText(table.locator(selector), revised, true));
            }
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Check "fit"[\s\S]*Setup guide[\s\S]*Inspection[\s\S]*Frame checks[\s\S]*Operator check/);
            }
        }
    }

    async function organizeNativeCompoundBlocks(page) {
        for (const format of ["csv", "tsv"]) {
            const title = "Organize " + format + " instructions";
            const bytes = structuredCellBytes(title, format);
            const first = 'Inspect the "threads".';
            const note = '.Handling\n[NOTE]\n====\nCheck the "label".\n====';
            const list = '* Keep first step.\n* Keep second step.';
            const original = bytes([first, note, list].join("\n\n"));
            const moved = bytes([note, first, list].join("\n\n"));
            const deleted = bytes([first, list].join("\n\n"));
            await open(page, "organize-native-cell-" + format, original, title);
            const table = preview(page).locator("table.tableblock");
            const perform = async action => {
                await table.getByText('Check the "label".', {exact: true}).click();
                const organizer = page.getByText("Organize cell blocks", {exact: true});
                if (!await organizer.evaluate(summary => summary.parentElement.open)) await organizer.click();
                await page.getByRole("group", {name: "Handling", exact: true})
                    .getByRole("button", {name: action, exact: true}).click();
            };
            await perform("Move up");
            assertSaved("move the titled note with its quoted text", moved, await save(page));
            await perform("Delete");
            assertSaved("delete the first block and only its separator", deleted, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the note deletion", moved, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            const saved = await save(page);
            assertSaved("redo the note deletion", deleted, saved);
            await open(page, "reopen-organized-native-cell-" + format, saved, title);
            assert.equal(await table.locator(".admonitionblock").count(), 0);
            assert(await selectText(table.getByText(first, {exact: true}), "threads", true));
            await table.getByText("Keep second step.", {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.doesNotMatch(text, /Handling|Check the "label"/);
                assert.match(text, /Inspect the "threads"\.[\s\S]*Keep second step\.[\s\S]*Tail\s+Other field\.\s+Done/);
            }
        }
    }

    async function splitJoinNativeCompoundParagraphs(page) {
        for (const [format, separator] of [['csv', ','], ['tsv', '\t']]) {
            const title = 'Split and join paragraphs in a compound ' + format + ' cell';
            const one = 'Inspect the ""valve"". *First* second.';
            const body = '[format=' + format + ',cols="1,2a,1",options=header]\n|===\n'
                + ['Part', 'Instructions', 'Status'].join(separator) + '\n\n'
                + ['Valve', '"' + one + '\n\n[.small]\nKeep this paragraph.\n\n* Keep this list."', 'Report'].join(separator) + '\n'
                + ['Tail', '"Other field."', 'Done'].join(separator) + '\n|===\n\nLeave this line.  \n';
            const bytes = (source) => documentBytes(title, '', source, 'crlf');
            const split = body.replace(one, 'Inspect the ""valve"". *First*\n\nsecond.');
            const typed = split.replace('\n\nsecond.', '\n\nTry the second.');
            const joined = split.replace('\n\nsecond.', '\nsecond.');
            const undo = page.getByTitle('Undo (ctrl+Z)', {exact: true});
            await open(page, 'native-cell-paragraph-boundaries-' + format, bytes(body), title);
            const table = preview(page).locator('table.tableblock');
            const initial = table.getByText('Inspect the "valve". First second.', {exact: true});
            await initial.click();
            assert(await selectText(initial, 'First', false));
            await page.keyboard.press('Enter');
            const second = table.getByText('second.', {exact: true});
            await second.waitFor({timeout: 3000});
            assert(await second.evaluate(p => p.ownerDocument.activeElement === p));
            await page.keyboard.insertText('Try the ');
            assertSaved('split the cell paragraph and type at the new start', bytes(typed), await save(page));
            await undo.click();
            assertSaved('undo typing without undoing Enter', bytes(split), await save(page));
            await undo.click();
            assertSaved('undo Enter in one step', bytes(body), await save(page));
            await open(page, 'reopen-split-native-compound-' + format, bytes(split), title);
            const first = table.getByText('Inspect the "valve". First', {exact: true});
            const protectedParagraph = table.getByText('Keep this paragraph.', {exact: true});
            await protectedParagraph.click();
            await page.keyboard.press('Home');
            await page.keyboard.press('Backspace');
            assertSaved('do not remove a separate paragraph role when joining', bytes(split), await save(page));

            await second.click();
            await page.keyboard.press('Home');
            await page.keyboard.press('Backspace');
            assertSaved('join at the start of the second paragraph', bytes(joined), await save(page));
            await undo.click();
            assertSaved('undo the Backspace join in one step', bytes(split), await save(page));

            await first.click();
            assert(await selectText(first, 'First', false));
            await page.keyboard.press('Delete');
            const merged = table.getByText('Inspect the "valve". First second.', {exact: true});
            await merged.waitFor();
            assert.equal(await merged.evaluate(p => {
                const document = p.ownerDocument;
                if (document.activeElement !== p) return null;
                const caret = document.getSelection().getRangeAt(0);
                const before = document.createRange();
                before.selectNodeContents(p);
                before.setEnd(caret.startContainer, caret.startOffset);
                return before.toString();
            }), 'Inspect the "valve". First');
            assertSaved('join at the end of the first paragraph', bytes(joined), await save(page));
            await open(page, 'reopen-joined-native-compound-' + format, bytes(joined), title);
            await merged.locator('strong').getByText('First', {exact: true}).waitFor();
            await table.getByText('Keep this list.', {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Inspect the "valve"\. First second\.[\s\S]*Keep this paragraph\.[\s\S]*Keep this list\.[\s\S]*Tail\s+Other field\.\s+Done/);
            }
        }
    }

    async function editPaddedNativeCompoundParagraphs(page) {
        for (const [format, separator] of [['csv', ','], ['tsv', '\t']]) {
            const title = 'Keep trailing blank space in a compound ' + format + ' cell';
            const body = '[format=' + format + ',cols="1,2a,1",options=header]\n|===\n'
                + ['Part', 'Instructions', 'Status'].join(separator) + '\n\n'
                + ['Valve', '"Inspect the ""valve"".  \nThen proceed.\n\nKeep this paragraph."', 'Report'].join(separator) + '\n'
                + ['Tail', '"Other field."', 'Done'].join(separator) + '\n|===\n\nLeave this line.  \n';
            const bytes = (source) => documentBytes(title, '', source, 'crlf');
            const original = bytes(body);
            const edit = bytes(body.replace('Then proceed.', 'Now proceed.'));
            await open(page, 'native-padded-cell-paragraph-' + format, original, title);
            const table = preview(page).locator('table.tableblock');
            const paragraph = table.locator('.content > .paragraph > p').filter({hasText: 'Then proceed.'});
            assert(await selectText(paragraph, 'Inspect', true), 'the words before the soft wrap are editable');
            await page.keyboard.insertText('Check');
            assertSaved('edit the first line and preserve both spaces before the wrap',
                bytes(body.replace('Inspect the', 'Check the')), await save(page));
            await page.getByTitle('Undo (ctrl+Z)', {exact: true}).click();
            assertSaved('restore the first line', original, await save(page));
            assert(await selectText(paragraph, 'Then', true), 'the paragraph with trailing space is editable');
            await page.keyboard.insertText('Now');
            assertSaved('edit the soft-wrapped text without stripping authored spaces', edit, await save(page));
            await page.getByTitle('Undo (ctrl+Z)', {exact: true}).click();
            assertSaved('undo the edit and preserve the original quoted field', original, await save(page));
            await open(page, 'reopen-native-padded-cell-paragraph-' + format, edit, title);
            await table.getByText('Keep this paragraph.', {exact: true}).waitFor();
            await table.getByText('Other field.', {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Inspect the "valve"\. Now proceed\.[\s\S]*Keep this paragraph\.[\s\S]*Tail\s+Other field\.\s+Done/);
            }
        }
    }

    async function moveMergedColumns(page) {
        const heading = "Merged table columns";
        const original = documentBytes(heading, "", '[cols="1,2,3,4",options=header]\n|===\n| North | East | South | West\n\n.2+| Vertical 2+| Related | Other\n| East only | South only | Keep\n|===\n', "crlf");
        const moved = documentBytes(heading, "", '[cols="2,3,1,4",options=header]\n|===\n| East | South | North | West\n\n2+| Related .2+| Vertical | Other\n| East only | South only | Keep\n|===\n', "crlf");
        await open(page, "move-merged-columns", original, heading);
        const table = preview(page).locator("table.tableblock");
        await table.getByText("Vertical", { exact: true }).click();
        await page.getByRole("button", { name: "Move column right", exact: true }).click();
        assertSaved("merged-column-move", moved, await save(page));
        const verify = async () => {
            assert.deepEqual(await table.locator("thead th").allTextContents(), ["East", "South", "North", "West"]);
            assert.equal(await table.getByRole("cell", { name: "Related", exact: true }).getAttribute("colspan"), "2");
            assert.equal(await table.getByRole("cell", { name: "Vertical", exact: true }).getAttribute("rowspan"), "2");
        };
        await verify();
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo-merged-column-move", original, await save(page));
        await open(page, "reopen-merged-columns", moved, heading);
        await verify();
    }

    async function duplicateSpannedColumns(page) {
        const title = "Duplicate linked columns";
        const before = [
            "| A | B | C | D | E",
            "| A1 2.2+^| *BC*   | D1   | E1",
            "| A2 | D2   | E2",
            "| A3 | B3 2+^| *CD*   | E3",
            "| End | XB | XC | XD | Keep",
        ];
        const after = [
            "| A | B | C | D | B | C | D | E",
            "| A1 2.2+^| *BC*   | D1   2.2+^| *BC*   | D1   | E1",
            "| A2 | D2   | D2   | E2",
            "| A3 | B3 2+^| *CD*   | B3 2+^| *CD*   | E3",
            "| End | XB | XC | XD | XB | XC | XD | Keep",
        ];
        const source = (rows, cols) => "Before.  \n\n[%header%footer,cols=\"" + cols + "\"]\n|===\n"
            + rows[0] + "\n\n" + rows.slice(1).join("\n") + "\n|===\n\nAfter.  \n";
        const bytes = (body) => documentBytes(title, "", body, "crlf");
        const body = source(before, "1,2,1,3,1");
        const copied = source(after, "1,2,1,3,2,1,3,1");
        const edited = copied.replace("| B3 2+^| *CD*   | E3", "| B3 2+^| *CE*   | E3");
        await open(page, "duplicate-closed-column-group", bytes(body), title);
        const table = preview(page).locator("table.tableblock");
        const below = table.getByRole("cell", {name: "D2", exact: true});
        await below.first().click();
        const duplicate = page.getByRole("button", {name: "Duplicate spanned columns", exact: true});
        await duplicate.click();
        assert(await below.nth(1).evaluate((element) => element.contains(element.ownerDocument.activeElement)),
            "focus follows the equivalent cell below the copied vertical span");
        assertSaved("repeat the column group and its exact cell specifiers", bytes(copied), await save(page));
        const widths = await table.locator("col").evaluateAll((cols) => cols.map((col) => col.style.width));
        assert.equal(widths.length, 8);
        assert.deepEqual(widths.slice(1, 4), widths.slice(4, 7));
        const spanning = table.getByRole("cell", {name: "BC", exact: true});
        assert.equal(await spanning.nth(1).getAttribute("colspan"), "2");
        assert.equal(await spanning.nth(1).getAttribute("rowspan"), "2");
        assert(await selectText(table.getByRole("cell", {name: "CD", exact: true}).nth(1), "CD", true));
        await page.keyboard.insertText("CE");
        assertSaved("editing the copy preserves the original and the horizontal span", bytes(edited), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo only the pasted text", bytes(copied), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the complete added column group", bytes(body), await save(page));
        await open(page, "reopen-duplicate-closed-column-group", bytes(edited), title);
        const changed = table.getByRole("cell", {name: "CE", exact: true});
        await changed.locator("strong").waitFor();
        assert.equal(await changed.getAttribute("colspan"), "2");
        assert.deepEqual(await table.locator("thead th").allTextContents(), ["A", "B", "C", "D", "B", "C", "D", "E"]);
        assert.deepEqual(await table.locator("tfoot td").allTextContents(), ["End", "XB", "XC", "XD", "XB", "XC", "XD", "Keep"]);
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /A\s+B\s+C\s+D\s+B\s+C\s+D\s+E/);
            assert.match(text, /A1\s+BC\s+D1\s+BC\s+D1\s+E1/);
            assert.match(text, /A2\s+D2\s+D2\s+E2/);
            assert.match(text, /A3\s+B3\s+CD\s+B3\s+CE\s+E3/);
            assert.match(text, /End\s+XB\s+XC\s+XD\s+XB\s+XC\s+XD\s+Keep/);
        }
        const anchored = bytes(body.replace("| D2", "| anchor:column-reading[]D2")
            .replace("| B3", "| xref:column-reading[B3]"));
        const anchoredCopy = bytes(copied
            .replace("| D2   | D2", "| anchor:column-reading[]D2   | anchor:column-reading-copy[]D2")
            .replace("| B3", "| xref:column-reading[B3]")
            .replace("| B3", "| xref:column-reading-copy[B3]"));
        await open(page, "preserve-an-anchor-inside-the-selected-columns", anchored, title);
        await table.locator("tbody > tr").nth(1).locator("td").nth(1).click();
        await duplicate.click();
        assertSaved("assign the copy its own target below a vertical span", anchoredCopy, await save(page));
        assert.equal(await table.locator("#column-reading").count(), 1);
        assert.equal(await table.locator("#column-reading-copy").count(), 1);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("restore the original table and destination in one undo", anchored, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        assertSaved("restore the copy of the spanned group with its links", anchoredCopy, await save(page));
        await open(page, "reopen-anchored-spanned-columns", anchoredCopy, title);
        const links = table.getByRole("link", {name: "B3", exact: true});
        assert.equal(await links.nth(0).getAttribute("href"), "#column-reading");
        assert.equal(await links.nth(1).getAttribute("href"), "#column-reading-copy");
        if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
            const report = pdfLinkReport(await renderPdf(page));
            for (const id of ["column-reading", "column-reading-copy"]) {
                assert(report.links.some(([, target, destination]) => target === id && destination === 0));
            }
        }
        assert.equal(await page.locator("textarea.source").isVisible(), false);
    }

    async function duplicateAnchoredColumn(page) {
        const title = "Independent reference columns";
        const body = 'Read <<reading,original>>.\n\n[%noheader,cols="1,2,1"]\n|===\n| A | anchor:reading[]Dial | [[reading-copy]]Existing\n| B | xref:reading[Check] | xref:reading[Outside]\n|===\n';
        const bytes = text => documentBytes(title, "", text, "crlf");
        const original = bytes(body);
        const revised = bytes(body.replace("1,2,1", "1,2,2,1")
            .replace("[]Dial", "[]Dial | anchor:reading-copy-2[]Dial")
            .replace("[Check]", "[Check] | xref:reading-copy-2[Check]"));
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock");
        const duplicate = page.getByRole("button", {name: "Duplicate column", exact: true});
        await open(page, "independent-column-anchors", original, title);
        assert.equal(await page.locator("textarea.source").isVisible(), false);
        await table.locator("tbody > tr").first().locator("td").nth(1).click();
        await duplicate.click();
        assertSaved("avoid an existing anchor and retarget only the copied link", revised, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the column and new identifiers together", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        assertSaved("restore the same new identifier", revised, await save(page));
        await open(page, "reopen-independent-column-anchors", revised, title);
        for (const [label, target, occurrence] of [
            ["original", "#reading", 0], ["Outside", "#reading", 0],
            ["Check", "#reading", 0], ["Check", "#reading-copy-2", 1],
        ]) {
            const link = canvas.getByRole("link", {name: label, exact: true}).nth(occurrence);
            assert.equal(await link.getAttribute("href"), target);
            assert.equal(await table.locator(target).count(), 1);
        }
        if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
            const {links} = pdfLinkReport(await renderPdf(page));
            assert.equal(links.filter(([, target]) => target === "reading").length, 3);
            assert.equal(links.filter(([, target]) => target === "reading-copy-2").length, 1);
        }
        const opaque = bytes(body.replace("anchor:reading[]", 'pass:[<a id="reading"></a>]'));
        await open(page, "protect-an-opaque-column-destination", opaque, title);
        await table.locator("tbody > tr").first().locator("td").nth(1).click();
        await duplicate.click();
        await page.getByText("This would duplicate the link target “reading”.", {exact: true}).waitFor();
        assertSaved("leave an unsupported destination intact", opaque, await save(page));
        assert.equal(await page.locator("textarea.source").isVisible(), false);
    }

    async function duplicateAnchoredData(page) {
        const title = "Measurements linked to the parts list";
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock");
        const tsv = '"[[inspection,First dial]]Bolt"\tNotes\n"<<inspection,Check>>"\txref:inspection[Outside]';
        for (const [format, action, body] of [
            ["csv", "Duplicate row", 'anchor:inspection[]Bolt,"<<inspection,Check>>"'],
            ["tsv", "Duplicate column", tsv],
            ["dsv", "Duplicate 2 rows", "[[inspection]]Bolt:Notes:Keep:<<inspection,Check>>"],
        ]) {
            const bytes = (rows, cols = "2*") => documentBytes(title, "",
                `Read xref:inspection[Original].\n\n[%noheader,cols=${cols},format=${format}]\n|===\n${rows}\n|===\n`, "crlf");
            const before = bytes(body);
            const after = format === "tsv"
                ? bytes(body.replace('Bolt"\t', 'Bolt"\t"[[inspection-copy,First dial]]Bolt"\t')
                    .replace('Check>>"\t', 'Check>>"\t"<<inspection-copy,Check>>"\t'), '"1,1,1"')
                : bytes(body + "\n" + body.replaceAll("inspection", "inspection-copy"));
            const filename = "bookmarked-records-" + format;
            await open(page, filename, before, title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await table.locator("tbody tr td").first().click();
            await page.getByRole("button", {name: action, exact: true}).click();
            assertSaved("keep quoted fields, record boundaries and references in " + format, after, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the duplicate and new bookmark together", before, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo the same bookmark", after, await save(page));
            await open(page, "reopen-" + filename, after, title);
            assert.equal(await canvas.getByRole("link", {name: "Original"}).getAttribute("href"), "#inspection");
            if (format === "tsv") {
                assert.equal(await table.getByRole("link", {name: "Outside"}).getAttribute("href"), "#inspection");
            }
            const checks = table.getByRole("link", {name: "Check", exact: true});
            for (const [index, id] of ["inspection", "inspection-copy"].entries()) {
                assert.equal(await table.locator("#" + id).count(), 1);
                assert.equal(await checks.nth(index).getAttribute("href"), "#" + id);
            }
            if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                const {links} = pdfLinkReport(await renderPdf(page));
                assert.equal(links.filter(([, target]) => target === "inspection").length, format === "tsv" ? 3 : 2);
                assert.equal(links.filter(([, target]) => target === "inspection-copy").length, 1);
            }
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        }
    }

    async function deleteSpannedColumn(page) {
        const heading = "Delete a column inside a span";
        const body = '[%header,cols="1,2,3,4"]\n|===\n| A | B | C | D\n2.2+| Joined | Keep | Right\n| Below | Continue\n| First | Remove | Third | Fourth\n|===\n';
        const original = documentBytes(heading, "", body, "crlf");
        const deleted = documentBytes(heading, "", body.replace('"1,2,3,4"', '"1,3,4"')
            .replace("| A | B | C", "| A  | C").replace("2.2+| Joined", ".2+| Joined")
            .replace("| First | Remove | Third", "| First  | Third"), "crlf");
        await open(page, "delete-spanned-column", original, heading);
        const table = preview(page).locator("table.tableblock");
        await table.getByRole("columnheader", { name: "B", exact: true }).click();
        await page.getByRole("button", { name: "Delete column", exact: true }).click();
        assertSaved("delete-column-intersecting-span", deleted, await save(page));
        const verify = async () => {
            assert.deepEqual(await table.locator("thead th").allTextContents(), ["A", "C", "D"]);
            const merged = table.getByRole("cell", { name: "Joined", exact: true });
            assert.equal(await merged.getAttribute("colspan"), null);
            assert.equal(await merged.getAttribute("rowspan"), "2");
            await table.getByRole("cell", { name: "Below", exact: true }).waitFor();
        };
        await verify();
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo-delete-spanned-column", original, await save(page));
        await open(page, "reopen-deleted-spanned-column", deleted, heading);
        await verify();
    }

    async function organizeMergedRows(page) {
        const heading = "Merged table rows";
        const original = documentBytes(heading, "", '[%header%footer,cols="1,2"]\n|===\n| H1 | H2\n\n.2+| Group | Start\n| End\n\n| Independent | Preserve\n\n| F1 | F2\n|===\n', "crlf");
        const moved = documentBytes(heading, "", '[%header%footer,cols="1,2"]\n|===\n| H1 | H2\n\n| Independent | Preserve\n\n.2+| Group | Start\n| End\n\n| F1 | F2\n|===\n', "crlf");
        await open(page, "move-merged-rows", original, heading);
        const table = preview(page).locator("table.tableblock");
        await table.getByText("End", { exact: true }).click();
        const selected = table.getByRole("cell", {name: "End", exact: true});
        await page.getByRole("button", { name: "Move row down", exact: true }).click();
        assert(await selected.evaluate((element) => element.contains(element.ownerDocument.activeElement)));
        assertSaved("merged-row-move", moved, await save(page));
        await table.locator("tbody tr").first().getByRole("cell", { name: "Independent", exact: true }).waitFor();
        await table.locator("tfoot").getByRole("cell", { name: "F1", exact: true }).waitFor();
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo-merged-row-move", original, await save(page));
        await open(page, "reopen-merged-rows", moved, heading);
        assert.equal(await table.getByRole("cell", { name: "Group", exact: true }).getAttribute("rowspan"), "2");
    }

    async function movePackedVerticalSpanGroups(page, shareLine = false) {
        const heading = shareLine ? "Sort adjacent groups in one source line" : "Sort grouped inspection rows";
        const upper = `2.2+^m| Alpha   | Open  | Close${shareLine ? "\u00a0" : " "}`;
        const lower = ".2+^| Beta | Load | Check | Store | Note";
        const separator = shareLine ? " \t  " : "\n  \n";
        const following = shareLine ? "   " : "\n\n";
        const tableSource = `[%header%footer,cols="2,1,1"]\n|====\n| Group | Step | State\n\n${upper}${separator}${lower}${following}| Tail | Shell | Wipe\n| End | Sign | Review\n|====\n`;
        const bytes = (body) => documentBytes(heading, "", `Before table.\n\n${body}\nAfter table.\n`, "crlf");
        const original = bytes(tableSource);
        const moved = bytes(tableSource.replace(`${upper}${separator}${lower}`, `${lower}${separator}${upper}`));
        await open(page, "open-packed-vertical-span-groups", original, heading);
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock");
        const alpha = table.getByRole("cell", {name: "Alpha", exact: true});
        const beta = table.getByRole("cell", {name: "Beta", exact: true});
        const selected = table.getByRole("cell", {name: "Close", exact: true});
        const active = (cell) => cell.evaluate((element) => element.contains(element.ownerDocument.activeElement));
        const widths = await table.locator(":scope > colgroup > col").evaluateAll((cols) => cols.map((col) => col.style.width));
        const originalPdf = shareLine && pdfPreview ? extractPdfText(await renderPdf(page)) : null;
        await selected.click();
        const down = page.getByRole("button", {name: "Move row down", exact: true});
        assert.equal(await down.count(), 1, "exact source boundaries allow the two groups to swap");
        await down.click();
        assert(await active(selected), "focus follows the selected second row of the moved group");
        await page.keyboard.press("Shift+Tab");
        assert(await active(table.getByRole("cell", {name: "Open", exact: true})));
        await page.keyboard.press("Tab");
        assert(await active(selected));
        assertSaved("swap only complete row groups and keep inter-group padding", moved, await save(page));

        await selected.click();
        await page.getByRole("button", {name: "Move row up", exact: true}).click();
        assert(await active(selected));
        assertSaved("move the same packed group back up", original, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the up move in one step", moved, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the down move in one step", original, await save(page));

        await open(page, "reopen-moved-packed-vertical-span-groups", moved, heading);
        assert.equal(await table.locator(":scope > tbody > tr").first().getByRole("cell", {name: "Beta", exact: true}).count(), 1);
        assert.equal(await alpha.getAttribute("rowspan"), "2");
        assert.equal(await alpha.getAttribute("colspan"), "2");
        assert.equal(await alpha.locator("code").textContent(), "Alpha");
        assert.equal(await beta.getAttribute("rowspan"), "2");
        assert.deepEqual(await table.locator(":scope > colgroup > col").evaluateAll((cols) => cols.map((col) => col.style.width)), widths);
        assert.deepEqual(await table.locator(":scope > thead th").allInnerTexts(), ["Group", "Step", "State"]);
        assert.deepEqual(await table.locator(":scope > tfoot td").allInnerTexts(), ["End", "Sign", "Review"]);
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Group\s+Step\s+State[\s\S]*Beta\s+Load\s+Check[\s\S]*Store\s+Note[\s\S]*Alpha\s+Open[\s\S]*Close[\s\S]*Tail\s+Shell\s+Wipe[\s\S]*End\s+Sign\s+Review/);
            assert.match(text, /Before table\.[\s\S]*After table\./);
            if (originalPdf !== null) {
                assert(originalPdf.indexOf("Alpha") < originalPdf.indexOf("Beta"));
                const placedRows = (pdf) => pdf.split("\n")
                    .filter((line) => /^\s*(?:Group|Alpha|Close|Beta|Store|Tail|End)\b/.test(line))
                    .sort();
                assert.deepEqual(placedRows(text), placedRows(originalPdf), "published cells keep their original columns and widths");
            }
        }
    }

    async function protectAmbiguousSharedLineRowGroup(page) {
        const heading = "Keep a group without a movable boundary";
        const source = '[%header%footer,cols="2,1,1"]\n|====\n| Group | Step | State\n\n2.2+^m| Alpha   | Open  | Close\u00a0| Beta .2+^| Held | Check | Store | Note\n\n| Tail | Shell | Wipe\n| End | Sign | Review\n|====\n';
        const original = documentBytes(heading, "", source, "crlf");
        await open(page, "protect-packed-group-without-a-boundary", original, heading);
        const table = preview(page).locator("table.tableblock");
        const alpha = table.getByRole("cell", {name: "Alpha", exact: true});
        assert.equal(await alpha.getAttribute("rowspan"), "2");
        assert.equal(await table.getByRole("cell", {name: "Held", exact: true}).getAttribute("rowspan"), "2");
        await table.getByRole("cell", {name: "Close", exact: true}).click();
        assert.equal(await page.getByRole("button", {name: "Move row down", exact: true}).count(), 0,
            "the original boundary would turn a moved span marker into cell text");
        assertSaved("keep a nonbreaking space and both authored spans exactly", original, await save(page));
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Alpha\s+Open[\s\S]*Close[\s\S]*Beta\s+Held\s+Check[\s\S]*Store\s+Note[\s\S]*Tail\s+Shell\s+Wipe[\s\S]*End\s+Sign\s+Review/);
        }
    }

    async function editSpannedRows(page) {
        const heading = "Insert and delete spanned rows";
        const body = '[%header%footer,cols="1,2"]\n|===\n| H1 | H2\n\n.2+| Group | Start\n| End\n\n| Independent | Preserve\n\n| F1 | F2\n|===\n';
        const original = documentBytes(heading, "", body, "crlf");
        await open(page, "edit-spanned-rows", original, heading);
        const table = preview(page).locator("table.tableblock");
        await table.getByRole("cell", { name: "Start", exact: true }).click();
        await page.getByRole("button", { name: "Insert row after", exact: true }).click();
        const group = table.getByRole("cell", { name: "Group", exact: true });
        await table.locator('tbody td[rowspan="3"]').getByText("Group", { exact: true }).waitFor();
        const inserted = documentBytes(heading, "", body.replace(".2+| Group | Start\n", ".3+| Group | Start\n|\n"), "crlf");
        assertSaved("insert-row-inside-span", inserted, await save(page));

        const empty = table.locator("tbody tr").nth(1).locator("td");
        await empty.click();
        await page.getByRole("button", { name: "Delete row", exact: true }).click();
        assertSaved("delete-inserted-row", original, await save(page));

        await table.getByRole("cell", { name: "Start", exact: true }).click();
        await page.getByRole("button", { name: "Delete row", exact: true }).click();
        const deleted = documentBytes(heading, "", body.replace(".2+| Group | Start\n| End", "| Group | End"), "crlf");
        assertSaved("delete-row-containing-span-anchor", deleted, await save(page));
        assert.equal(await group.getAttribute("rowspan"), null);
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo-spanned-row-delete", original, await save(page));
        await open(page, "reopen-deleted-spanned-row", deleted, heading);
        await table.locator("tbody tr").first().getByRole("cell", { name: "Group", exact: true }).waitFor();
        await table.locator("tfoot").getByRole("cell", { name: "F1", exact: true }).waitFor();
    }

    async function editCompoundCell(page) {
        const heading = "Compound table cell";
        const body = '[cols="1,1"]\n|===\na| First *word*.\n\n====\nDeep paragraph.\n\n* Keep this list.\n====\n\n| Adjacent cell\n|===\n\nOutside paragraph.\n';
        const original = documentBytes(heading, "", body, "crlf");
        const firstEdit = documentBytes(heading, "", body.replace("*word*", "*change*"), "crlf");
        const secondEdit = documentBytes(heading, "", body.replace("*word*", "*change*").replace("Deep paragraph.", "Deep \\| paragraph."), "crlf");
        await open(page, "compound-cell", original, heading);
        const table = preview(page).locator("table.tableblock");
        const first = table.getByText("First word.", { exact: true });
        assert(await selectText(first, "word", true));
        await page.keyboard.insertText("change");
        assertSaved("edit-prefix-line", firstEdit, await save(page));
        await open(page, "reopen-cell-after-prefix-edit", firstEdit, heading);

        const deep = table.getByText("Deep paragraph.", { exact: true });
        assert(await selectText(deep, "Deep", false));
        await page.keyboard.insertText(" |");
        await page.keyboard.press("Control+z");
        assertSaved("immediate-undo-of-compound-cell-edit", firstEdit, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        assertSaved("redo-compound-cell-edit", secondEdit, await save(page));
        await open(page, "reopen-compound-cell", secondEdit, heading);
        const reopened = table.getByText("Deep | paragraph.", { exact: true });
        assert(await selectText(reopened, "paragraph", false), "the reopened paragraph must still be editable");
        await page.keyboard.insertText(" revised");
        const thirdEdit = Buffer.from(secondEdit.toString().replace("Deep \\| paragraph.", "Deep \\| paragraph revised."));
        assertSaved("edit-reopened-cell-paragraph", thirdEdit, await save(page));
        await table.getByText("Keep this list.", { exact: true }).waitFor();
        await table.getByRole("cell", { name: "Adjacent cell", exact: true }).waitFor();
        await preview(page).getByText("Outside paragraph.", { exact: true }).waitFor();
    }

    async function authorBlocksInCell(page) {
        const heading = "Compose in a table cell";
        const body = '[cols="1,1"]\n|===\n| Start | Adjacent cell\n|===\n\nOutside paragraph.\n';
        const original = documentBytes(heading, "", body, "crlf");
        await open(page, "author-table-cell", original, heading);
        const table = preview(page).locator("table.tableblock").first();
        const start = table.getByText("Start", { exact: true });
        await start.click();
        await page.getByRole("button", { name: "Cell properties", exact: true }).click();
        const properties = page.getByRole("form", { name: "Cell properties", exact: true });
        await properties.getByLabel("Cell style", { exact: true }).selectOption("asciidoc");
        await properties.getByRole("button", { name: "Apply cell properties", exact: true }).click();

        const insert = page.getByRole("form", { name: "Insert block", exact: true });
        async function openCatalog(label) {
            await start.click();
            await page.getByRole("button", { name: "Insert in table cell…", exact: true }).click();
            await insert.getByText("At the end of the selected table cell", { exact: true }).waitFor();
            await insert.getByLabel("Block type", { exact: true }).selectOption({ label });
        }
        await openCatalog("Bulleted list");
        await insert.getByLabel("Items, one per line", { exact: true }).fill("First entry\nSecond entry");
        await insert.getByRole("button", { name: "Insert", exact: true }).click();
        await table.getByText("Second entry", { exact: true }).waitFor();
        const listed = await save(page);
        assertSaved("insert-list-inside-cell", documentBytes(heading, "", body.replace(
            "| Start", "a| Start\n\n* First entry\n* Second entry\n",
        ), "crlf"), listed);

        await openCatalog("Table");
        await insert.getByLabel("Body rows", { exact: true }).fill("1");
        await insert.getByRole("button", { name: "Insert", exact: true }).click();
        const nested = table.locator("table.tableblock");
        await nested.getByRole("columnheader", { name: "Column 1", exact: true }).waitFor();
        const authored = await save(page);
        assert.match(authored.toString(), /\r\n!===\r\n! Column 1 ! Column 2/);
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo-nested-table-insertion", listed, await save(page));
        await open(page, "reopen-authored-table-cell", authored, heading);

        await nested.locator("tbody td").first().click();
        await page.keyboard.insertText("Detail");
        await nested.getByRole("cell", { name: "Detail", exact: true }).waitFor();
        const edited = await save(page);
        assert.match(edited.toString(), /\r\n! *Detail *!/);
        await open(page, "reopen-edited-nested-table", edited, heading);
        await nested.getByRole("cell", { name: "Detail", exact: true }).waitFor();
        await table.getByText("Adjacent cell", { exact: true }).waitFor();
        await preview(page).getByText("Outside paragraph.", { exact: true }).waitFor();
    }

    async function verifyRepeatingTableHeaders(page) {
        const heading = "Paged parts table";
        const introduction = "Inspect the parts below.";
        await page.getByRole("button", { name: "New document", exact: true }).click();
        const document = page.getByRole("form", { name: "Document settings", exact: true });
        const template = process.env.PDF_TABLE_TEMPLATE;
        if (template) await document.getByRole("combobox", { name: "Template", exact: true }).selectOption({ label: template });
        await document.getByRole("textbox", { name: "Title", exact: true }).fill(heading);
        await document.getByRole("button", { name: "Create document", exact: true }).click();
        await preview(page).getByRole("heading", { level: 1, name: heading, exact: true }).waitFor();
        await page.keyboard.insertText(introduction);
        await preview(page).getByText(introduction, { exact: true }).click();
        await chooseCommand(page, "insert", "Insert block…");
        const catalog = page.getByRole("form", { name: "Insert block", exact: true });
        await catalog.getByLabel("Block type", { exact: true }).selectOption({ label: "Table" });
        await catalog.getByLabel("Table data", { exact: true }).selectOption("csv");
        await catalog.getByLabel("First row contains headings", { exact: true }).uncheck();
        const ids = Array.from({ length: 92 }, (_, index) => `PART${String(index + 1).padStart(3, "0")}`);
        await catalog.getByLabel("Paste table data", { exact: true }).fill([
            "Part Identifier,Inspection Status",
            ...ids.map((id) => `${id},Ready for inspection`),
            "Summary,All complete",
        ].join("\n"));
        await catalog.getByRole("button", { name: "Insert", exact: true }).click();

        const table = preview(page).locator("table.tableblock");
        const pdfText = (pdf, format) => extractPdfText(pdf, [format]);
        const firstColumnX = (pdf) => {
            const result = pdfText(pdf, "-bbox").match(/<word xMin="([\d.]+)"[^>]*>Part<\/word>/);
            assert(result, "PDF text positions did not include the first column");
            return Number(result[1]);
        };
        await table.getByRole("cell", { name: "Part Identifier", exact: true }).waitFor();
        const initial = await save(page);
        const originalX = firstColumnX(await renderPdf(page));
        await table.getByRole("cell", { name: "Part Identifier", exact: true }).click();
        await page.getByRole("button", { name: "Table properties", exact: true }).click();
        const properties = page.getByRole("form", { name: "Table properties", exact: true });
        await properties.getByLabel("Caption", { exact: true }).fill("Inspection sample");
        await properties.getByLabel("Header row", { exact: true }).check();
        await properties.getByLabel("Footer row", { exact: true }).check();
        await properties.getByLabel("Row shading", { exact: true }).selectOption("even");
        await properties.getByText("Table layout", { exact: true }).click();
        await properties.getByLabel("Frame", { exact: true }).selectOption("ends");
        await properties.getByLabel("Grid", { exact: true }).selectOption("rows");
        await properties.getByLabel("Table alignment", { exact: true }).selectOption("right");
        await properties.getByLabel("Table width (%)", { exact: true }).fill("68");
        await properties.getByLabel("Customize caption prefix", { exact: true }).check();
        await properties.getByLabel("Caption prefix", { exact: true }).fill("Register ");
        await properties.getByText("Column layout", { exact: true }).click();
        await properties.getByLabel("Column 1 width", { exact: true }).fill("2");
        await properties.getByRole("button", { name: "Apply table properties", exact: true }).click();
        await table.getByRole("columnheader", { name: "Part Identifier", exact: true }).waitFor();
        await table.locator("tfoot").getByRole("cell", { name: "Summary", exact: true }).waitFor();
        assert.match(await table.getAttribute("class"), /\bframe-ends\b/);
        assert.match(await table.getAttribute("class"), /\bgrid-rows\b/);
        assert.match(await table.getAttribute("class"), /\bstripes-even\b/);
        assert.match(await table.getAttribute("style"), /width:\s*68%/);
        const styled = await save(page);
        const data = (source) => source.toString().split("|===")[1];
        assert.equal(data(styled), data(initial), "formatting changed imported data bytes");

        const pdf = await renderPdf(page);
        assert(firstColumnX(pdf) - originalX > 80, "the right-aligned table did not shift on the published PDF page");
        const text = pdfText(pdf, "-layout");
        const tablePages = text.split("\f").filter((page) => /\bPART[0-9]{3}\b/.test(page));
        assert(tablePages.length > 1, "the fixture did not cross a PDF page boundary");
        for (const [index, page] of tablePages.entries()) {
            assert.match(page, /Part Identifier\s+Inspection Status/, `missing table header on table page ${index + 1}`);
        }
        assert.deepEqual(tablePages.flatMap((page) => page.match(/\bPART[0-9]{3}\b/g)), ids);
        assert.match(tablePages[0], /Register\s+Inspection sample/);
        assert.deepEqual(tablePages.map((page) => /Summary\s+All complete/.test(page)), Array.from({ length: tablePages.length }, (_, index) => index === tablePages.length - 1));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("Undo table layout and footer", initial, await save(page));
        await open(page, "reopen-styled-paged-table", styled, heading);
        await table.getByRole("columnheader", { name: "Part Identifier", exact: true }).waitFor();
        await table.locator("tfoot").getByRole("cell", { name: "Summary", exact: true }).waitFor();
        await table.getByRole("cell", { name: ids.at(-1), exact: true }).waitFor();
        console.log(`Verified ${ids.length} table rows, caption, alignment, repeating headers, and final-page footer across ${tablePages.length} published PDF pages${template ? ` using the ${template} template` : ""}.`);
    }

    async function organizeBlocksInCell(page) {
        const heading = "Organize rich cell blocks";
        const first = "First paragraph.";
        const example = ".Example title\n[.sample]\n====\nKeep this text.\n====";
        const list = ".List title\n* First list item\n* Second list item";
        const body = `[cols="1,1",separator=¦]\n|===\na¦ ${first}\n\n${example}\n\n${list}\n\n¦ Adjacent cell\n|===\n`;
        const original = documentBytes(heading, "", body, "crlf");
        await open(page, "organize-cell-blocks", original, heading);
        const cell = preview(page).locator("table.tableblock tbody td").first();
        const organizer = page.getByText("Organize cell blocks", { exact: true });
        const perform = async (label, action) => {
            await cell.getByText(first, { exact: true }).click();
            const before = await cell.boundingBox();
            if (!(await organizer.evaluate(summary => summary.parentElement.open))) {
                await organizer.click();
            }
            assert.deepEqual(await cell.boundingBox(), before, "cell controls moved the rendered page");
            await page.getByRole("group", { name: label, exact: true }).getByRole("button", { name: action, exact: true }).click();
        };

        await perform("Example title", "Move down");
        const movedBody = body.replace(`${example}\n\n${list}`, `${list}\n\n${example}`);
        const moved = documentBytes(heading, "", movedBody, "crlf");
        assertSaved("Move cell block below its sibling", moved, await save(page));
        assert.deepEqual(await cell.locator(".ulist > .title, .exampleblock > .title").allTextContents(), ["List title", "Example 1. Example title"]);
        await perform("Example title", "Delete");
        const deleted = documentBytes(heading, "", movedBody.replace(`\n\n${example}`, ""), "crlf");
        assertSaved("Delete only the selected cell block", deleted, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("Undo removal of cell block", moved, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        assertSaved("Redo removal of cell block", deleted, await save(page));
        await open(page, "reopen-organized-cell-blocks", deleted, heading);
        await cell.getByText("List title", { exact: true }).waitFor();
        await preview(page).getByRole("cell", { name: "Adjacent cell", exact: true }).waitFor();
        assert.equal(await cell.getByText("Keep this text.", { exact: true }).count(), 0);
    }

    async function duplicateIndependentColumns(page) {
        const title = "Independent measurements";
        const formats = [
            ["psv", "| Part | Check | Status", "| Valve | *Gauge* | Pass\n| Bolt | Inspect | Keep", "| End | Done | Sign"],
            ["csv", "Part,Check,Status", 'Valve,"*Gauge*"\nPass,Bolt,"Inspect, label",Keep', "End,Done,Sign"],
            ["tsv", "Part\tCheck\tStatus", 'Valve\t"*Gauge*"\tPass\tBolt\t"Inspect ""label"""\tKeep\t\t ', "End\tDone\tSign"],
            ["dsv", "Part::Check::Status", "Valve::*Gauge*::Pass::Bolt\nInspect\\:: label::Keep", "End::Done::Sign"],
        ];
        for (const [format, header, rows, footer] of formats) {
            const attrs = format === "psv" ? "" : format === "dsv" ? "format=dsv,separator=::," : `format=${format},`;
            const source = `Before.  \n\n[${attrs}cols="1,2,1",options="header,footer"]\n|===\n${header}\n${rows}\n${footer}\n|===\n\nAfter.  \n`;
            const separator = {psv: " | ", csv: ",", tsv: "\t", dsv: "::"}[format];
            const gauge = ["csv", "tsv"].includes(format) ? '"*Gauge*"' : "*Gauge*";
            const check = {psv: "Inspect", csv: '"Inspect, label"', tsv: '"Inspect ""label"""', dsv: "Inspect\\:: label"}[format];
            const copied = ["Check", gauge, check, "Done"].reduce((result, value) =>
                result.replace(value, value + separator + value), source.replace('cols="1,2,1"', 'cols="1,2,2,1"'));
            const edited = copied.replace(gauge + separator + gauge, gauge + separator + gauge.replace("Gauge", "Scale"));
            const bytes = text => documentBytes(title, "", text, "crlf");
            const table = preview(page).locator("table.tableblock");
            const gauges = table.getByRole("cell", {name: "Gauge", exact: true});
            await open(page, "duplicate-independent-column-" + format, bytes(source), title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await gauges.first().click();
            await page.getByRole("button", {name: "Duplicate column", exact: true}).click();
            assert(await gauges.nth(1).evaluate(cell => cell.contains(cell.ownerDocument.activeElement)));
            assertSaved("copy the complete column with the existing records, style and width", bytes(copied), await save(page));
            const widths = await table.locator("col").evaluateAll(cols => cols.map(col => col.style.width));
            assert.equal(widths.length, 4);
            assert.equal(widths[1], widths[2]);
            assert(await selectText(gauges.nth(1), "Gauge", true));
            await page.keyboard.insertText("Scale");
            const saved = await save(page);
            assertSaved("edit just the copied field in " + format, bytes(edited), saved);
            const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
            await undo.click();
            assertSaved("undo typing only", bytes(copied), await save(page));
            await undo.click();
            assertSaved("undo column duplication", bytes(source), await save(page));
            await open(page, "reopen-independent-column-" + format, saved, title);
            await table.getByRole("cell", {name: "Scale", exact: true}).locator("strong").waitFor();
            assert.equal(await gauges.count(), 1);
            assert.deepEqual(await table.locator("thead th").allTextContents(), ["Part", "Check", "Check", "Status"]);
            assert.deepEqual(await table.locator("tfoot td").allTextContents(), ["End", "Done", "Done", "Sign"]);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Check\s+Check\s+Status[\s\S]*Valve\s+Gauge\s+Scale\s+Pass/);
                assert.match(text, /End\s+Done\s+Done\s+Sign/);
            }
        }
    }

    async function duplicateConnectedDataRows(page) {
        const title = "Nested inspection records";
        const prefix = 'Before table.\n\n[cols="3a,1",options=noheader]\n|===\n| Inner introduction.\n\n.Nested records\n[format=csv,cols="1,2,1",separator=::,options="header,footer"]\n!====\nPart::Notes::Action\n';
        const group = '*Bracket*::"Keep ! ""label"""\nCheck twice::Washer::No change::Pack\n';
        const suffix = '\nPump::Fit pipe::Inspect\nEnd::Complete::Sign off\n!====\n\nInner conclusion.\n\n| Keep outer neighbor.\n|===\n\nAfter table.\n';
        const bytes = records => documentBytes(title, "", prefix + records + suffix, "crlf");
        const before = bytes(group);
        const duplicated = bytes(group + group);
        const edited = bytes(group + group.replace("Pack", "Hold"));
        const canvas = preview(page);
        const nested = canvas.locator("table.tableblock table.tableblock");
        const pack = nested.getByRole("cell", {name: "Pack", exact: true});
        await open(page, "duplicate-connected-inventory-rows", before, title);
        assert.equal(await page.locator("textarea.source").isVisible(), false);
        await pack.first().click();
        await page.getByRole("button", {name: "Duplicate 2 rows", exact: true}).click();
        assert(await pack.nth(1).evaluate(cell => cell.contains(cell.ownerDocument.activeElement)));
        assertSaved("duplicate the exact records, leaving the following blank gap in place", duplicated, await save(page));
        assert(await selectText(pack.nth(1), "Pack", true));
        await page.keyboard.insertText("Hold");
        const saved = await save(page);
        assertSaved("edit the matching field in the copied group", edited, saved);
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        await undo.click();
        assertSaved("undo typing in the copied record", duplicated, await save(page));
        await undo.click();
        assertSaved("undo the complete group", before, await save(page));
        await open(page, "reopen-connected-inventory-rows", saved, title);
        await nested.getByRole("cell", {name: "Hold", exact: true}).waitFor();
        assert.equal(await pack.count(), 1);
        assert.equal(await nested.locator(":scope > tbody > tr").count(), 5);
        await canvas.getByText("Keep outer neighbor.", {exact: true}).waitFor();
        assert.equal(await page.locator("textarea.source").isVisible(), false);
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Bracket[\s\S]*Washer\s+No change\s+Pack[\s\S]*Bracket[\s\S]*Washer\s+No change\s+Hold[\s\S]*Pump\s+Fit pipe\s+Inspect/);
        }
    }

    async function editAndMoveMixedRows(page) {
        const title = "Bench procedures";
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock");
        const cell = name => table.getByRole("cell", {name, exact: true});
        for (const [format, sep] of [["csv", ","], ["tsv", "\t"]]) {
            const first = `*Valve*${sep}"Read the ""scale"".\n\n* First step.\n* Next step."${sep}Test\n`;
            const second = `Pin${sep}"Other field."${sep}Keep\n`;
            const bytes = rows => documentBytes(title, "",
                `[format=${format},cols="1,2a,1",options=header]\n|===\nPart${sep}Details${sep}Action\n\n${rows}|===\n\nAfter table.  \n`, "crlf");
            const original = bytes(first + second);
            const renamed = first.replace("Valve", "Meter");
            const moved = bytes(second + renamed);
            const revised = bytes(second + renamed.replace("Next step.", "Last step."));
            await open(page, "mixed-table-" + format, original, title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            assert(await selectText(cell("Valve"), "Valve", true), "simple formatted neighbors are editable");
            await page.keyboard.insertText("Meter");
            assertSaved("edit ordinary text and preserve the multiline field", bytes(renamed + second), await save(page));
            await cell("Test").click();
            await page.getByRole("button", {name: "Move row down", exact: true}).click();
            assert(await cell("Test").evaluate(element => element.contains(element.ownerDocument.activeElement)));
            assertSaved("move an entire row with its escaped quotes and nested list", moved, await save(page));
            const step = table.locator(".ulist li > p").filter({hasText: "Next step."});
            assert(await selectText(step, "Next", true), "the quoted list remains editable at its new position");
            await page.keyboard.insertText("Last");
            const saved = await save(page);
            assertSaved("the list edit affects only the moved record", revised, saved);
            const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
            await undo.click();
            assertSaved("undo the nested edit", moved, await save(page));
            await undo.click();
            assertSaved("undo the move", bytes(renamed + second), await save(page));
            await undo.click();
            assertSaved("undo the label edit", original, await save(page));
            await open(page, "reopen-mixed-table-" + format, saved, title);
            await cell("Meter").locator("strong").waitFor();
            await table.getByText("Last step.", {exact: true}).waitFor();
            assertSaved("reopen the moved and edited records", revised, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Pin\s+Other field\.\s+Keep[\s\S]*Meter\s+Read the "scale"\.\s+Test[\s\S]*First step\.[\s\S]*Last step\./);
            }
        }
    }

    async function duplicateOwnedTableRows(page) {
        const formats = [
            ["PSV", '[%header%footer,cols="2,1,1"]', '| Part | Measure | Notes', '2+| *Bolt*   | Inspect \\| cover  ', '| Spare | Two | Keep', '| End | Sign | Review'],
            ["CSV", '[%header%footer,cols="2*",format=csv]', 'Part,Notes', '"*Bolt*", "Inspect, cover"  ', 'Spare,Keep', 'End,Review'],
            ["TSV", '[%header%footer,cols="2*",format=tsv]', 'Part\tNotes', '"*Bolt*"\t"Inspect\tcover"  ', 'Spare\tKeep', 'End\tReview'],
            ["DSV", '[%header%footer,cols="2*",format=dsv,separator="::"]', 'Part::Notes', '*Bolt*  ::Inspect\\::cover  ', 'Spare::Keep', 'End::Review'],
            ["shared CSV", '[%header%footer,cols="2*",format=csv]', 'Part,Notes', '"*Bolt*","Inspect, cover"', 'Spare,Keep', 'End,Review', ','],
        ];
        for (const [format, metadata, header, row, next, footer, rowSeparator = "\n"] of formats) {
            const heading = `Duplicate a ${format} row`;
            const body = `Before.  \n\n${metadata}\n|===\n${header}\n\n${row}${rowSeparator}${next}\n${footer}\n|===\n\nAfter.  \n`;
            const bytes = (source) => documentBytes(heading, "", source, "crlf");
            const original = bytes(body);
            await open(page, `duplicate-${format}-row`, original, heading);
            const canvas = preview(page);
            const cells = canvas.getByRole("cell", {name: "Bolt", exact: true});
            await cells.first().click();
            const duplicate = page.getByRole("button", {name: "Duplicate row", exact: true});
            if (format === "PSV") {
                await duplicate.focus();
                await page.keyboard.press("Enter");
            } else {
                await duplicate.click();
            }
            assert(await cells.nth(1).evaluate((element) => element.contains(element.ownerDocument.activeElement)),
                `the ${format} duplicate receives focus`);
            const duplicated = body.replace(`${row}${rowSeparator}`, `${row}\n${row}\n`);
            assertSaved(`duplicate only the owned ${format} row`, bytes(duplicated), await save(page));
            assert(await selectText(cells.nth(1), "Bolt", true));
            await page.keyboard.insertText("Clamp");
            const changed = body.replace(`${row}${rowSeparator}`, `${row}\n${row.replace("*Bolt*", "*Clamp*")}\n`);
            assertSaved(`type in only the copied ${format} row`, bytes(changed), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved(`undo typing in the copied ${format} row`, bytes(duplicated), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved(`undo the entire duplicate ${format} row`, original, await save(page));
            await open(page, `reopen-duplicate-${format}-row`, bytes(changed), heading);
            await canvas.getByRole("cell", {name: "Clamp", exact: true}).locator("strong").waitFor();
            await canvas.getByRole("columnheader", {name: "Part", exact: true}).waitFor();
            await canvas.locator("tfoot").getByRole("cell", {name: "End", exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+.*\n[\s\S]*Bolt\s+Inspect.*\n[\s\S]*Clamp\s+Inspect.*\n[\s\S]*Spare[\s\S]*End/);
            }
        }
    }

    async function duplicateClosedRowspanGroup(page) {
        const title = "Duplicate connected table rows";
        const group = '.2+^| *Frame*   | Technician | Opening \\| cover  \n.2+| *Clamp*    | Middle\n| Signed      | Finish  \n';
        const body = `Before.  \n\n[%header%footer,cols="2,1,1"]\n|===\n| Stage | Owner | Status\n\n${group}\n| Next | Keeper | Spare\n| End | Sign | Review\n|===\n\nAfter.  \n`;
        const bytes = (source) => documentBytes(title, "", source, "crlf");
        const original = bytes(body);
        await open(page, "duplicate-a-closed-rowspan-group", original, title);
        const canvas = preview(page);
        const finishes = canvas.getByRole("cell", {name: "Finish", exact: true});
        await finishes.first().click();
        assert.equal(await page.getByRole("button", {name: "Duplicate row", exact: true}).count(), 0);
        await page.getByRole("button", {name: "Duplicate spanned rows", exact: true}).click();
        assert(await finishes.nth(1).evaluate((element) => element.contains(element.ownerDocument.activeElement)),
            "focus stays on the corresponding descendant cell in the copied group");
        const duplicated = body.replace(group, group.repeat(2));
        assertSaved("copy only the complete group", bytes(duplicated), await save(page));
        const clamps = canvas.getByRole("cell", {name: "Clamp", exact: true});
        assert.equal(await clamps.nth(1).getAttribute("rowspan"), "2");
        assert(await selectText(clamps.nth(1), "Clamp", true));
        await page.keyboard.insertText("Latch");
        const updated = body.replace(group, group + group.replace("*Clamp*", "*Latch*"));
        assertSaved("only the selected spanning label in the copy changes", bytes(updated), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the duplicate's text edit", bytes(duplicated), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo all three copied rows as one edit", original, await save(page));
        await open(page, "reopen-duplicate-rowspan-group", bytes(updated), title);
        const latch = canvas.getByRole("cell", {name: "Latch", exact: true});
        await latch.locator("strong").waitFor();
        assert.equal(await latch.getAttribute("rowspan"), "2");
        assert.equal(await clamps.first().getAttribute("rowspan"), "2");
        assert.equal(await canvas.getByRole("cell", {name: "Frame", exact: true}).count(), 2);
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Frame\s+Technician\s+Opening \| cover\n[\s\S]*Clamp\s+Middle\n[\s\S]*Signed\s+Finish\n[\s\S]*Frame\s+Technician\s+Opening \| cover\n[\s\S]*Latch\s+Middle\n[\s\S]*Signed\s+Finish\n[\s\S]*Next\s+Keeper\s+Spare\n[\s\S]*End\s+Sign\s+Review/);
        }
        const anchored = bytes(body.replace(".2+| *Clamp*", '.2+| pass:[<a id="clamp"></a>]*Clamp*'));
        await open(page, "preserve-the-anchor-inside-a-rowspan-group", anchored, title);
        await finishes.first().click();
        await page.getByRole("button", {name: "Duplicate spanned rows", exact: true}).click();
        await page.getByText('This would duplicate the link target “clamp”.', {exact: true}).waitFor();
        assertSaved("the destination inside the original group retains its unique source", anchored, await save(page));
        assert.equal(await canvas.locator("#clamp").count(), 1);
    }

    async function duplicatePackedRowspanGroup(page) {
        const title = "Duplicate connected rows on a shared line";
        const group = '.2+| *Group* | One | Open | Two | Close';
        const body = `[%header%footer,cols="2,1,1"]\n|===\n| Stage | Owner | Status\n\n${group}   | Spare | Next | Last  \n| End | Sign | Review\n|===\n`;
        const bytes = (source) => documentBytes(title, "", source, "crlf");
        const original = bytes(body);
        await open(page, "duplicate-a-packed-rowspan-group", original, title);
        const canvas = preview(page);
        const closes = canvas.getByRole("cell", {name: "Close", exact: true});
        await closes.first().click();
        await page.getByRole("button", {name: "Duplicate spanned rows", exact: true}).click();
        assert(await closes.nth(1).evaluate((element) => element.contains(element.ownerDocument.activeElement)));
        const duplicated = body.replace(group, `${group}   ${group}`);
        assertSaved("copy only the spanned rows and retain their original physical seam", bytes(duplicated), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the entire packed group copy", original, await save(page));
        await open(page, "reopen-duplicate-packed-rowspan-group", bytes(duplicated), title);
        const groupLabels = canvas.getByRole("cell", {name: "Group", exact: true});
        assert.equal(await groupLabels.nth(1).getAttribute("rowspan"), "2");
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Group\s+One\s+Open\n[\s\S]*Two\s+Close\n[\s\S]*Group\s+One\s+Open\n[\s\S]*Two\s+Close\n[\s\S]*Spare\s+Next\s+Last\n[\s\S]*End\s+Sign\s+Review/);
        }
    }

    async function duplicatePackedPsvRows(page, noGap = false) {
        const title = "Duplicate one of two packed table rows";
        const upper = noGap ? '|*Bolt*|One|Inspect \\| cover' : '2+^| *Bolt*   | Inspect \\| cover';
        const lower = noGap ? '|Spare|Two|Keep' : '| Spare | Two | Keep';
        const gap = noGap ? '' : '   ';
        const source = `Before.  \n\n[%header%footer,cols="2,1,1"]\n|===\n| Part | Measure | Notes\n\n${upper}${gap}${lower}  \n| End | Sign | Review\n|===\n\nAfter.  \n`;
        const bytes = (body) => documentBytes(title, "", body, "crlf");
        const original = bytes(source);
        const view = preview(page);
        for (const [label, next, raw] of [["Bolt", "Clamp", upper], ["Spare", "Pins", lower]]) {
            await open(page, `duplicate-packed-${label}`, original, title);
            const cells = view.getByRole("cell", {name: label, exact: true});
            await cells.first().click();
            await page.getByRole("button", {name: "Duplicate row", exact: true}).click();
            assert(await cells.nth(1).evaluate((element) => element.contains(element.ownerDocument.activeElement)));
            const duplicated = source.replace(raw, `${raw}${gap}${raw}`);
            assertSaved("copy only the selected cells and preserve the original gap", bytes(duplicated), await save(page));
            assert(await selectText(cells.nth(1), label, true));
            await page.keyboard.insertText(next);
            const edited = source.replace(raw, `${raw}${gap}${raw.replace(label, next)}`);
            assertSaved("change only the copy on the original line", bytes(edited), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the text edit", bytes(duplicated), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the whole packed-row copy", original, await save(page));
            await open(page, `reopen-duplicate-packed-${label}`, bytes(edited), title);
            await view.getByRole("cell", {name: next, exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, label === "Bolt"
                    ? /Bolt\s+(?:One\s+)?Inspect \| cover\n[\s\S]*Clamp\s+(?:One\s+)?Inspect \| cover\n[\s\S]*Spare[\s\S]*End/
                    : /Bolt\s+(?:One\s+)?Inspect \| cover\n[\s\S]*Spare\s+Two\s+Keep\n[\s\S]*Pins\s+Two\s+Keep\n[\s\S]*End/);
            }
        }
        if (noGap) {
            const styled = bytes(source.replace(upper, `^${upper}`));
            await open(page, "preserve-styled-adjacent-rows", styled, title);
            await view.getByRole("cell", {name: "Bolt", exact: true}).click();
            await page.getByRole("button", {name: "Table properties", exact: true}).waitFor();
            assert.equal(await page.getByRole("button", {name: "Duplicate row", exact: true}).count(), 0);
            assertSaved("leave a styled zero-gap seam intact", styled, await save(page));
        }
    }

    async function protectTableRowDuplicates(page) {
        const view = preview(page);
        const duplicate = page.getByRole("button", {name: "Duplicate row", exact: true});
        for (const [format, table] of [
            ["PSV passthrough", '[%noheader,cols=2*]\n|===\n| pass:[<a id="inspection"></a>]Bolt | Notes\n|===\n'],
            ["CSV passthrough", "[%noheader,cols=2*,format=csv]\n|===\npass:[<a id='inspection'></a>]Bolt,Notes\n|===\n"],
        ]) {
            const title = `${format} row with a fixed destination`;
            const original = documentBytes(title, "", `xref:inspection[Find the bolt]\n\n${table}`, "crlf");
            await open(page, `duplicate-anchored-${format}-row`, original, title);
            await view.locator("table.tableblock tbody > tr > td").first().click();
            await duplicate.click();
            await page.getByText('This would duplicate the link target “inspection”.', {exact: true}).waitFor();
            assertSaved(`retain the original fixed ${format} destination`, original, await save(page));
            assert.equal(await view.locator("#inspection").count(), 1);
        }
        const title = "Table rows sharing a vertical span";
        const original = documentBytes(title, "", '[%noheader,cols=2*]\n|===\n.2+| Group | Step\n| Finish\n|===\n', "crlf");
        await open(page, "duplicate-a-vertically-spanned-row", original, title);
        for (const label of ["Step", "Finish"]) {
            await view.getByRole("cell", {name: label, exact: true}).click();
            await page.getByRole("button", {name: "Table properties", exact: true}).waitFor();
            assert.equal(await duplicate.count(), 0);
        }
        assertSaved("retain the original rowspan geometry", original, await save(page));
    }

    async function makeRepeatedTableCellsIndependent(page) {
        const heading = "Repeated inspection cells";
        const body = 'Before.  \n\n.Readings\n[%header%footer,cols="2,1,1"]\n|====\n| Area | Check | Result\n\n| A | B\n3*^| *Inspect* \\| check   \n| D\n| End | Sign | Review\n|====\n\nAfter.  \n';
        const bytes = (source) => documentBytes(heading, "", source, "crlf");
        const original = bytes(body);
        await open(page, "repeated-table-cells", original, heading);
        const canvas = preview(page);
        const repeated = canvas.getByRole("cell", { name: "Inspect | check", exact: true });
        await repeated.nth(1).click();
        assert.equal(await repeated.count(), 3, "the factor clones the cell across the row boundary");
        const before = pdfPreview ? extractPdfText(await renderPdf(page), ["-layout"]) : null;
        await repeated.nth(1).click();
        await page.getByRole("button", { name: "Make repeated cells independent", exact: true }).click();
        assert(await repeated.nth(1).evaluate((element) => element.contains(element.ownerDocument.activeElement)),
            "focus stays on the chosen cell once the repeats are independent");
        const independent = body.replace('3*^| *Inspect* \\| check   \n', '^| *Inspect* \\| check   \n'.repeat(3));
        assertSaved("expand the factor with original formatting and neighboring bytes", bytes(independent), await save(page));
        assert.equal(await repeated.count(), 3);
        if (pdfPreview) {
            assert.equal(extractPdfText(await renderPdf(page), ["-layout"]), before,
                "the publisher retains row layout and style before text changes");
        }
        assert(await selectText(repeated.nth(1), "Inspect", true), "the chosen repeat accepts independent formatting edits");
        await page.keyboard.insertText("Clean");
        const edited = independent.replace('^| *Inspect* \\| check   \n^| *Inspect*', '^| *Inspect* \\| check   \n^| *Clean*');
        assertSaved("edit only the selected clone", bytes(edited), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the independent edit", bytes(independent), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the expansion as one edit", original, await save(page));
        await open(page, "reopen-independent-table-cells", bytes(edited), heading);
        const changed = canvas.getByRole("cell", { name: "Clean | check", exact: true });
        await changed.locator("strong").waitFor();
        assert.equal(await repeated.count(), 2);
        if (pdfPreview) {
            const published = extractPdfText(await renderPdf(page), ["-layout"]);
            assert.match(published, /Clean \| check\s+Inspect \| check\s+D/);
        }
    }

    async function protectUnplacedRepeatedTableCells(page) {
        const heading = "Unplaced repeated table cell";
        const original = documentBytes(heading, "", '[%noheader,cols="2*"]\n|===\n3*| Unplaced\n|===\n', "crlf");
        await open(page, "unplaced-repeated-table-cell", original, heading);
        const cells = preview(page).getByRole("cell", { name: "Unplaced", exact: true });
        await cells.first().click();
        await page.getByRole("button", { name: "Table properties", exact: true }).waitFor();
        assert.equal(await cells.count(), 2);
        assert.equal(await page.getByRole("button", { name: "Make repeated cells independent", exact: true }).count(), 0);
        assertSaved("leave an incomplete group intact", original, await save(page));
        if (pdfPreview) {
            const [response] = await Promise.all([
                page.waitForResponse((response) => new URL(response.url()).pathname === "/api/pdf-preview"
                    && response.request().method() === "POST", { timeout: 90000 }),
                page.getByRole("button", {name: "PDF preview", exact: true}).click(),
            ]);
            assert.equal(response.status(), 422);
            assert.match((await response.json()).error, /dropping cells from incomplete row/);
            await page.getByRole("button", {name: "Back to editor", exact: true}).click();
        }
    }

    async function authorDeeperNestedTable(page) {
        const heading = "Table inside a nested cell";
        const body = '[%noheader,cols="1,1"]\n|===\na| Outer\n\n[%noheader,cols="1,1"]\n!===\na! Inner\n\n! Inner neighbor\n!===\n\n| Outer neighbor\n|===\n';
        const original = documentBytes(heading, "", body, "crlf");
        await open(page, "deep-table-in-cell", original, heading);
        const canvas = preview(page);
        await canvas.getByText("Inner", { exact: true }).click();
        await page.getByRole("button", { name: "Insert in table cell…", exact: true }).click();
        const form = page.getByRole("form", { name: "Insert block", exact: true });
        await form.getByLabel("Block type", { exact: true }).selectOption({ label: "Table" });
        await form.getByLabel("Body rows", { exact: true }).fill("1");
        await form.getByRole("button", { name: "Insert", exact: true }).click();
        const deepest = canvas.locator("table.tableblock table.tableblock table.tableblock");
        await deepest.getByRole("columnheader", { name: "Column 1", exact: true }).waitFor();
        const inserted = await save(page);
        assert.match(inserted.toString(), /\r\n\[format=psv,separator=¦\]\r\n[\s\S]*?,===\r\n¦ Column 1 ¦ Column 2/);
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo-third-level-table-insertion", original, await save(page));
        await open(page, "reopen-third-level-table", inserted, heading);
        await deepest.locator("tbody td").first().click();
        await page.keyboard.insertText("Inner detail");
        await deepest.getByRole("cell", { name: "Inner detail", exact: true }).waitFor();
        const edited = await save(page);
        assert.match(edited.toString(), /\r\n¦ *Inner detail *¦/);
        await open(page, "reopen-edited-third-level-table", edited, heading);
        await deepest.getByRole("cell", { name: "Inner detail", exact: true }).waitFor();
        await canvas.getByRole("cell", { name: "Inner neighbor", exact: true }).waitFor();
        await canvas.getByRole("cell", { name: "Outer neighbor", exact: true }).waitFor();
    }

    async function editTabPrefixedNestedTable(page) {
        const heading = "Nested component readings";
        const body = 'Before.\n\n[cols=2*,options=noheader]\n|===\na| Outer introduction.\n\n.Nested components\n[cols=2*,options=header,separator=\\t]\n!===\n\tComponent\tReading\n\n\t*Bracket*\tKeep this cell\n\tWasher\tInspect the surface\n!===\n\nOuter closing note.\n\n| Outer neighbor.\n|===\n\nAfter.\n';
        const bytes = (source) => documentBytes(heading, "", source, "crlf");
        const original = bytes(body);
        await open(page, "import-nested-tab-prefixed-psv", original, heading);
        const canvas = preview(page);
        const nested = canvas.locator("table.tableblock table.tableblock");
        const cell = nested.getByRole("cell", { name: "Bracket", exact: true });
        await nested.getByRole("columnheader", { name: "Reading", exact: true }).waitFor();
        await nested.getByRole("cell", { name: "Inspect the surface", exact: true }).waitFor();
        assert(await selectText(cell, "Bracket", true), "the tab-prefixed cell is directly editable");
        await page.keyboard.insertText("Clamp");
        const changed = body.replace("*Bracket*", "*Clamp*");
        assertSaved("typing in a tab-prefixed cell preserves markup and neighboring cells", bytes(changed), await save(page));
        const editedCell = nested.getByRole("cell", { name: "Clamp", exact: true });
        await editedCell.locator("strong").waitFor();

        await editedCell.click();
        await page.getByRole("button", { name: "Insert row after", exact: true }).click();
        const inserted = changed.replace("\tWasher", "\t \t\n\tWasher");
        assertSaved("insert a nested row using the original tab separator", bytes(inserted), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the entire nested row insertion", bytes(changed), await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        assertSaved("redo the tab-prefixed row insertion", bytes(inserted), await save(page));

        const newCells = nested.locator(":scope > tbody > tr").nth(1).locator(":scope > td");
        await newCells.first().click();
        await page.keyboard.insertText("Spacer");
        await page.keyboard.press("Tab");
        assert(await newCells.last().evaluate((element) => element.contains(element.ownerDocument.activeElement)));
        await page.keyboard.insertText("Check access");
        const written = inserted.replace("\t \t\n", "\tSpacer \tCheck access\n");
        const saved = await save(page);
        assertSaved("write both new cells without changing the attribute or either table fence", bytes(written), saved);
        await open(page, "reopen-nested-tab-prefixed-psv", saved, heading);
        await nested.getByRole("cell", { name: "Spacer", exact: true }).waitFor();
        await nested.getByRole("cell", { name: "Check access", exact: true }).waitFor();
        await nested.getByRole("cell", { name: "Washer", exact: true }).waitFor();
        await canvas.getByText("Outer closing note.", { exact: true }).waitFor();
        await canvas.getByText("Outer neighbor.", { exact: true }).waitFor();
        await canvas.getByText("After.", { exact: true }).waitFor();
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Component\s+Reading[\s\S]*Clamp\s+Keep this cell[\s\S]*Spacer\s+Check access[\s\S]*Washer\s+Inspect the surface/);
            assert.match(text, /Outer introduction\.\s+Outer neighbor\./);
            assert.match(text, /Outer closing note\.[\s\S]*After\./);
        }
    }

    async function editDelimitedCells(page) {
        await checkDelimitedCells(page, [
            {
                name: "CSV",
                table: '.Component data\n[cols="2,1",separator=;,options=header]\n,====\nPart;Condition\n*Bolt*;  " Replace; often "  \nWasher;"Keep ""spare"" available"\n,====\n',
                current: "Replace; often",
                entry: 'Clean; check "fit"',
                written: [" Replace; often ", ' Clean; check ""fit"" '],
                neighbor: /Washer\s+Keep "spare" available/,
            },
            {
                name: "DSV",
                table: '.Component data\n[separator=;,options=header]\n:===\nPart;Condition\nBolt;  Replace\\; often  \nWasher;Keep spare available\n:===\n',
                current: "Replace; often",
                entry: "Clean; inspect; replace",
                written: ["Replace\\; often", "Clean\\; inspect\\; replace"],
                neighbor: /Washer\s+Keep spare available/,
            },
            {
                name: "TSV",
                table: '.Component data\n[format=tsv,options=header]\n|===\nPart\tCondition\nBolt\tReplace often\nWasher\tKeep spare available\n|===\n',
                current: "Replace often",
                entry: "Clean and inspect",
                written: ["Replace often", "Clean and inspect"],
                neighbor: /Washer\s+Keep spare available/,
            },
        ]);
    }

    async function editNativeTsvWithTerminalTabs(page) {
        const heading = "Edit a tab-padded native table";
        const source = 'Before.\n\n.Components\n[format=tsv,cols="1,3,2",options="header,footer"]\n|===\nPart\tInstruction\tAction\t \n*Bolt*\tCheck threads\t"Retain ""label"""\t\t  \nWasher\t""\tReview hardware\t\nEnd\tComplete\tSign off\t \n|===\n\nAfter.\n';
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const original = bytes(source);
        const quoteEdit = source.replace("Retain", "Keep");
        const expected = bytes(quoteEdit.replace('Washer\t""', 'Washer\t"Pack parts"'));
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        await open(page, "native-tsv-padded-by-terminal-tabs", original, heading);
        const table = preview(page).locator("table.tableblock");
        assert.deepEqual(await table.locator(":scope > tbody > tr").evaluateAll((rows) =>
            rows.map((row) => row.cells.length)), [3, 3]);
        const label = table.getByRole("cell", { name: 'Retain "label"', exact: true });
        assert(await selectText(label, 'Retain "label"', true), "the visible last cell is directly editable");
        assert(await undo.isDisabled(), "the imported table starts without an authoring edit");
        await page.keyboard.insertText('Keep "label"');
        await page.keyboard.press("Tab");
        await page.keyboard.press("Tab");
        const blank = table.locator(":scope > tbody > tr").nth(1).locator(":scope > td").nth(1);
        assert(await blank.evaluate((cell) => cell.contains(cell.ownerDocument.activeElement)),
            "Tab focuses the explicitly quoted empty field");
        await page.keyboard.insertText("Pack parts");
        const saved = await save(page);
        assertSaved("write into the real empty field while keeping every terminal tab", expected, saved);
        await undo.click();
        assertSaved("undo only filling the empty field", bytes(quoteEdit), await save(page));
        await undo.click();
        assertSaved("undo the quoted edit without touching the imported spacing", original, await save(page));
        await open(page, "reopen-edited-tsv-with-terminal-tabs", saved, heading);
        await table.getByRole("cell", {name: 'Keep "label"', exact: true}).waitFor();
        await table.getByRole("cell", {name: "Pack parts", exact: true}).waitFor();
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Part\s+Instruction\s+Action[\s\S]*Bolt\s+Check threads\s+Keep "label"[\s\S]*Washer\s+Pack parts\s+Review hardware[\s\S]*End\s+Complete\s+Sign off[\s\S]*After\./);
        }
    }

    async function editNativeDelimitedNestedTable(page) {
        const heading = "Native nested inventories";
        const source = 'Before table.\n\n[cols="3a,1",options=noheader]\n|===\n| Inner introduction.\n\n.Inventory\n[format=tsv,cols="1,2",options=header]\n!===\nPart\tReading\n*Bracket*\t"Keep the ""label"""\nWasher\t"Check twice"\n!===\n\nInner conclusion.\n\n| Keep outer neighbor.\n|===\n\nAfter table.\n';
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const original = bytes(source);
        await open(page, "open-native-delimited-nested-table", original, heading);
        const canvas = preview(page);
        const nested = canvas.locator("table.tableblock table.tableblock");
        const value = nested.getByRole("cell", {name: 'Keep the "label"', exact: true});
        assert(await selectText(value, 'Keep the "label"', true), "a quoted nested TSV field is editable");
        await page.keyboard.insertText('Change the "label"');
        const updated = source.replace('Keep the ""label""', 'Change the ""label""');
        assertSaved("typing keeps native TSV and the enclosing table", bytes(updated), await save(page));
        await nested.getByRole("cell", {name: 'Change the "label"', exact: true}).click();
        await page.getByRole("button", {name: "Insert row after", exact: true}).click();
        const withRow = updated.replace('Washer\t"Check twice"', '""\t""\nWasher\t"Check twice"');
        assertSaved("insert a quoted blank TSV row inside the nested fence", bytes(withRow), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the entire nested row insertion", bytes(updated), await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        const newCells = nested.locator(":scope > tbody > tr").nth(1).locator(":scope > td");
        await newCells.first().click();
        await page.keyboard.insertText("Spacer");
        await page.keyboard.press("Tab");
        assert(await newCells.last().evaluate((element) => element.contains(element.ownerDocument.activeElement)));
        await page.keyboard.insertText("Check access");
        const saved = await save(page);
        const written = withRow.replace('""\t""', '"Spacer"\t"Check access"');
        assertSaved("retain native TSV, literal quotes, CRLF and all surrounding bytes", bytes(written), saved);
        await open(page, "reopen-native-delimited-nested-table", saved, heading);
        await nested.getByRole("cell", {name: "Check access", exact: true}).waitFor();
        await canvas.getByText("Inner conclusion.", {exact: true}).waitFor();
        await canvas.getByText("Keep outer neighbor.", {exact: true}).waitFor();
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Part\s+Reading[\s\S]*Bracket\s+Change the "label"[\s\S]*Spacer\s+Check access[\s\S]*Washer\s+Check twice/);
            assert.match(text, /Inner introduction\.\s+Keep outer neighbor\./);
            assert.match(text, /Inner conclusion\.[\s\S]*After table\./);
        }
    }

    async function appendKeyboardRowInNestedTable(page) {
        const heading = "Keyboard writing inside a nested table";
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        for (const [format, header, first, last, blank, firstEntered, entered] of [
            ["[format=tsv,cols=2*,options=header]", "Part\tReading", '*Bracket*\t"Keep the ""label"""',
                'Washer\t"Check twice"', '""\t""', '"Spacer"\t""', '"Spacer"\t"Check access"'],
            ["[cols=2*,options=header,separator=\\t]", "\tPart\tReading", "\t*Bracket*\tKeep the label",
                "\tWasher\tCheck twice", "\t \t", "\tSpacer \t", "\tSpacer \tCheck access"],
        ]) {
            const body = `Before.\n\n[cols="3a,1",options=noheader]\n|===\n| Inner introduction.\n\n.Nested components\n${format}\n!===\n${header}\n\n${first}\n${last}\n!===\n\nInner conclusion.\n\n| Outer neighbor.\n|===\n\nAfter.\n`;
            const original = bytes(body);
            const withRow = body.replace(`${last}\n!===`, `${last}\n${blank}\n!===`);
            const expected = bytes(withRow.replace(`${blank}\n!===`, `${entered}\n!===`));
            await open(page, "write-a-keyboard-row-in-the-nested-table", original, heading);
            const canvas = preview(page);
            const nested = canvas.locator("table.tableblock table.tableblock");
            const rows = nested.locator(":scope > tbody > tr");
            const lastCell = nested.getByRole("cell", { name: "Check twice", exact: true });
            await lastCell.click();
            await page.keyboard.press("Tab");
            assert.equal(await rows.count(), 3, "Tab from the last nested cell adds one nested row");
            const cells = rows.last().locator(":scope > td");
            const active = (locator) => locator.evaluate((element) => element.contains(element.ownerDocument.activeElement));
            assert(await active(cells.first()), "the first new nested cell receives focus");
            await page.keyboard.insertText("Spacer");
            await page.keyboard.press("Tab");
            assert(await active(cells.last()), "Tab stays inside the nested row");
            await page.keyboard.insertText("Check access");
            await page.keyboard.press("Shift+Tab");
            assert(await active(cells.first()), "Shift+Tab returns to the first cell");
            await page.keyboard.press("Escape");
            const conclusion = canvas.getByText("Inner conclusion.", {exact: true});
            assert(await active(conclusion), "Escape returns to the next paragraph in the enclosing cell");
            const saved = await save(page);
            assertSaved("write both new cells without changing either enclosing boundary", expected, saved);
            await undo.click();
            const partlyEntered = withRow.replace(`${blank}\n!===`, `${firstEntered}\n!===`);
            assertSaved("undo the last cell and keep the first cell's text", bytes(partlyEntered), await save(page));
            await undo.click();
            assertSaved("undo the first cell and keep the appended row", bytes(withRow), await save(page));
            await undo.click();
            assertSaved("one Undo removes the nested keyboard row", original, await save(page));
            await open(page, "reopen-keyboard-row-in-nested-table", saved, heading);
            await nested.getByRole("cell", { name: "Check access", exact: true }).waitFor();
            await conclusion.waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Reading[\s\S]*Bracket\s+Keep the "?label"?[\s\S]*Washer\s+Check twice[\s\S]*Spacer\s+Check access/);
                assert.match(text, /Inner introduction\.\s+Outer neighbor\./);
                assert.match(text, /Inner conclusion\.[\s\S]*After\./);
            }
        }
    }

    async function convertRaggedNestedDataTable(page) {
        const heading = "Reflowed nested inventory";
        const source = 'Before table.\n\n[cols="3a,1",options=noheader]\n|===\n| Inner introduction.\n\n.Nested records\n[format=csv,cols="1,2,1",separator=::,options="header,footer"]\n!====\nPart::Notes::Action\n*Bracket*::"Keep ! ""label"""\nCheck twice::Washer::No change::Pack\nEnd::Complete::Review\n!====\n\nInner conclusion.\n\n| Keep outer neighbor.\n|===\n\nAfter table.\n';
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const converted = source.replace("format=csv,", "").replace(",separator=::", "").replace(
            'Part::Notes::Action\n*Bracket*::"Keep ! ""label"""\nCheck twice::Washer::No change::Pack\nEnd::Complete::Review\n',
            '! Part ! Notes ! Action\n\n! *Bracket* ! Keep \\! "label" ! Check twice\n! Washer ! No change ! Pack\n! End ! Complete ! Review\n');
        const original = bytes(source);
        const expected = bytes(converted);
        await open(page, "open-ragged-nested-csv", original, heading);
        const canvas = preview(page);
        const nested = canvas.locator("table.tableblock table.tableblock");
        const rows = nested.locator(":scope > thead > tr, :scope > tbody > tr, :scope > tfoot > tr");
        const cells = () => rows.evaluateAll((elements) => elements.map((row) => Array.from(row.cells, (cell) => cell.innerText)));
        const publishedOrder = /Part\s+Notes\s+Action[\s\S]*Bracket\s+Keep ! "label"\s+Check twice[\s\S]*Washer\s+No change\s+Pack[\s\S]*End\s+Complete\s+Review/;
        const before = await cells();
        assert.deepEqual(before, [["Part", "Notes", "Action"], ["Bracket", 'Keep ! "label"', "Check twice"], ["Washer", "No change", "Pack"], ["End", "Complete", "Review"]]);
        const publishedBefore = pdfPreview ? extractPdfText(await renderPdf(page)) : null;
        if (publishedBefore !== null) {
            assert.match(publishedBefore, publishedOrder);
        }
        const cell = nested.getByRole("cell", {name: "Check twice", exact: true});
        await cell.click();
        await page.getByRole("button", {name: "Convert to editable table", exact: true}).click();
        assertSaved("convert the published row grid without changing the enclosing table", expected, await save(page));
        assert.deepEqual(await cells(), before);
        if (publishedBefore !== null) {
            const text = extractPdfText(await renderPdf(page));
            assert.equal(text, publishedBefore, "conversion leaves the published layout and text intact");
            assert.match(text, /Inner introduction\.\s+Keep outer neighbor\./);
            assert.match(text, /Inner conclusion\.[\s\S]*After table\./);
        }
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo restores every original ragged record", original, await save(page));
        await open(page, "reopen-the-converted-ragged-nested-table", expected, heading);
        assert(await selectText(cell, "Check twice", true), "the carried cell becomes editable");
        await page.keyboard.insertText("Inspect twice");
        const saved = await save(page);
        assertSaved("edit only one converted nested cell", bytes(converted.replace("Check twice", "Inspect twice")), saved);
        await open(page, "reopen-the-edited-ragged-nested-table", saved, heading);
        await nested.getByRole("cell", {name: "Inspect twice", exact: true}).waitFor();
        await canvas.getByText("Keep outer neighbor.", {exact: true}).waitFor();
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Bracket\s+Keep ! "label"\s+Inspect twice/);
        }
    }

    async function insertRowsInRaggedDataTable(page) {
        const heading = "Insert into reflowed inventory records";
        const source = 'Before table.\n\n[cols="3a,1",options=noheader]\n|===\n| Inner introduction.\n\n.Nested records\n[format=csv,cols="1,2,1",separator=::,options="header,footer"]\n!====\nPart::Notes::Action\n*Bracket*::"Keep ! ""label"""\nCheck twice::Washer::No change::Pack\nEnd::Complete::Review\n!====\n\nInner conclusion.\n\n| Keep outer neighbor.\n|===\n\nAfter table.\n';
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const original = bytes(source);
        const blank = '""::""::""\n';
        const before = "Part::Notes::Action\n";
        const footer = "End::Complete::Review\n";
        const firstInsertion = source.replace(before, before + blank);
        const authoredBefore = firstInsertion.replace(blank, '"Spacer"::"Check :: size"::"Inspect"\n');
        const secondInsertion = authoredBefore.replace(footer, blank + footer);
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        const beforeButton = page.getByRole("button", {name: "Insert row before", exact: true});
        const afterButton = page.getByRole("button", {name: "Insert row after", exact: true});
        await open(page, "ragged-native-record-boundaries", original, heading);
        const canvas = preview(page);
        const nested = canvas.locator("table.tableblock table.tableblock");
        const rows = nested.locator(":scope > tbody > tr");
        const active = (locator) => locator.evaluate((element) => element.contains(element.ownerDocument.activeElement));
        const first = nested.getByRole("cell", {name: "Bracket", exact: true});
        const last = nested.getByRole("cell", {name: "Pack", exact: true});
        await first.click();
        await beforeButton.waitFor();
        await beforeButton.click();
        assert(await active(rows.first().locator("td").first()), "insertion focuses the new first cell");
        assertSaved("insert before a reflowed row without modifying existing records", bytes(firstInsertion), await save(page));
        await undo.click();
        assertSaved("undo restores the exact original ragged records", original, await save(page));
        await first.click();
        await beforeButton.click();
        for (const [i, value] of ["Spacer", "Check :: size", "Inspect"].entries()) {
            assert(await active(rows.first().locator("td").nth(i)), "the new cell is ready for typing");
            await page.keyboard.insertText(value);
            if (i < 2) await page.keyboard.press("Tab");
        }
        assertSaved("write all new cells in the original custom CSV format", bytes(authoredBefore), await save(page));

        await last.click();
        await afterButton.waitFor();
        await afterButton.click();
        assert(await active(rows.last().locator("td").first()), "insertion focuses the new last body row");
        assertSaved("insert between reflowed body records and the footer", bytes(secondInsertion), await save(page));
        await undo.click();
        assertSaved("undo restores the authored first row and exact footer", bytes(authoredBefore), await save(page));
        await open(page, "reopen-ragged-native-records", bytes(authoredBefore), heading);
        await nested.getByRole("cell", {name: "Check :: size", exact: true}).waitFor();
        assert.equal(await rows.count(), 3);
        await canvas.getByText("Keep outer neighbor.", {exact: true}).waitFor();
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Part\s+Notes\s+Action[\s\S]*Spacer\s+Check :: size\s+Inspect[\s\S]*Bracket\s+Keep ! "label"\s+Check twice[\s\S]*Washer\s+No change\s+Pack[\s\S]*End\s+Complete\s+Review/);
            assert.match(text, /Inner introduction\.\s+Keep outer neighbor\./);
            assert.match(text, /Inner conclusion\.[\s\S]*After table\./);
        }
    }

    async function insertRowInsideSharedDataRecord(page) {
        const heading = "Insert within reflowed warehouse records";
        const source = 'Before table.\n\n[cols="3a,1",options=noheader]\n|===\n| Inner introduction.\n\n.Nested records\n[format=csv,cols="1,2,1",separator=::,options="header,footer"]\n!====\nPart::Notes::Action\n*Bracket*::"Keep ! ""label"""\nCheck twice::"Washer +\n  kept"::No change::Pack\nEnd::Complete::Review\n!====\n\nInner conclusion.\n\n| Keep outer neighbor.\n|===\n\nAfter table.\n';
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const original = bytes(source);
        const blank = '""::""::""\n';
        const withBlank = source.replace('Check twice::"Washer', `Check twice\n${blank}"Washer`);
        const withTyped = withBlank.replace(blank, '"Spacer"::"Check :: size"::"Inspect"\n');
        const before = page.getByRole("button", {name: "Insert row before", exact: true});
        const after = page.getByRole("button", {name: "Insert row after", exact: true});
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        await open(page, "insert-within-shared-record", original, heading);
        const canvas = preview(page);
        const nested = canvas.locator("table.tableblock table.tableblock");
        const rows = nested.locator(":scope > tbody > tr");
        const active = (locator) => locator.evaluate((element) => element.contains(element.ownerDocument.activeElement));
        await nested.getByRole("cell", {name: "Bracket", exact: true}).click();
        await after.click({timeout: 4000});
        assert(await active(rows.nth(1).locator("td").first()), "insertion focuses the new middle row");
        assertSaved("split exactly one separator and insert the blank record", bytes(withBlank), await save(page));
        await undo.click();
        assertSaved("one Undo restores the original shared record exactly", original, await save(page));

        await nested.getByRole("cell", {name: "Pack", exact: true}).click();
        await before.click();
        for (const [i, value] of ["Spacer", "Check :: size", "Inspect"].entries()) {
            assert(await active(rows.nth(1).locator("td").nth(i)), "the inserted cell is ready for typing");
            await page.keyboard.insertText(value);
            if (i < 2) await page.keyboard.press("Tab");
        }
        const saved = await save(page);
        assertSaved("type in the inserted row while preserving the original field bytes", bytes(withTyped), saved);
        await open(page, "reopen-inserted-row-within-shared-record", saved, heading);
        await rows.nth(1).getByRole("cell", {name: "Check :: size", exact: true}).waitFor();
        assert.equal(await rows.nth(2).getByRole("cell", {name: /Washer/}).locator("br").count(), 1);
        await canvas.getByText("Keep outer neighbor.", {exact: true}).waitFor();
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Part\s+Notes\s+Action[\s\S]*Bracket\s+Keep ! "label"\s+Check twice[\s\S]*Spacer\s+Check :: size\s+Inspect[\s\S]*Washer\s+No change\s+Pack\s+kept[\s\S]*End\s+Complete\s+Review/);
            assert.match(text, /Inner introduction\.\s+Keep outer neighbor\./);
            assert.match(text, /Inner conclusion\.[\s\S]*After table\./);
        }
    }

    async function insertRowInsideSharedTsvAndDsvRecords(page) {
        const heading = "Insert into the shared field record";
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        for (const [format, separator] of [["tsv", "\t"], ["dsv", ";"]]) {
            const record = (cells) => cells.join(separator) + "\n";
            const header = record(["Part", "Notes", "Action"]);
            const start = record(["Bracket", "Inspect"]);
            const shared = record(["Check twice", "Washer", "No change", "Pack"]);
            const footer = record(["End", "Complete", "Review"]);
            const body = `[format=${format},cols=3*,separator="${separator}",options="header,footer"]\n|===\n${header}${start}${shared}${footer}|===\n`;
            const empty = format === "tsv" ? '""' : "";
            const blank = record([empty, empty, empty]);
            const authored = record([format === "tsv" ? '"Spacer"' : "Spacer", empty, empty]);
            const split = record(["Check twice"]) + blank + record(["Washer", "No change", "Pack"]);
            const expected = body.replace(shared, split);
            await open(page, `split-a-shared-${format}-record`, bytes(body), heading);
            const table = preview(page).locator("table.tableblock");
            const cells = table.locator(":scope > tbody > tr").nth(1).locator("td");
            const first = table.getByRole("cell", {name: "Bracket", exact: true});
            const insert = page.getByRole("button", {name: "Insert row after", exact: true});
            await first.click();
            await insert.click();
            assert(await cells.first().evaluate((element) => element.contains(element.ownerDocument.activeElement)));
            assertSaved(`split exactly one ${format} separator`, bytes(expected), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved(`undo restores the shared ${format} record`, bytes(body), await save(page));
            await first.click();
            await insert.click();
            await page.keyboard.insertText("Spacer");
            const saved = await save(page);
            assertSaved(`write in the new ${format} row`, bytes(expected.replace(blank, authored)), saved);
            await open(page, `reopen-split-${format}-record`, saved, heading);
            await table.getByRole("cell", {name: "Spacer", exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Notes\s+Action[\s\S]*Bracket\s+Inspect\s+Check twice[\s\S]*Spacer[\s\S]*Washer\s+No change\s+Pack[\s\S]*End\s+Complete\s+Review/);
            }
        }
    }

    async function protectSharedDataRecordEscapes(page) {
        const heading = "Preserve an escaped delimiter when adding rows";
        const source = '[format=dsv,cols=3*,separator=::,options=header]\n|===\nPart::Notes::Action\nBracket::Inspect\nCheck twice\\::::Washer::No change::Pack\n|===\n\nAfter table.\n';
        const original = documentBytes(heading, "", source, "crlf");
        await open(page, "protect-an-escape-at-a-shared-record-boundary", original, heading);
        const table = preview(page).locator("table.tableblock");
        await table.getByRole("cell", {name: "Bracket", exact: true}).click();
        await page.getByRole("button", {name: "Insert row before", exact: true}).waitFor();
        assert.equal(await page.getByRole("button", {name: "Insert row after", exact: true}).count(), 0);
        assertSaved("leave the escape and joining record untouched", original, await save(page));
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Bracket\s+Inspect\s+Check twice::\s+Washer\s+No change\s+Pack/);
        }
    }

    async function moveNativeReflowedRowGroups(page, remove = false) {
        const heading = "Move reflowed warehouse records";
        const firstGroup = '*Bracket*::"Keep ! ""label"""\nCheck twice::Washer::No change::Pack\n';
        const secondGroup = 'Pump::Fit pipe::Inspect::Valve\nSecure::Seal::Flange\nConfirm fit::Review\n';
        const prefix = 'Before table.\n\n[cols="3a,1",options=noheader]\n|===\n| Inner introduction.\n\n.Nested records\n[format=csv,cols="1,2,1",separator=::,options="header,footer"]\n!====\nPart::Notes::Action\n';
        const suffix = 'End::Complete::Sign off\n!====\n\nInner conclusion.\n\n| Keep outer neighbor.\n|===\n\nAfter table.\n';
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const original = bytes(prefix + firstGroup + "\n" + secondGroup + suffix);
        const expected = bytes(prefix + secondGroup + "\n" + firstGroup + suffix);
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        const canvas = preview(page);
        const nested = canvas.locator("table.tableblock table.tableblock");
        const rows = nested.locator(":scope > tbody > tr");
        const pack = nested.getByRole("cell", {name: "Pack", exact: true});
        const active = (locator) => locator.evaluate((element) => element.contains(element.ownerDocument.activeElement));
        const action = (name) => page.getByRole("button", {name, exact: true});
        await open(page, "native-reflowed-row-groups", original, heading);
        await pack.click();
        await action("Move 2 rows down").waitFor();
        assert.equal(await action("Move 2 rows up").count(), 0, "the group cannot cross the header");
        assert.equal(await action("Move row down").count(), 0, "the control indicates all affected rows");
        await action("Move 2 rows down").click();
        assert(await active(rows.nth(4).getByRole("cell", {name: "Pack", exact: true})), "focus stays on the moved cell");
        assertSaved("swap complete data records and preserve the original CRLF and gap", expected, await save(page));
        if (remove) {
            await pack.click();
            await action("Delete 2 rows").waitFor();
            assert.equal(await action("Delete row").count(), 0, "the control gives the deletion size");
            await action("Delete 2 rows").click();
            const review = rows.nth(2).getByRole("cell", {name: "Review", exact: true});
            assert(await active(review), "focus stays on the nearest surviving cell");
            const shortened = bytes(prefix + secondGroup + "\n" + suffix);
            const saved = await save(page);
            assertSaved("delete only the selected complete records", shortened, saved);
            await undo.click();
            assertSaved("undo deletion without undoing movement", expected, await save(page));
            await undo.click();
            assertSaved("undo movement separately", original, await save(page));
            await open(page, "reopen-deleted-reflowed-row-group", saved, heading);
            await review.waitFor();
            assert.equal(await rows.count(), 3);
            assert.equal(await pack.count(), 0);
            await canvas.getByText("Keep outer neighbor.", {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Notes\s+Action[\s\S]*Pump\s+Fit pipe\s+Inspect[\s\S]*Valve\s+Secure\s+Seal[\s\S]*Flange\s+Confirm fit\s+Review[\s\S]*End\s+Complete\s+Sign off/);
                assert.doesNotMatch(text, /Bracket|Keep ! "label"|Check twice|No change/);
                assert.match(text, /Inner introduction\.\s+Keep outer neighbor\./);
                assert.match(text, /Inner conclusion\.[\s\S]*After table\./);
            }
            return;
        }
        await pack.click();
        await action("Move 2 rows up").waitFor();
        assert.equal(await action("Move 2 rows down").count(), 0, "the group cannot cross the footer");
        await action("Move 2 rows up").click();
        assertSaved("moving up restores the original records and position", original, await save(page));
        await undo.click();
        assertSaved("one Undo restores the whole move", expected, await save(page));
        await open(page, "reopen-native-reflowed-row-groups", expected, heading);
        await rows.first().getByRole("cell", {name: "Pump", exact: true}).waitFor();
        await rows.nth(4).getByRole("cell", {name: "Pack", exact: true}).waitFor();
        await rows.nth(2).getByRole("cell", {name: "Review", exact: true}).click();
        await action("Move 3 rows down").waitFor();
        await canvas.getByText("Keep outer neighbor.", {exact: true}).waitFor();
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Part\s+Notes\s+Action[\s\S]*Pump\s+Fit pipe\s+Inspect[\s\S]*Valve\s+Secure\s+Seal[\s\S]*Flange\s+Confirm fit\s+Review[\s\S]*Bracket\s+Keep ! "label"\s+Check twice[\s\S]*Washer\s+No change\s+Pack[\s\S]*End\s+Complete\s+Sign off/);
            assert.match(text, /Inner introduction\.\s+Keep outer neighbor\./);
            assert.match(text, /Inner conclusion\.[\s\S]*After table\./);
        }
    }

    async function protectReflowedHeaderAndFooterRecords(page) {
        const heading = "Keep table header and footer records";
        const cases = [
            ["header", "Part,Notes\nAction,Bracket,Inspector,Pack\nBolt,Inspect,Keep\n", "Bracket"],
            ["footer", "Bracket,Inspector,Pack\nPump,Lock\nCheck,End,Review,Sign off\n", "Pump"],
        ];
        for (const [option, records, name] of cases) {
            const body = `[format=csv,cols=3*,options=${option}]\n|===\n${records}|===\n\nAfter table.\n`;
            const original = documentBytes(heading, "", body, "crlf");
            await open(page, `reflowed-${option}-shares-a-record`, original, heading);
            const table = preview(page).locator("table.tableblock");
            await table.getByRole("cell", {name, exact: true}).click();
            await page.getByRole("button", {name: "Table properties", exact: true}).waitFor();
            assert.equal(await page.getByRole("button", {name: /^(Move (row|\d+ rows) (up|down)|Delete (row|\d+ rows))$/}).count(), 0,
                `body rows that share a ${option} record cannot move or be deleted`);
            assertSaved(`keep every field in the shared ${option} record`, original, await save(page));
        }
    }

    async function preserveIncompleteDataTableFields(page) {
        const heading = "Protect unplaced table fields";
        for (const [layout, tail] of [["shared record and malformed following line", ',Unplaced\nFields"'], ["multiple separate records with a malformed field", '\nUnplaced\nFields"']]) {
            const source = `Before table.\n\n[format=csv,cols=3*]\n|===\nA1,A2\nB1,B2,B3,"Visible"${tail}\n|===\n\nAfter table.\n`;
            const original = documentBytes(heading, "", source, "crlf");
            await open(page, `open-incomplete-final-fields-${layout}`, original, heading);
            const canvas = preview(page);
            const cell = canvas.getByRole("cell", {name: "Visible", exact: true});
            await cell.click();
            assert.equal(await canvas.getByText("Unplaced", {exact: true}).count(), 0);
            assert.equal(await page.getByRole("button", {name: "Convert to editable table", exact: true}).count(), 0,
                "conversion cannot discard fields missing from the rendered table");
            const complete = page.getByRole("button", {name: "Complete final row", exact: true});
            assert(await complete.isDisabled());
            assert.match(await complete.getAttribute("title"), /boundary|boundaries|record/i);
            const saved = await save(page);
            assertSaved(`retain the original incomplete fields in the ${layout}`, original, saved);
            await open(page, `reopen-incomplete-final-fields-${layout}`, saved, heading);
            await cell.waitFor();
            await canvas.getByText("After table.", {exact: true}).waitFor();
        }
    }

    async function editPaddedQuotedMultilineCell(page, hardBreak = false) {
        const heading = "Native quoted multiline fields with authored padding";
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock");
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        for (const [format, delimiter] of [["csv", ","], ["tsv", "\t"]]) {
            const bytes = (value, columns = "3*") => documentBytes(heading, "", `[format=${format},cols=${columns},options=header]\n|===\n${["Part", "Notes", "Action"].join(delimiter)}\n${["Bolt", `"${value}"`, "Inspect"].join(delimiter)}\n${["Washer", "Keep", "Pack"].join(delimiter)}\n|===\n\nAfter table.\n`, "crlf");
            const ordinary = `Read first${hardBreak ? " +" : ""}  \t\nthen return`;
            const original = bytes(ordinary);
            await open(page, "edit-padded-quoted-" + format, original, heading);
            const notes = table.getByRole("cell", {name: /Read first/});
            assert(await selectText(notes, "then return", true), `${format} quoted text remains visually editable despite the authored padding`);
            if (hardBreak) assert.equal(await notes.locator("br").count(), 1, "the padded marker renders as a hard break");
            await page.keyboard.insertText("verify tag");
            await page.keyboard.press("Tab");
            const inspect = table.getByRole("cell", {name: "Inspect", exact: true});
            assert(await inspect.evaluate((element) => element.contains(element.ownerDocument.activeElement)), "Tab continues to the adjacent field");
            const saved = await save(page);
            assertSaved("preserve the authored spaces, tab, and CRLF in the edited quoted cell", bytes(ordinary.replace("then return", "verify tag")), saved);
            await undo.click();
            assertSaved("undo the text edit without rewriting padding", original, await save(page));
            await open(page, "reopen-padded-quoted-" + format, saved, heading);
            assert(await selectText(notes, "verify tag", false), "the continuation remains editable on reopen");
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, hardBreak
                    ? /Bolt\s+Read first\s+Inspect\n(?:[ \t]*\n)* +verify tag[\s\S]*Washer\s+Keep\s+Pack/
                    : /Bolt\s+Read first verify tag\s+Inspect[\s\S]*Washer\s+Keep\s+Pack/);
            }
            if (hardBreak) {
                for (const key of ["Delete", "Backspace"]) {
                    if (key === "Delete") {
                        assert(await selectText(notes, "Read first", false));
                    } else {
                        assert(await selectText(notes, "verify tag", true));
                        await page.keyboard.press("ArrowLeft");
                    }
                    await page.keyboard.press(key);
                    assert.equal(await notes.locator("br").count(), 0, "remove the padded break");
                    assertSaved("join the physical lines and preserve adjacent raw cells", bytes("Read first verify tag"), await save(page));
                    await undo.click();
                    assertSaved("undo the join and restore its exact padded spelling", saved, await save(page));
                }
            }
            const literal = bytes("Read first +  \t\nthen return", '"1,1l,1"');
            await open(page, "protect-a-padded-literal-native-cell-" + format, literal, heading);
            assert.match(await notes.innerText(), /Read first \+/);
            assert(!await selectText(notes, "then return", true), "the padded literal stays protected");
            assertSaved("preserve the literal plus, tab, and line break", literal, await save(page));
        }
    }

    async function rangeEditsBeforeIncompleteRecord(page) {
        const heading = "Native table range before an incomplete final record";
        const attrs = '[format=csv,cols=3*,options=header]';
        const originalRows = 'Bolt,"Original A",Old next\nPin,Original B,Old other';
        const writtenRows = 'Bolt,"Fit, verify",Done\nPin,"Seal ""spare""",Target';
        const protectedRecord = 'Washer,Hold sealed,Keep,Spare,"Later, keep"';
        const bytes = (rows, extra = "") => documentBytes(heading, "", `${attrs}\n|===\nPart,Notes,Action\n${rows}\n\n${protectedRecord}${extra}\n|===\n\nAfter table.\n`, "crlf");
        const original = bytes(originalRows);
        const expected = bytes(writtenRows);
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock");
        const cell = (name) => table.getByRole("cell", {name, exact: true});
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        const clear = page.getByRole("button", {name: "Clear selected cells", exact: true});
        const shortcut = process.platform === "darwin" ? "Meta" : "Control";
        await open(page, "paste-before-incomplete-native-record", original, heading);
        await page.context().grantPermissions(["clipboard-read", "clipboard-write"], {origin: new URL(page.url()).origin});
        await cell("Original A").click();
        await cell("Keep").click({modifiers: ["Shift"]});
        assert.equal(await clear.count(), 0, "a rectangle cannot cross into the protected record");
        assertSaved("the rejected range leaves all original data intact", original, await save(page));

        await cell("Original A").click();
        await cell("Old other").click({modifiers: ["Shift"]});
        assert.equal(await clear.count(), 1, "earlier fully mapped cells support rectangle actions");
        await page.keyboard.press(shortcut + "+c");
        assert.equal(await page.evaluate(() => navigator.clipboard.readText()), "Original A\tOld next\nOriginal B\tOld other");
        await page.evaluate(() => navigator.clipboard.writeText('"Fit, verify"\tDone\n"Seal ""spare"""\tTarget'));
        await page.keyboard.press(shortcut + "+v");
        assert(await cell("Fit, verify").evaluate((element) => element.contains(element.ownerDocument.activeElement)), "focus returns to the first pasted cell");
        const saved = await save(page);
        assertSaved("range paste keeps the earlier and final record boundaries", expected, saved);
        await cell("Fit, verify").click();
        await cell("Target").click({modifiers: ["Shift"]});
        await clear.click();
        assertSaved("clear just the selected earlier fields", bytes('Bolt,"",\nPin,"",'), await save(page));
        await undo.click();
        assertSaved("one Undo restores the whole clear", expected, await save(page));
        await undo.click();
        assertSaved("one Undo restores the earlier pre-paste fields", original, await save(page));

        await open(page, "reopen-range-before-incomplete-native-record", saved, heading);
        assert(await selectText(cell('Seal "spare"'), 'Seal "spare"', false), "pasted fields stay visually editable");
        assert(!await selectText(cell("Hold sealed"), "Hold sealed", true), "the shared row stays protected until recovery");
        await page.getByRole("button", {name: "Complete final row", exact: true}).click();
        assertSaved("recover the hidden CSV field without changing the prior range", bytes(writtenRows, ',""'), await save(page));
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Bolt\s+Fit, verify\s+Done[\s\S]*Pin\s+Seal "spare"\s+Target[\s\S]*Washer\s+Hold sealed\s+Keep[\s\S]*Spare\s+Later, keep/);
        }
    }

    async function editNativeCellsBeforeIncompleteRecord(page, shared = false) {
        const heading = "Edit earlier rows in an incomplete table";
        const formats = [
            ["CSV", ",", '"Keep, label"', '"Later, keep"', '"Fit, verify"', '""'],
            ["TSV", "\t", '"Keep ""label"""', '"Later\nkeep"', '"Fit, verify"', '""'],
            ["DSV", "::", "Keep\\:: label", "Later\\:: keep", "Fit, verify", ""],
        ];
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock");
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        for (const [name, delimiter, raw, tail, replacement, empty] of formats) {
            const attrs = `[format=${name.toLowerCase()},cols=3*,options=header${name === "DSV" ? ',separator="::"' : ""}]`;
            const hidden = shared ? "Spare" : "Washer";
            const records = (completion) => {
                const incomplete = [hidden, tail].join(delimiter) + completion;
                return shared ? ["Washer", "Hold sealed", "Keep", incomplete].join(delimiter) : incomplete;
            };
            const body = (value, completion) => [
                attrs, "|===", ["Part", "Notes", "Action"].join(delimiter),
                ["Bolt", value, "Inspect"].join(delimiter), "",
                records(completion), "|===", "", "After table.\n",
            ].join("\n");
            const bytes = (value, completion = "") => documentBytes(heading, "", body(value, completion), "crlf");
            const original = bytes(raw);
            const expected = bytes(replacement);
            await open(page, "edit-before-incomplete-native-" + name, original, heading);
            if (shared) {
                const protectedCell = table.getByRole("cell", {name: "Hold sealed", exact: true});
                assert(!await selectText(protectedCell, "Hold sealed", true), "the shared unresolved record stays protected");
            }
            const cell = table.getByRole("cell", {name: /Keep.*label/});
            const visible = await cell.innerText();
            assert(await selectText(cell, visible, true), `${name} complete earlier field supports direct visual typing`);
            await page.keyboard.insertText("Fit, verify");
            await page.keyboard.press("Tab");
            const inspect = table.getByRole("cell", {name: "Inspect", exact: true});
            assert(await inspect.evaluate((element) => element.contains(element.ownerDocument.activeElement)), "Tab continues in the same complete row");
            const saved = await save(page);
            assertSaved("edit the complete field and preserve all incomplete native bytes", expected, saved);
            await undo.click();
            assertSaved("undo only the complete field edit", original, await save(page));
            await open(page, "reopen-before-incomplete-native-" + name, saved, heading);
            const edited = table.getByRole("cell", {name: "Fit, verify", exact: true});
            assert(await selectText(edited, "Fit, verify", false), "the earlier field stays editable after reopening");
            assert.equal(await table.getByRole("cell", {name: hidden, exact: true}).count(), 0);
            assert.equal(await page.getByRole("button", {name: "Convert to editable table", exact: true}).count(), 0);
            await page.getByRole("button", {name: "Complete final row", exact: true}).click();
            const completed = await save(page);
            assertSaved("complete the native record in a separate edit", bytes(replacement, delimiter + empty), completed);
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Bolt\s+Fit, verify\s+Inspect/);
                if (shared) assert.match(text, /Washer\s+Hold sealed\s+Keep/);
                assert.match(text, new RegExp(hidden + "\\s+Later(?:\\s+|,\\s+|::\\s+)keep[\\s\\S]*After table\\."));
            }
        }
    }

    async function completeNativeDataTableFinalRow(page, {reflowed = false, shared = false, multiple = false, quotedAcrossLines = false, formats} = {}) {
        const dialects = [
            {name: "CSV", separator: "::", properties: '[format=csv,cols="1,2,1",separator=::,options=header]', fence: "|===",
                raw: '"Keep ""spare"""', before: 'Keep "spare"', edit: 'Keep "labeled"', revised: '"Keep ""labeled"""', empty: '""'},
            {name: "TSV", separator: "\t", properties: '[format=tsv,cols="1,2,1",options=header]', fence: "!===",
                raw: '"Lift\nKeep in place"', before: "Keep in place", edit: "Keep under cover", revised: '"Lift\nKeep under cover"', empty: '""', nested: true},
            {name: "DSV", separator: "::", properties: '[cols="1,2,1",separator=::,options=header]', fence: ":===",
                raw: 'Secure\\:: carefully', before: "Secure:: carefully", edit: "Secure:: firmly", revised: 'Secure\\:: firmly', empty: ""},
        ];
        for (const { name, separator, properties, fence, raw, before, edit, revised, empty, nested } of dialects) {
            if (formats && !formats.includes(name)) continue;
            const heading = `Complete the ${name} inventory`;
            const earlier = reflowed ? [["Bolt", "Check"], ["Inspect", "Pin", "Spare", "Review"]] : [["Bolt", "Check", "Inspect"]];
            const records = earlier.map((fields) => fields.join(separator)).join("\n");
            const beforeIncomplete = shared ? separator : "\n";
            const betweenIncomplete = multiple ? "\n" : separator;
            const data = (field) => {
                if (quotedAcrossLines && name === "CSV") return `${field.slice(0, -1)} +\non file"`;
                return multiple && !quotedAcrossLines ? field.replaceAll("\n", " ") : field;
            };
            const tail = `Washer${betweenIncomplete}${data(raw)}`;
            const table = `${properties}\n${fence}\n${["Part", "Observation", "Action"].join(separator)}\n${records}${beforeIncomplete}${tail}\n${fence}\n`;
            const body = nested ? `Before table.\n\n[cols="3a,1",options=noheader]\n|===\n| Inner introduction.\n\n${table}\nInner conclusion.\n\n| Keep outer neighbor.\n|===\n\nAfter table.\n`
                : `Before table.\n\n${table}\nAfter table.\n`;
            const bytes = (source) => documentBytes(heading, "", source, "crlf");
            const original = bytes(body);
            const suffix = `${separator}${empty}`;
            const completed = body.replace(tail, `${tail}${suffix}`);
            await open(page, `open-incomplete-final-${name}-row`, original, heading);
            const canvas = preview(page);
            const wasmTable = canvas.locator(nested ? "table.tableblock table.tableblock" : "table.tableblock");
            const oldCell = wasmTable.getByRole("cell", {name: "Bolt", exact: true});
            assert.equal(await wasmTable.getByRole("cell", {name: "Washer", exact: true}).count(), 0);
            await oldCell.click();
            const repair = page.getByRole("button", {name: "Complete final row", exact: true});
            assert.equal(await repair.count(), 1, `${name} offers a visual row recovery`);
            assert(await repair.isEnabled());
            await repair.click();
            const newCell = wasmTable.getByRole("cell", {name: "Washer", exact: true});
            assert(await newCell.evaluate((element) => element.contains(element.ownerDocument.activeElement)), "the first restored field receives the caret");
            const after = await save(page);
            assertSaved(`append only the portable empty ${name} field`, bytes(completed), after);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved(`one Undo restores the original ${name} bytes`, original, await save(page));
            await open(page, `reopen-completed-final-${name}-row`, after, heading);
            const restored = wasmTable.locator(":scope > tbody > tr").last().locator(":scope > td");
            assert(await selectText(restored.nth(1), before, true), "the recovered data is natively editable");
            await page.keyboard.insertText(edit);
            await page.keyboard.press("Tab");
            assert(await restored.last().evaluate((element) => element.contains(element.ownerDocument.activeElement)), "Tab reaches the new empty cell");
            await page.keyboard.insertText("Retain");
            const written = body.replace(tail, `Washer${betweenIncomplete}${data(revised)}${separator}${empty ? '"Retain"' : "Retain"}`);
            const edited = await save(page);
            assertSaved(`edit the restored value and new ${name} cell with native delimiters`, bytes(written), edited);
            await open(page, `reopen-edited-final-${name}-row`, edited, heading);
            await restored.last().getByText("Retain", {exact: true}).waitFor();
            await canvas.getByText("After table.", {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Observation\s+Action[\s\S]*Bolt\s+Check\s+Inspect[\s\S]*Washer/);
                if (reflowed) assert.match(text, /Pin\s+Spare\s+Review/);
                assert(text.includes(edit));
                if (quotedAcrossLines && name === "CSV") assert.match(text, /on file/);
                assert.match(text, /Retain[\s\S]*After table\./);
                if (nested) {
                    assert.match(text, /Inner introduction\.\s+Keep outer neighbor\./);
                    assert.match(text, /Inner conclusion\./);
                }
            }
        }
    }

    async function editMultiCharacterDelimitedCells(page) {
        await checkDelimitedCells(page, [
            {
                name: "CSV with double colons",
                table: '.Component data\n[cols="2,1",separator=::,options=header]\n,====\nPart::Condition\n*Bolt*::  " Replace:: often "  \nWasher::"Keep ""spare"" available"\n,====\n',
                current: "Replace:: often",
                entry: 'Clean:: check "fit"',
                written: [" Replace:: often ", ' Clean:: check ""fit"" '],
                neighbor: /Washer\s+Keep "spare" available/,
            },
            {
                name: "DSV with double colons",
                table: '.Component data\n[separator=::,options=header]\n:===\nPart::Condition\nBolt::  Replace\\:: often  \nWasher::Keep spare available\n:===\n',
                current: "Replace:: often",
                entry: "Clean:: inspect:: replace",
                written: ["Replace\\:: often", "Clean\\:: inspect\\:: replace"],
                neighbor: /Washer\s+Keep spare available/,
            },
            {
                name: "TSV with two section signs",
                table: '.Component data\n[format=tsv,separator=§§,options=header]\n|===\nPart§§Condition\nBolt§§Replace often\nWasher§§Keep spare available\n|===\n',
                current: "Replace often",
                entry: "Clean §§ inspect",
                written: ["Replace often", '"Clean §§ inspect"'],
                neighbor: /Washer\s+Keep spare available/,
            },
        ]);
    }

    async function checkDelimitedCells(page, formats) {
        for (const { name, table: source, current, entry, written, neighbor } of formats) {
            const heading = `Edit ${name} without converting it`;
            const original = documentBytes(heading, "", `Before.\n\n${source}\nAfter.\n`, "crlf");
            const expected = documentBytes(heading, "", `Before.\n\n${source.replace(...written)}\nAfter.\n`, "crlf");
            await open(page, `edit-${name}-data-cell`, original, heading);
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock");
            const cell = table.getByRole("cell", { name: current, exact: true });
            await cell.click();
            assert(await selectText(cell, current, true), `${name} text can be selected and edited directly`);
            await page.keyboard.insertText(entry);
            const changed = await save(page);
            assertSaved(`edit only the selected ${name} field and preserve exact delimiters`, expected, changed);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved(`undo the ${name} cell edit in one step`, original, await save(page));
            await open(page, `reopen-edited-${name}-data-cell`, changed, heading);
            await table.getByRole("columnheader", {name: "Condition", exact: true}).waitFor();
            await table.getByRole("cell", {name: entry, exact: true}).waitFor();
            await canvas.getByText("After.", {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Condition/);
                assert(text.includes(entry));
                assert.match(text, neighbor);
                assert.match(text, /After\./);
            }
        }
    }

    async function editQuotedMultilineCell(page) {
        for (const [format, split, custom] of [["csv", "::", ",separator=::"], ["tsv", "\t", ""]]) {
            const heading = `Wrapped ${format.toUpperCase()} component instructions`;
            const body = [
                "Before.", "", ".Component data",
                `[cols="1,3,2",format=${format}${custom},options=header]`, "|===",
                ["Part", "Condition", "Action"].join(split),
                ["*Bolt*", '"Check the ""threads""\ncarefully before use"', "Retain all fasteners"].join(split),
                ["Washer", "Keep a spare", "Inspect surface"].join(split),
                "|===", "", "After.", "",
            ].join("\n");
            const original = documentBytes(heading, "", body, "crlf");
            const revised = documentBytes(heading, "", body.replace("carefully before use", "and confirm kit fit"), "crlf");
            await open(page, `raw-quoted-multiline-${format}`, original, heading);
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock");
            const cell = table.getByRole("cell", {name: 'Check the "threads" carefully before use', exact: true});
            await cell.click();
            assert(await selectText(cell, "carefully before use", true), `the second physical line is editable in the quoted ${format} cell`);
            await page.keyboard.insertText("and confirm kit fit");
            const changed = await save(page);
            assertSaved("edit the quoted field without rewriting its line ending, quotes, delimiters, or neighbors", revised, changed);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the quoted multiline cell edit", original, await save(page));
            await open(page, `reopen-quoted-multiline-${format}`, changed, heading);
            const renamed = table.getByRole("cell", {name: 'Check the "threads" and confirm kit fit', exact: true});
            await renamed.waitFor();
            assert(await selectText(renamed, "and confirm kit fit", true), `the reopened quoted ${format} field remains editable`);
            await table.getByRole("cell", {name: "Retain all fasteners", exact: true}).waitFor();
            await table.getByRole("cell", {name: "Inspect surface", exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Condition\s+Action/);
                assert.match(text, /Bolt\s+Check the "threads"/);
                assert.match(text, /and confirm kit fit/);
                assert.match(text, /Retain all fasteners/);
                assert.match(text, /Washer\s+Keep a spare\s+Inspect surface/);
                assert.match(text, /After\./);
            }
        }
    }

    async function insertHardBreakInQuotedCsv(page) {
        const heading = "Line breaks in component instructions";
        const body = [
            "Before.", "", ".Component data",
            '[cols="1,3,2",format=csv,separator=::,options=header]', "|===",
            "Part::Condition::Action",
            '*Bolt*::"Check the ""threads"" carefully before use"::Retain all fasteners',
            'Washer::"*Store in carton\nand check fit afterwards*"::Inspect surface',
            "|===", "", "After.", "",
        ].join("\n");
        const bytes = (text) => documentBytes(heading, "", text, "crlf");
        const first = body.replace('""threads"" carefully', '""threads"" +\ncarefully');
        const continued = first.replace("\ncarefully before use", "\nThen carefully before use");
        const final = continued.replace("check fit afterwards", "check fit +\nafterwards");
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        await open(page, "hard-break-in-quoted-csv", bytes(body), heading);
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock");
        const bolt = table.getByRole("cell", {name: 'Check the "threads" carefully before use', exact: true});
        await bolt.click();
        assert(await selectText(bolt, 'Check the "threads"', false));
        await page.keyboard.press("Shift+Enter");
        assertSaved("insert one explicit hard break at the caret inside the quoted CSV field", bytes(first), await save(page));
        await bolt.locator("br[data-edit-hard-break]").waitFor({state: "attached"});
        assert.match(await bolt.innerText(), /Check the "threads"\ncarefully before use/);
        await undo.click();
        assertSaved("undo the inserted CSV hard break in one step", bytes(body), await save(page));

        await bolt.click();
        assert(await selectText(bolt, 'Check the "threads"', false));
        await page.keyboard.press("Shift+Enter");
        await page.keyboard.insertText("Then ");
        assertSaved("resume typing at the start of the new line", bytes(continued), await save(page));

        const washer = table.getByRole("cell", {name: "Store in carton and check fit afterwards", exact: true});
        await washer.click();
        assert(await selectText(washer, "and check fit ", false));
        await page.keyboard.press("Shift+Enter");
        await washer.locator("strong br[data-edit-hard-break]").waitFor({state: "attached"});
        assert.match(await washer.innerText(), /and check fit\nafterwards/);
        const saved = await save(page);
        assertSaved("add a break to an already multiline quoted strong field and preserve adjacent cells", bytes(final), saved);
        await open(page, "reopen-hard-break-in-quoted-csv", saved, heading);
        await table.getByRole("cell", {name: 'Check the "threads" Then carefully before use', exact: true}).locator("br").waitFor({state: "attached"});
        await washer.locator("strong br").waitFor({state: "attached"});
        await table.getByRole("cell", {name: "Retain all fasteners", exact: true}).waitFor();
        await table.getByRole("cell", {name: "Inspect surface", exact: true}).waitFor();
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Bolt[^\n]*Check the "threads"[^\n]*Retain all fasteners\n +Then carefully before use/);
            assert.match(text, /Washer[^\n]*Store in carton and check fit[^\n]*Inspect surface\n +afterwards/);
            assert.match(text, /After\./);
        }
    }

    async function resumeTypingAfterQuotedCsvBreak(page) {
        const heading = "Checks in component instructions";
        const body = '[cols="1,3,2",format=csv,options=header]\n|===\nPart,Condition,Action\nBolt,"Check voltage + pin polarity",Retain all fasteners\n|===\n';
        const revised = body.replace("voltage + pin polarity", "voltage + +\nConfirm pin polarity");
        const expected = documentBytes(heading, "", revised, "crlf");
        await open(page, "hard-break-next-to-literal-plus", documentBytes(heading, "", body, "crlf"), heading);
        const table = preview(page).locator("table.tableblock");
        const initial = table.getByRole("cell", {name: "Check voltage + pin polarity", exact: true});
        await initial.click();
        assert(await selectText(initial, "Check voltage +", false));
        await page.keyboard.press("Shift+Enter");
        await page.keyboard.insertText("Confirm ");
        const saved = await save(page);
        assertSaved("typing resumes after the new hard break beside a literal plus", expected, saved);
        await open(page, "reopen-hard-break-next-to-literal-plus", saved, heading);
        const edited = table.getByRole("cell", {name: "Check voltage + Confirm pin polarity", exact: true});
        await edited.locator("br").waitFor({state: "attached"});
        assert.match(await edited.innerText(), /Check voltage \+\nConfirm pin polarity/);
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Bolt[^\n]*Check voltage \+[^\n]*Retain all fasteners\n +Confirm pin polarity/);
        }
    }

    async function resumeTypingAfterCustomTsvBreak(page) {
        const heading = "Line breaks in nested component notes";
        const body = [
            "Before table.", "", '[cols="3a,1",options=noheader]', "|===", "| Inner introduction.", "",
            '[cols="1,3,2",format=tsv,separator=::,options=header]', "!===", "Part::Condition::Action",
            'Bolt::"*Set torque\nand check fit afterwards*"::Retain fasteners',
            "Washer::Check thread::Inspect surface", "!===", "", "Inner conclusion.", "", "| Keep outer neighbor.",
            "|===", "", "After table.", "",
        ].join("\n");
        const bytes = (text) => documentBytes(heading, "", text, "crlf");
        const split = body.replace("check fit afterwards", "check fit +\nafterwards");
        const expected = bytes(split.replace("\nafterwards*", "\nVerify afterwards*"));
        await open(page, "edit-hard-break-in-nested-custom-tsv", bytes(body), heading);
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock table.tableblock");
        const notes = table.locator(":scope > tbody > tr").first().locator("td").nth(1);
        assert(await selectText(notes, "and check fit ", false));
        await page.keyboard.press("Shift+Enter");
        assert(await notes.evaluate((cell) => cell.contains(cell.ownerDocument.activeElement)));
        await notes.locator("strong br[data-edit-hard-break]").waitFor({state: "attached"});
        await page.keyboard.insertText("Verify ");
        const saved = await save(page);
        assertSaved("typing continues inside the styled nested TSV field", expected, saved);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo only text after the nested TSV break", bytes(split), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the nested TSV hard break", bytes(body), await save(page));
        await open(page, "reopen-hard-break-in-nested-custom-tsv", saved, heading);
        assert.match(await notes.innerText(), /Set torque and check fit\nVerify afterwards/);
        assert(await notes.locator("strong").getByText("Verify afterwards", {exact: false}).count());
        await canvas.getByText("Keep outer neighbor.", {exact: true}).waitFor();
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Bolt[^\n]*Set torque and check fit[^\n]*Retain fasteners\n +Verify afterwards/);
            assert.match(text, /Washer\s+Check thread\s+Inspect surface[\s\S]*Inner conclusion\.[\s\S]*After table\./);
        }
    }

    async function editHardBreakInReflowedDelimitedTable(page) {
        const heading = "Line breaks inside reflowed records";
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        for (const [format, separator] of [["csv", "::"], ["tsv", "\t"]]) {
            const record = (cells) => cells.join(separator) + "\n";
            const before = '[cols="1,2,3",format=' + format + `,separator="${separator}",options="header,footer"]\n|===\n`
                + record(["Part", "Notes", "Action"])
                + record(["Bolt", "Keep seat"]);
            const after = record(["End", "Complete", "Review"]) + "|===\n\nAfter table.\n";
            const recordWith = (value) => record([`"${value}"`, "Washer", "Keep a spare", "Inspect surface"]);
            const original = bytes(before + recordWith("Check voltage pin polarity") + after);
            const inserted = bytes(before + recordWith("Check voltage +\npin polarity") + after);
            const expected = bytes(before + recordWith("Check voltage +\nConfirm pin polarity") + after);
            const joined = bytes(before + recordWith("Check voltage Confirm pin polarity") + after);
            await open(page, `edit-break-in-reflowed-${format}`, original, heading);
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock");
            const instruction = table.locator(":scope > tbody > tr").first().locator("td").last();
            await instruction.click();
            assert(await selectText(instruction, "Check voltage ", false));
            await page.keyboard.press("Shift+Enter");
            await instruction.locator("br[data-edit-hard-break]").waitFor({state: "attached"});
            await page.keyboard.insertText("Confirm ");
            const saved = await save(page);
            assertSaved(`type after the new hard break without moving any ${format} fields`, expected, saved);
            const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
            await undo.click();
            assertSaved(`undo typing separately from adding the ${format} break`, inserted, await save(page));
            await undo.click();
            assertSaved(`undo restores the exact reflowed ${format} records`, original, await save(page));
            await open(page, `reopen-reflowed-${format}-hard-break`, saved, heading);
            assert.match(await instruction.innerText(), /Check voltage\nConfirm pin polarity/);
            for (const key of ["Backspace", "Delete"]) {
                await instruction.click();
                const placed = await instruction.evaluate((cell, key) => {
                    const document = cell.ownerDocument;
                    const walker = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
                    const text = key === "Delete" ? "Check voltage" : "Confirm pin polarity";
                    while (walker.nextNode()) {
                        const node = walker.currentNode;
                        const index = node.data.indexOf(text);
                        if (index < 0) continue;
                        document.getSelection().collapse(node, index + (key === "Delete" ? text.length : 0));
                        return true;
                    }
                    return false;
                }, key);
                assert(placed, `place the caret alongside the break for ${key}`);
                await page.keyboard.press(key);
                assertSaved(`${key} joins the text without rewriting its neighbors`, joined, await save(page));
                await undo.click();
                assertSaved(`one Undo restores the hard break removed by ${key}`, expected, await save(page));
            }
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Bolt[^\n]*Keep seat[^\n]*Check voltage\n +Confirm pin polarity/);
                assert.match(text, /Washer\s+Keep a spare\s+Inspect surface[\s\S]*End\s+Complete\s+Review/);
            }
        }
    }

    async function insertAdjacentHardBreakInCustomTsv(page) {
        const heading = "Blank line in component instructions";
        const body = '[cols="1,3,2",format=tsv,separator=::,options=header]\n|===\nPart::Condition::Action\nBolt::"*Inspect threads +\nfrom inside*"::Retain fasteners\nWasher::Check thread::Inspect surface\n|===\n\nAfter table.\n';
        const bytes = (text) => documentBytes(heading, "", text, "crlf");
        const split = body.replace("Inspect threads +\n", "Inspect threads +\n +\n");
        const expected = bytes(split.replace("from inside*", "Then from inside*"));
        await open(page, "open-tsv-with-an-existing-hard-break", bytes(body), heading);
        const table = preview(page).locator("table.tableblock");
        const notes = table.locator(":scope > tbody > tr").first().locator("td").nth(1);
        await notes.click();
        const positioned = await notes.evaluate((cell) => {
            const document = cell.ownerDocument;
            const nodes = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
            while (nodes.nextNode()) {
                const node = nodes.currentNode;
                const index = node.data.indexOf("from inside");
                if (index < 0) continue;
                document.getSelection().collapse(node, index);
                return true;
            }
            return false;
        });
        assert(positioned);
        await page.keyboard.press("Shift+Enter");
        assert.equal(await notes.locator("strong br[data-edit-hard-break]").count(), 2,
            "Shift+Enter at the start of the existing line creates a visible blank line");
        assert(await notes.evaluate((cell) => cell.contains(cell.ownerDocument.activeElement)));
        await page.keyboard.insertText("Then ");
        const saved = await save(page);
        assertSaved("typing resumes after both explicit breaks without changing other TSV fields", expected, saved);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo only text after the new blank line", bytes(split), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("one Undo restores the original single TSV hard break", bytes(body), await save(page));
        await open(page, "reopen-tsv-with-adjacent-hard-breaks", saved, heading);
        assert.match(await notes.innerText(), /Inspect threads\n\nThen from inside/);
        assert.equal(await notes.locator("strong br").count(), 2);
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Bolt[^\n]*Inspect threads[^\n]*Retain fasteners\n(?:[ \t]*\n)+ +Then from inside/);
            assert.match(text, /Washer\s+Check thread\s+Inspect surface[\s\S]*After table\./);
        }

        await open(page, "insert-before-the-existing-tsv-break", bytes(body), heading);
        assert(await selectText(notes, "Inspect threads", false));
        await page.keyboard.press("Shift+Enter");
        assert.equal(await notes.locator("strong br[data-edit-hard-break]").count(), 2);
        await page.keyboard.insertText("Verify alignment");
        const inserted = await save(page);
        assertSaved("typing fills the line before the existing hard break",
            bytes(split.replace(" +\nfrom inside*", "Verify alignment +\nfrom inside*")), inserted);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo text between the two breaks", bytes(split), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo only the break inserted before the existing one", bytes(body), await save(page));
        await open(page, "reopen-tsv-with-a-line-between-the-breaks", inserted, heading);
        assert.match(await notes.innerText(), /Inspect threads\nVerify alignment\nfrom inside/);
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Bolt[^\n]*Inspect threads[^\n]*Retain fasteners\n +Verify alignment\n +from inside/);
        }
    }

    async function resumeTypingAfterNativeDsvBreak(page, separator = "::", token = "pass:[<br>]", {reflowed = false, escaped = false} = {}) {
        const heading = separator === ":" ? "Default DSV component notes" : "Native delimiter-separated component notes";
        const custom = separator === ":" ? "" : `,separator=${separator}`;
        const written = escaped ? `Inspect\\${separator} threads` : "Inspect threads";
        const shown = escaped ? `Inspect${separator} threads` : "Inspect threads";
        const checks = [`${written} before use`, "Retain fasteners"];
        const washer = ["Washer", `Check \\${separator} thread`, "Inspect surface"];
        const records = reflowed ? [["Bolt"], [...checks, ...washer]] : [["Bolt", ...checks], washer];
        const body = [
            "Before table.", "", `[cols="1,3,2",format=dsv${custom},options="header,footer"]`, "|===",
            ["Part", "Condition", "Action"].join(separator),
            ...records.map((fields) => fields.join(separator)),
            ["Totals", "Parts counted", "Complete"].join(separator), "|===", "", "After table.", "",
        ].join("\n");
        const bytes = (text) => documentBytes(heading, "", text, "crlf");
        const broken = body.replace(`${written} before use`, `${written}${token}before use`);
        const expected = bytes(broken.replace(`${token}before use`, `${token}Then before use`));
        await open(page, "hard-break-in-a-native-dsv-field", bytes(body), heading);
        const table = preview(page).locator("table.tableblock");
        const notes = table.locator(":scope > tbody > tr").first().locator("td").nth(1);
        assert(await selectText(notes, shown, false));
        await page.keyboard.press("Shift+Enter");
        assert.equal(await notes.locator("br[data-edit-hard-break]").count(), 1, "the portable DSV line break renders in place");
        assert(await notes.evaluate((cell) => cell.contains(cell.ownerDocument.activeElement)));
        await page.keyboard.insertText("Then ");
        const saved = await save(page);
        assertSaved("typing preserves the DSV record and the neighboring escaped separator", expected, saved);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo only text after the DSV hard break", bytes(broken), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the DSV hard break without changing the table", bytes(body), await save(page));
        await open(page, "reopen-edited-native-dsv-break", saved, heading);
        assert.match(await notes.innerText(), new RegExp(`${shown}\\nThen before use`));
        assert(await selectText(notes, "Then before use", false), "the reopened field remains directly editable");
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, new RegExp(`Bolt[^\\n]*${shown}[^\\n]*Retain fasteners\\n +Then before use`));
            assert.match(text, new RegExp(`Washer\\s+Check ${separator} thread\\s+Inspect surface[\\s\\S]*Totals\\s+Parts counted\\s+Complete[\\s\\S]*After table\\.`));
        }
    }

    async function editContinuedDsvEscapedField(page, padded = false) {
        const heading = "Edit a continued delimiter-separated field";
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        for (const separator of [":", "::"]) {
            const record = (fields) => fields.join(separator) + "\n";
            const padding = padded ? " \t " : "";
            const indent = padded ? "  " : "";
            const continued = `Inspect\\${separator}${padding}\n${indent}surface`;
            const body = `[format=dsv,cols="1,3,2",separator="${separator}",options="header,footer"]\n|===\n`
                + record(["Part", "Instruction", "Action"])
                + record(["Bolt", continued, "Retain fasteners"])
                + record(["Washer", "Hold part", "Review hardware"])
                + record(["End", "Complete", "Sign off"]) + "|===\n\nAfter table.\n";
            const original = bytes(body);
            const first = body.replace("Inspect", "Check");
            const expected = bytes(first.replace("surface", "upper face"));
            await open(page, `edit-text-across-a-${separator.length}-character-continued-dsv-escape`, original, heading);
            const table = preview(page).locator("table.tableblock");
            const notes = table.locator(":scope > tbody > tr").first().locator("td").nth(1);
            await notes.click();
            assert(await selectText(notes, "Inspect", true), "text before the continued escape is editable");
            await page.keyboard.insertText("Check");
            const firstSaved = await save(page);
            assertSaved("edit before the continued delimiter without moving the raw escape", bytes(first), firstSaved);
            await undo.click();
            assertSaved("undo editing before the escape to restore the original raw bytes", original, await save(page));
            await open(page, `reopen-first-continued-dsv-edit-${separator.length}`, firstSaved, heading);
            await notes.click();
            assert(await selectText(notes, "surface", true), "text after the continued escape is editable");
            await page.keyboard.insertText("upper face");
            const saved = await save(page);
            assertSaved("edit past the continued delimiter and keep adjacent fields and records exact", expected, saved);
            await undo.click();
            assertSaved("undo only editing after the escape", bytes(first), await save(page));
            await open(page, `reopen-edited-continued-dsv-${separator.length}`, saved, heading);
            await table.getByRole("cell", {name: `Check${separator} upper face`, exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, new RegExp(`Bolt\\s+Check${separator}\\s+upper face\\s+Retain fasteners`));
                assert.match(text, /Washer\s+Hold part\s+Review hardware[\s\S]*End\s+Complete\s+Sign off/);
            }
        }
    }

    async function editHardBreakInsideContinuedDsvField(page) {
        const heading = "Insert and remove a hard break within a continued DSV field";
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        for (const [separator, token] of [[":", "+++<br>+++"], ["::", "pass:[<br>]"]]) {
            const record = (fields) => fields.join(separator) + "\n";
            const source = `[format=dsv,cols="1,3,2",separator="${separator}",options="header,footer"]\n|===\n`
                + record(["Part", "Instruction", "Action"])
                + record(["Bolt", `Inspect\\${separator} \t \n  pin threads before use`, "Retain fasteners"])
                + record(["Washer", `Check \\${separator} label`, "Review hardware"])
                + record(["End", "Complete", "Sign off"]) + "|===\n\nAfter table.\n";
            const original = bytes(source);
            const broken = source.replace("pin threads before use", `pin threads${token}before use`);
            const expected = bytes(broken.replace("before use", "Then before use"));
            await open(page, `hard-break-in-continued-${separator.length}-character-dsv`, original, heading);
            const table = preview(page).locator("table.tableblock");
            const notes = table.locator(":scope > tbody > tr").first().locator("td").nth(1);
            const breaks = notes.locator("br[data-edit-hard-break]");
            assert(await selectText(notes, "pin threads", false));
            await page.keyboard.press("Shift+Enter");
            assert.equal(await breaks.count(), 1, "the second physical line now has a visible hard break");
            assert(await notes.evaluate((cell) => cell.contains(cell.ownerDocument.activeElement)));
            await page.keyboard.insertText("Then ");
            const saved = await save(page);
            assertSaved("type after the break while preserving continuation padding and adjacent fields", expected, saved);
            await undo.click();
            assertSaved("undo typing after the continued DSV break", bytes(broken), await save(page));
            await undo.click();
            assertSaved("undo the hard break while preserving the original soft continuation", original, await save(page));
            await open(page, `reopen-continued-${separator.length}-character-dsv-break`, saved, heading);
            assert.match(await notes.innerText(), new RegExp(`Inspect${separator}\\s+pin threads\\nThen before use`));
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, new RegExp(`Bolt[^\\n]*Inspect${separator} pin threads[^\\n]*Retain fasteners\\n(?:[ \\t]*\\n)* +Then before use`));
                assert.match(text, new RegExp(`Washer\\s+Check ${separator} label\\s+Review hardware[\\s\\S]*End\\s+Complete\\s+Sign off[\\s\\S]*After table\\.`));
            }
            const joined = bytes(source.replace("before use", "Then before use"));
            for (const key of ["Backspace", "Delete"]) {
                if (key === "Backspace") {
                    assert(await selectText(notes, "Then before use", true));
                    await page.keyboard.press("ArrowLeft");
                } else {
                    assert(await selectText(notes, "pin threads", false));
                }
                await page.keyboard.press(key);
                assert.equal(await breaks.count(), 0, `${key} removes the hard break inside the continued field`);
                assertSaved(`${key} preserves the original continued field and its neighbors`, joined, await save(page));
                await undo.click();
                assertSaved(`one Undo restores the hard break removed by ${key}`, saved, await save(page));
            }
            await open(page, `reopen-joined-continued-dsv-${separator.length}`, joined, heading);
            assert(await selectText(notes, "Then before use", false), "the joined field remains editable");
        }
    }

    async function removeNativeDsvHardBreaks(page, escaped = false) {
        const heading = "Join instructions in native DSV";
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        for (const [separator, token, reflowed] of [[":", "+++<br>+++", false], ["::", "pass:[<br>]", true]]) {
            const record = (fields) => fields.join(separator) + "\n";
            const written = escaped ? `Inspect\\${separator} threads` : "Inspect threads";
            const shown = escaped ? `Inspect${separator} threads` : "Inspect threads";
            const instruction = `${written}${token}before use`;
            const checks = [instruction, "Retain fasteners"];
            const washer = ["Washer", `Check \\${separator} thread`, "Inspect surface"];
            const records = reflowed ? [["Bolt"], [...checks, ...washer]] : [["Bolt", ...checks], washer];
            const source = `[cols="1,3,2",format=dsv,separator="${separator}",options="header,footer"]\n|===\n`
                + record(["Part", "Instruction", "Action"]) + records.map(record).join("")
                + record(["End", "Complete", "Review"]) + "|===\n\nAfter table.\n";
            const original = bytes(source);
            const expected = bytes(source.replace(instruction, `${written} before use`));
            await open(page, `remove-a-${separator.length}-character-delimited-dsv-break`, original, heading);
            const table = preview(page).locator("table.tableblock");
            const notes = table.locator(":scope > tbody > tr").first().locator("td").nth(1);
            let saved;
            for (const key of ["Backspace", "Delete"]) {
                await notes.click();
                await notes.locator("br[data-edit-hard-break]").waitFor({state: "attached"});
                const placed = await notes.evaluate((cell, {key, shown}) => {
                    const document = cell.ownerDocument;
                    const walker = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
                    const text = key === "Delete" ? shown : "before use";
                    while (walker.nextNode()) {
                        const node = walker.currentNode;
                        const index = node.data.indexOf(text);
                        if (index < 0) continue;
                        document.getSelection().collapse(node, index + (key === "Delete" ? text.length : 0));
                        return true;
                    }
                    return false;
                }, {key, shown});
                assert(placed, `place the caret alongside the native DSV break for ${key}`);
                await page.keyboard.press(key);
                assert.equal(await notes.locator("br").count(), 0, `${key} removes the DSV break`);
                const caret = await notes.evaluate((cell) => {
                    const selection = cell.ownerDocument.getSelection();
                    const prefix = cell.ownerDocument.createRange();
                    prefix.selectNodeContents(cell);
                    prefix.setEnd(selection.anchorNode, selection.anchorOffset);
                    return prefix.toString();
                });
                assert.equal(caret, key === "Backspace" ? `${shown} ` : shown);
                saved = await save(page);
                assertSaved(`${key} joins the DSV field and preserves its adjacent raw fields`, expected, saved);
                await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
                assertSaved(`one Undo restores the original native DSV break removed by ${key}`, original, await save(page));
            }
            await open(page, `reopen-joined-dsv-${separator.length}`, saved, heading);
            await table.getByRole("cell", {name: `${shown} before use`, exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, new RegExp(`Bolt[^\\n]*${shown} before use[^\\n]*Retain fasteners`));
                assert.match(text, new RegExp(`Washer\\s+Check ${separator} thread\\s+Inspect surface[\\s\\S]*End\\s+Complete\\s+Review`));
            }
        }
    }

    async function protectEscapedNativeDsvHardBreak(page) {
        for (const separator of [":", "::"]) {
            const heading = "Protect an escaped DSV separator";
            const body = [
                `[cols="1,3",format=dsv,separator=${separator},options=header]`, "|===",
                ["Part", "Condition"].join(separator),
                ["Washer", `Check \\${separator}\nthread`].join(separator), "|===", "",
            ].join("\n");
            const original = documentBytes(heading, "", body, "crlf");
            await open(page, `keep-escaped-separator-${separator.length}`, original, heading);
            const table = preview(page).locator("table.tableblock");
            const escaped = table.getByRole("cell", {name: `Check ${separator} thread`, exact: true});
            assert(await selectText(escaped, `Check ${separator}`, false));
            await page.keyboard.press("Shift+Enter");
            assert.equal(await escaped.locator("br").count(), 0);
            assertSaved("keep the escaped separator and its field intact", original, await save(page));
        }
    }

    async function renderContinuedDsvEscapedField(page) {
        const heading = "Native DSV field continuation";
        for (const separator of [":", "::"]) {
            const record = (fields) => fields.join(separator);
            const body = [
                `[format=dsv,separator="${separator}",cols="1,3,2",options=header]`, "|===",
                record(["Part", "Notes", "Action"]),
                record(["Bolt", `Mark \\${separator}  `]),
                record(["  continue here", "Pack bolts"]),
                record(["Washer", "Inspect surface", "Keep washers"]), "|===", "", "After table.", "",
            ].join("\n");
            const original = documentBytes(heading, "", body, "crlf");
            const table = preview(page).locator("table.tableblock");
            const rows = table.locator(":scope > tbody > tr");
            const expected = [
                ["Bolt", `Mark ${separator} continue here`, "Pack bolts"],
                ["Washer", "Inspect surface", "Keep washers"],
            ];
            const assertTable = async () => {
                await table.getByRole("cell", {name: "Keep washers", exact: true}).waitFor();
                assert.equal(await rows.count(), expected.length);
                for (const [index, fields] of expected.entries()) {
                    const cells = await rows.nth(index).locator(":scope > td").allTextContents();
                    assert.deepEqual(cells.map((cell) => cell.trim().replaceAll(/\s+/g, " ")), fields);
                }
            };
            await open(page, `display-continued-dsv-${separator.length}`, original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await assertTable();
            assertSaved("the continued cell preserves its original escape and padding", original, await save(page));
            await open(page, `reopen-continued-dsv-${separator.length}`, original, heading);
            await assertTable();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, new RegExp(`Bolt\\s+Mark ${separator} continue here\\s+Pack bolts`));
                assert.match(text, /Washer\s+Inspect surface\s+Keep washers[\s\S]*After table\./);
            }
        }
    }

    async function renderNativeTsvWithTerminalTabs(page) {
        const heading = "Native TSV records";
        for (const [format, registration] of [["tsv", ""], ["csv", ",separator=\\t"]]) {
            const body = [
                `[format=${format}${registration},cols="1,3",options=header]`, "|===",
                "Part\tAction", "Bolt\t\t  ", "Inspect after fitting", 'Washer\t""',
                "Pin\tReview before storing", "|===", "", "After table.", "",
            ].join("\n");
            const bytes = text => documentBytes(heading, "", text, "crlf");
            const original = bytes(body);
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock");
            const rows = table.locator(":scope > tbody > tr");
            const assertTable = async () => {
                await table.getByRole("cell", {name: "Review before storing", exact: true}).waitFor();
                assert.equal(await rows.count(), 3);
                assert.deepEqual(await rows.nth(0).locator(":scope > td").allTextContents(), ["Bolt", "Inspect after fitting"]);
                assert.deepEqual(await rows.nth(1).locator(":scope > td").allTextContents(), ["Washer", ""]);
                assert.deepEqual(await rows.nth(2).locator(":scope > td").allTextContents(), ["Pin", "Review before storing"]);
            };
            await open(page, `display-terminal-tabs-${format}`, original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await assertTable();
            assert(await selectText(canvas.getByText("After table.", {exact: true}), "After ", false));
            await page.keyboard.insertText("the ");
            const edited = bytes(body.replace("After table.", "After the table."));
            assertSaved("typing beside the table retains trailing tabs and quoted empty fields", edited, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the neighboring edit without normalizing TSV source", original, await save(page));
            await open(page, `reopen-terminal-tabs-${format}`, original, heading);
            await assertTable();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Bolt\s+Inspect after fitting[\s\S]*Washer[\s\S]*Pin\s+Review before storing[\s\S]*After table\./);
            }
        }
    }

    async function renderAuthoredBreakInFilteredDataCell(page) {
        const heading = "Native table field breaks";
        for (const [format, split, registration, raw, before] of [
            ["dsv", ":", "", "Check \\:+++<br>+++next", "Check :"],
            ["dsv", "::", ",separator=::", "Check \\::pass:[<br>]next", "Check ::"],
            ["csv", ",", "", '"Check ""fitting""+++<br>+++next"', 'Check "fitting"'],
            ["tsv", "\t", "", '"Check ""fitting""pass:[<br>]next"', 'Check "fitting"'],
        ]) {
            const body = [
                `[format=${format}${registration},cols="1,3",options=header]`, "|===",
                `Part${split}Notes`, `Bolt${split}${raw}`, `Pin${split}Keep nearby`, "|===", "", "After table.", "",
            ].join("\n");
            const original = documentBytes(heading, "", body, "crlf");
            const table = preview(page).locator("table.tableblock");
            const field = table.locator(":scope > tbody > tr").first().locator(":scope > td").nth(1);
            const assertBreak = async () => {
                await field.locator("br").waitFor({state: "attached"});
                assert.equal(await field.innerText(), `${before}\nnext`);
                await table.getByRole("cell", {name: "Keep nearby", exact: true}).waitFor();
            };
            await open(page, `display-break-in-filtered-${format}-${split.length}`, original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await assertBreak();
            const saved = await save(page);
            assertSaved("keep the break macro, delimiter escaping and quotes byte-for-byte", original, saved);
            await open(page, `reopen-break-in-filtered-${format}-${split.length}`, saved, heading);
            await assertBreak();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                const printedBefore = before.replaceAll(/[.*+?^${}()|[\]\\]/g, "\\$&");
                assert.match(text, new RegExp(String.raw`Bolt[^\n]*${printedBefore}[ \t]*\n[ \t]*next`));
                assert.match(text, /Pin\s+Keep nearby[\s\S]*After table\./);
            }
        }
    }

    async function removeHardBreaksInQuotedDataCells(page) {
        for (const [format, split, custom] of [["csv", "::", ",separator=::"], ["tsv", "\t", ""]]) {
            const heading = `Join ${format.toUpperCase()} component instructions`;
            const prefix = format === "csv" ? 'Inspect the "threads"' : "Inspect the threads";
            const detail = format === "csv"
                ? '"Inspect the ""threads"" +\ncarefully before use +\nthen check stock"'
                : '"*Inspect the threads +\n  carefully before use*"';
            const updated = format === "csv"
                ? '"Inspect the ""threads"" carefully before use +\nthen check stock"'
                : '"*Inspect the threads carefully before use*"';
            const body = [
                "Before.", "", ".Component data",
                `[cols="1,3,2",format=${format}${custom},options="header,footer"]`, "|===",
                ["Part", "Instruction", "Record"].join(split),
                ["Bolt", detail, "Retain all fasteners"].join(split),
                ["Washer", "Hold part", "Inspect surface"].join(split),
                ["Totals", "Parts counted", "Complete"].join(split), "|===", "", "After.", "",
            ].join("\n");
            const bytes = (text) => documentBytes(heading, "", text, "crlf");
            const original = bytes(body);
            const revised = bytes(body.replace(detail, updated));
            await open(page, `remove-${format}-hard-break`, original, heading);
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock");
            const instruction = table.locator(":scope > tbody > tr").first().locator("td").nth(1);
            const remaining = format === "csv" ? 1 : 0;
            let saved;
            for (const key of ["Backspace", "Delete"]) {
                await instruction.click();
                const moved = await instruction.evaluate((cell, {key, prefix}) => {
                    const document = cell.ownerDocument;
                    const walker = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
                    const part = key === "Delete" ? prefix : "carefully before use";
                    while (walker.nextNode()) {
                        const node = walker.currentNode;
                        const at = node.data.indexOf(part);
                        if (at < 0) continue;
                        const range = document.createRange();
                        range.setStart(node, at + (key === "Delete" ? part.length : 0));
                        range.collapse(true);
                        const selection = document.getSelection();
                        selection.removeAllRanges();
                        selection.addRange(range);
                        return true;
                    }
                    return false;
                }, {key, prefix});
                assert(moved, `place the caret alongside the ${format} hard break`);
                await page.keyboard.press(key);
                assert.equal(await instruction.locator("br").count(), remaining, `${key} removes only the chosen hard break`);
                const caret = await instruction.evaluate((cell) => {
                    const selection = cell.ownerDocument.getSelection();
                    const before = cell.ownerDocument.createRange();
                    before.selectNodeContents(cell);
                    before.setEnd(selection.focusNode, selection.focusOffset);
                    return before.cloneContents().textContent;
                });
                assert.equal(caret, prefix + (key === "Backspace" ? " " : ""));
                saved = await save(page);
                assertSaved(`${key} removes only the selected ${format} break`, revised, saved);
                await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
                assertSaved(`undo the ${format} break removal in one action`, original, await save(page));
            }
            await open(page, `reopen-native-${format}-joined-line`, saved, heading);
            assert((await instruction.innerText()).includes(`${prefix} carefully before use`));
            assert.equal(await instruction.locator("br").count(), remaining);
            await table.getByRole("columnheader", {name: "Instruction", exact: true}).waitFor();
            await table.locator("tfoot").getByText("Parts counted", {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert(text.includes(`${prefix} carefully before use`));
                assert.match(text, /Bolt[^\n]*Retain all fasteners[\s\S]*Washer\s+Hold part\s+Inspect surface[\s\S]*Totals\s+Parts counted\s+Complete[\s\S]*After\./);
                if (remaining) assert.match(text, /carefully before use[^\n]*\n +then check stock/);
            }
        }
    }

    async function addRowsInNativeDataTables(page) {
        for (const [format, split, custom] of [["csv", "::", ",separator=::"], ["tsv", "\t", ""], ["dsv", ";", ",separator=;"]]) {
            const heading = `Add ${format.toUpperCase()} component rows`;
            const quote = (text) => format === "dsv" ? text : `"${text}"`;
            const header = ["Part", "Action"].join(split);
            const firstAction = format === "csv" ? 'Keep the ""spare""\nin its carton' : "Keep the spare";
            const first = ["Bolt", quote(firstAction)].join(split);
            const last = ["Washer", quote("Check the surface")].join(split);
            const empty = [quote(""), quote("")].join(split);
            const action = format === "tsv" ? "Measure the slot" : `Measure the slot${split} inspect`;
            const authoredAction = format === "dsv" ? action.replace(split, `\\${split}`) : quote(action);
            const inserted = [quote("Spacer"), authoredAction].join(split);
            const appended = [quote("Bracket"), quote("Confirm the fit")].join(split);
            const body = [
                "Before.", "", ".Component data",
                `[cols="1,3",format=${format}${custom},options=header]`, "|===",
                header, first, last, "|===", "", "After.", "",
            ].join("\n");
            const bytes = (text) => documentBytes(heading, "", text, "crlf");
            const original = bytes(body);
            const withEmptyRow = body.replace(`${first}\n`, `${first}\n${empty}\n`);
            const withAuthoredRow = withEmptyRow.replace(`${empty}\n`, `${inserted}\n`);
            const withKeyboardRow = withAuthoredRow.replace(`${last}\n`, `${last}\n${empty}\n`);
            const revised = withKeyboardRow.replace(`${empty}\n`, `${appended}\n`);
            const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
            await open(page, `add-${format}-rows`, original, heading);
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock");
            const rows = table.locator(":scope > tbody > tr");
            await table.getByRole("cell", {name: "Bolt", exact: true}).click();
            await page.getByRole("button", {name: "Insert row after", exact: true}).click();
            assertSaved(`insert an empty ${format} row between existing records`, bytes(withEmptyRow), await save(page));
            await undo.click();
            assertSaved(`undo inserting a ${format} row in one action`, original, await save(page));
            await table.getByRole("cell", {name: "Washer", exact: true}).click();
            await page.getByRole("button", {name: "Insert row before", exact: true}).click();
            const row = rows.nth(1);
            const active = (locator) => locator.evaluate((element) => element.contains(element.ownerDocument.activeElement));
            assert(await active(row.locator("td").first()), "insertion focuses the new row");
            await page.keyboard.insertText("Spacer");
            await page.keyboard.press("Tab");
            await page.keyboard.insertText(action);
            assertSaved(`write both new ${format} cells in Rich text`, bytes(withAuthoredRow), await save(page));

            await table.getByRole("cell", {name: "Check the surface", exact: true}).click();
            await page.keyboard.press("Tab");
            assert(await active(rows.last().locator("td").first()), "Tab focuses the first cell of the appended row");
            assertSaved(`Tab appends one empty row in the ${format} dialect`, bytes(withKeyboardRow), await save(page));
            await undo.click();
            assertSaved(`undo the appended ${format} row in one action`, bytes(withAuthoredRow), await save(page));
            await table.getByRole("cell", {name: "Check the surface", exact: true}).click();
            await page.keyboard.press("Tab");
            assert(await active(rows.last().locator("td").first()), "the appended row is ready for typing");
            await page.keyboard.insertText("Bracket");
            await page.keyboard.press("Tab");
            await page.keyboard.insertText("Confirm the fit");
            const saved = await save(page);
            assertSaved(`preserve the original ${format} fences, separators, and neighbor cells`, bytes(revised), saved);
            await open(page, `reopen-native-${format}-rows`, saved, heading);
            assert.equal(await rows.count(), 4);
            await table.getByRole("columnheader", {name: "Action", exact: true}).waitFor();
            await table.getByRole("cell", {name: "Confirm the fit", exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Action[\s\S]*Bolt\s+Keep the[\s\S]*Spacer\s+Measure the slot[\s\S]*Washer\s+Check the surface[\s\S]*Bracket\s+Confirm the fit/);
                if (format === "csv") assert.match(text, /Keep the "spare" in its carton/);
                assert(text.includes(action));
                assert.match(text, /After\./);
            }
        }
    }

    async function preserveDsvTerminalEscape(page) {
        const heading = "Keep a terminal component delimiter";
        const body = '[cols=2*,format=dsv,separator=::,options=header]\n|===\nPart::Condition\nBolt::Check stock\nWasher::Keep a spare\\::\n|===\n\nAfter.\n';
        const original = documentBytes(heading, "", body, "crlf");
        await open(page, "preserve-terminal-dsv-separator", original, heading);
        const table = preview(page).locator("table.tableblock");
        await table.getByRole("cell", {name: "Keep a spare::", exact: true}).click();
        await page.getByRole("button", {name: "Insert row before", exact: true}).waitFor();
        assert.equal(await page.getByRole("button", {name: "Insert row after", exact: true}).count(), 0);
        await page.keyboard.press("Tab");
        assertSaved("preserve the final DSV field and every source record", original, await save(page));
    }

    async function deleteRowsInNativeDataTables(page) {
        const formats = [["csv", "::", ",separator=::", 0], ["tsv", "\t", "", 1], ["dsv", ";", ",separator=;", 2]];
        for (const [format, split, custom, remove] of formats) {
            const heading = `Remove ${format.toUpperCase()} component rows`;
            const quote = (text) => format === "dsv" ? text : `"${text}"`;
            const parts = ["Bolt", "Washer", "Pin"];
            const first = format === "dsv" ? "Keep stock\\; dry" : 'Keep the ""spare""\nin its carton';
            const writeRow = (part, action) => [part, quote(action)].join(split);
            const records = parts.map((part, index) => writeRow(part, [first, "Check the surface", "Measure the slot"][index]));
            const body = [
                "Before.", "", ".Component data",
                `[cols="1,3",format=${format}${custom},options="header,footer"]`, "|===",
                ["Part", "Action"].join(split), records[0], "", records[1], records[2],
                writeRow("Totals", "Parts counted"), "|===", "", "After.", "",
            ].join("\n");
            const bytes = (text) => documentBytes(heading, "", text, "crlf");
            const original = bytes(body);
            const revised = bytes(body.replace(`${records[remove]}\n`, ""));
            await open(page, `remove-${format}-data-row`, original, heading);
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock");
            const rows = table.locator(":scope > tbody > tr");
            const removeRow = async () => {
                await table.getByRole("cell", {name: parts[remove], exact: true}).click();
                await page.getByRole("button", {name: "Delete row", exact: true}).click();
            };
            await removeRow();
            const focused = rows.nth(Math.min(remove, 1)).locator("td");
            const active = (locator) => locator.evaluate((element) => element.contains(element.ownerDocument.activeElement));
            assert(await active(focused.first()), "the caret returns to the nearest surviving row");
            await page.keyboard.press("Tab");
            assert(await active(focused.last()), "keyboard navigation continues in the surviving row");
            assertSaved(`delete only the selected ${format} record`, revised, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved(`undo the complete ${format} deletion`, original, await save(page));

            await removeRow();
            const saved = await save(page);
            assertSaved(`save ${format} with the removed record`, revised, saved);
            await open(page, `reopen-native-${format}-deleted-row`, saved, heading);
            assert.equal(await rows.count(), 2);
            assert.equal(await table.getByRole("cell", {name: parts[remove], exact: true}).count(), 0);
            await table.getByRole("columnheader", {name: "Action", exact: true}).waitFor();
            await table.locator("tfoot").getByText("Parts counted", {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Action[\s\S]*Totals\s+Parts counted[\s\S]*After\./);
                assert(!text.includes(parts[remove]));
                for (const part of parts.filter((_, index) => index !== remove)) assert(text.includes(part));
            }
        }
    }

    async function keepDataHeadersWhenDeletingRows(page) {
        const heading = "Preserve the table row roles";
        const sparse = '[format=csv,cols=2*]\n|===\nA,First\nB,Second\n\nC,Third\n|===\n';
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const canvas = preview(page);
        const table = canvas.locator("table.tableblock");
        const remove = page.getByRole("button", {name: "Delete row", exact: true});
        await open(page, "preserve-markup-near-implicit-header", bytes(sparse), heading);
        await table.getByRole("cell", {name: "First", exact: true}).click();
        assert.equal(await remove.count(), 0, "deleting the first record cannot turn a surviving body row into an implicit header");
        assertSaved("opening the protected row preserves the source", bytes(sparse), await save(page));

        const headed = '[format=csv,cols=2*,options="header,footer"]\n|===\nPart,Action\nA,Inspect\nTotals,Parts counted\n|===\n\nAfter.\n';
        const revised = bytes(headed.replace("A,Inspect\n", ""));
        await open(page, "remove-the-sole-data-body-row", bytes(headed), heading);
        await table.getByRole("cell", {name: "Inspect", exact: true}).click();
        await remove.click();
        const saved = await save(page);
        assertSaved("delete the sole body record while retaining both explicit structural rows", revised, saved);
        await open(page, "reopen-data-with-explicit-header-and-footer", saved, heading);
        assert.equal(await table.locator("tbody tr").count(), 0);
        await table.getByRole("columnheader", {name: "Action", exact: true}).waitFor();
        await table.locator("tfoot").getByText("Parts counted", {exact: true}).waitFor();
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /Part\s+Action[\s\S]*Totals\s+Parts counted[\s\S]*After\./);
            assert.doesNotMatch(text, /Inspect/);
        }
    }

    async function moveRowsInNativeDataTables(page) {
        for (const [format, split, custom] of [["csv", "::", ",separator=::"], ["tsv", "\t", ""], ["dsv", ";", ",separator=;"]]) {
            const heading = `Move ${format.toUpperCase()} component rows`;
            const firstAction = format === "dsv" ? "Inspect\\; keep dry" : '"Inspect the ""threads""\ncarefully before use"';
            const firstShown = format === "dsv" ? "Inspect; keep dry" : 'Inspect the "threads" carefully before use';
            const first = ["Bolt", firstAction].join(split);
            const second = ["Washer", "Check fit"].join(split);
            const third = ["Pin", "Measure the slot"].join(split);
            const body = [
                "Before.", "", ".Component data",
                `[cols="1,3",format=${format}${custom},options="header,footer"]`, "|===",
                ["Part", "Action"].join(split), first, "", second, third,
                ["Totals", "Parts counted"].join(split), "|===", "", "After.", "",
            ].join("\n");
            const bytes = (text) => documentBytes(heading, "", text, "crlf");
            const original = bytes(body);
            const revised = bytes(body.replace(`${first}\n\n${second}`, `${second}\n\n${first}`));
            const label = (name) => page.getByRole("button", {name, exact: true});
            const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
            const active = (locator) => locator.evaluate((element) => element.contains(element.ownerDocument.activeElement));
            await open(page, `move-${format}-rows`, original, heading);
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock");
            const rows = table.locator(":scope > tbody > tr");
            const action = (name) => table.getByRole("cell", {name, exact: true});

            await action(firstShown).click();
            assert.equal(await label("Move row up").count(), 0, "the row cannot cross the header");
            await label("Move row down").click();
            assert(await active(rows.nth(1).locator("td").last()), "the same column stays focused on the moved record");
            await page.keyboard.press("Shift+Tab");
            assert(await active(rows.nth(1).locator("td").first()), "the preceding cell in the moved row is reachable by keyboard");
            assertSaved(`move one complete ${format} record down without rewriting its neighbors`, revised, await save(page));
            await undo.click();
            assertSaved(`undo the ${format} row move down in one action`, original, await save(page));

            await action("Check fit").click();
            await label("Move row up").click();
            assert(await active(rows.first().locator("td").last()), "the caret follows the row moved up");
            const saved = await save(page);
            assertSaved(`move the neighboring ${format} record up`, revised, saved);
            await undo.click();
            assertSaved(`undo the ${format} row move up in one action`, original, await save(page));

            await open(page, `reopen-native-${format}-moved-rows`, saved, heading);
            assert.deepEqual(await rows.locator(":scope > td:first-child").allInnerTexts(), ["Washer", "Bolt", "Pin"]);
            await table.getByRole("columnheader", {name: "Action", exact: true}).waitFor();
            await table.locator("tfoot").getByText("Parts counted", {exact: true}).waitFor();
            await action("Measure the slot").click();
            assert.equal(await label("Move row down").count(), 0, "the row cannot cross the footer");
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Action[\s\S]*Washer\s+Check fit[\s\S]*Bolt\s+Inspect[\s\S]*Pin\s+Measure the slot[\s\S]*Totals\s+Parts counted[\s\S]*After\./);
                assert(text.includes(firstShown));
            }
        }
    }

    async function preserveDataBoundariesWhenMovingRows(page) {
        const heading = "Preserve the table record boundaries";
        const samples = [
            ["implicit-header", '[format=csv,cols=2*]\n|===\nA,"Check\nstock"\n\nB,Second\nC,Third\n|===\n', "Second"],
            ["terminal-dsv", '[format=dsv,cols=2*,separator=::]\n|===\nA::First\nB::Second\nC::Retain\\::\n|===\n', "Retain::"],
        ];
        for (const [name, body, selected] of samples) {
            const original = documentBytes(heading, "", body, "crlf");
            await open(page, name, original, heading);
            await preview(page).getByRole("cell", {name: selected, exact: true}).click();
            assert.equal(await page.getByRole("button", {name: "Move row up", exact: true}).count(), 0);
            assertSaved(`retain the ${name} record layout`, original, await save(page));
        }
    }

    async function insertAndDeleteNativeDataColumns(page) {
        const formats = [["csv", "::", ",separator=::"], ["tsv", "\t", ""], ["dsv", ";", ",separator=;"]];
        for (const [format, split, custom] of formats) {
            const heading = `Change ${format.toUpperCase()} component columns`;
            const detail = format === "dsv" ? "Inspect\\; keep dry" : '"Inspect the ""threads""\ncarefully before use"';
            const detailShown = format === "dsv" ? "Inspect; keep dry" : 'Inspect the "threads" carefully before use';
            const blank = format === "dsv" ? "" : '""';
            const filled = format === "dsv" ? "Spare" : '"Spare"';
            const records = [
                ["Part", "Instruction", "Record"],
                ["Bolt", detail, "Signed"],
                ["Washer", "Check fit", "Bound"],
                ["Totals", "Parts counted", "Complete"],
            ];
            const source = (widths, rows) => [
                "Before.", "", ".Component data",
                `[cols="${widths}",format=${format}${custom},options="header,footer"]`, "|===",
                ...rows.map((row) => row.join(split)), "|===", "", "After.", "",
            ].join("\n");
            const bytes = (text) => documentBytes(heading, "", text, "crlf");
            const original = bytes(source("1,3,2", records));
            const inserted = bytes(source("1,1,3,2", records.map(([first, middle, last]) => [first, blank, middle, last])));
            const appendedRows = records.map((row, index) => [...row, index === 1 ? filled : blank]);
            const appended = bytes(source("1,3,2,1", appendedRows));
            const revised = bytes(source("1,2,1", appendedRows.map(([first, , last, extra]) => [first, last, extra])));
            await open(page, `change-native-${format}-columns`, original, heading);
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock");
            const firstRow = table.locator(":scope > tbody > tr").first().locator("td");
            const button = (name) => page.getByRole("button", {name, exact: true});
            const cell = (name) => table.getByRole("cell", {name, exact: true});
            const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
            const active = (locator) => locator.evaluate((element) => element.contains(element.ownerDocument.activeElement));

            await cell(detailShown).click();
            await button("Insert column before").click();
            assert(await active(firstRow.nth(1)), "the new column is focused in the current body row");
            await page.keyboard.press("Tab");
            assert(await active(firstRow.nth(2)), "Tab reaches the original neighboring field");
            assertSaved(`insert an empty ${format} column before an existing field`, inserted, await save(page));
            await undo.click();
            assertSaved(`undo inserting a ${format} column`, original, await save(page));

            await cell("Signed").click();
            await button("Insert column after").click();
            assert(await active(firstRow.last()), "append focuses the new final column");
            await page.keyboard.insertText("Spare");
            assertSaved(`append and write a native ${format} column`, appended, await save(page));

            await cell(detailShown).click();
            await button("Delete column").click();
            assert(await active(firstRow.nth(1)), "deletion returns the caret to the surviving column");
            await page.keyboard.press("Tab");
            assert(await active(firstRow.last()), "Tab reaches the newly authored field after deletion");
            const saved = await save(page);
            assertSaved(`delete only the selected ${format} column and its delimiters`, revised, saved);
            await undo.click();
            assertSaved(`undo the ${format} column deletion in one action`, appended, await save(page));

            await open(page, `reopen-native-${format}-edited-columns`, saved, heading);
            assert.deepEqual(await table.locator("thead th").allInnerTexts(), ["Part", "Record", ""]);
            await table.locator("tfoot").getByText("Complete", {exact: true}).waitFor();
            await cell("Spare").waitFor();
            assert.equal(await cell(detailShown).count(), 0);
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Record[\s\S]*Bolt\s+Signed\s+Spare[\s\S]*Washer\s+Bound[\s\S]*Totals\s+Complete[\s\S]*After\./);
                assert.doesNotMatch(text, /Instruction|Inspect/);
            }
        }
    }

    async function preserveDataBoundariesWhenEditingColumns(page) {
        const heading = "Preserve the fields of native records";
        const checks = [
            ["blank-csv-record", '[format=csv,cols=2*]\n|===\nA,\nB,Ready\n|===\n', "A", "Delete column", "Insert column after"],
            ["whitespace-dsv-delimiter", '[format=dsv,cols=2*,separator=" : "]\n|===\nA : First\nB : Second\n|===\n', "First", "Insert column after", "Insert column before"],
        ];
        for (const [name, body, selected, blocked, allowed] of checks) {
            const original = documentBytes(heading, "", body, "crlf");
            await open(page, name, original, heading);
            await preview(page).getByRole("cell", {name: selected, exact: true}).click();
            await page.getByRole("button", {name: allowed, exact: true}).waitFor();
            assert.equal(await page.getByRole("button", {name: blocked, exact: true}).count(), 0);
            assertSaved(`preserve the unsupported ${name} layout`, original, await save(page));
        }
    }

    async function moveColumnsInNativeDataTables(page) {
        const formats = [["csv", "::", ",separator=::"], ["tsv", "\t", ""], ["dsv", ";", ",separator=;"]];
        for (const [format, split, custom] of formats) {
            const heading = `Move ${format.toUpperCase()} component columns`;
            const detail = format === "dsv" ? "Inspect\\; keep dry" : '  "Inspect the ""threads""\ncarefully before use"  ';
            const detailShown = format === "dsv" ? "Inspect; keep dry" : 'Inspect the "threads" carefully before use';
            const records = [
                ["Part", "Instruction", "Record"],
                ["Bolt", detail, "Signed"],
                ["Washer", "Check fit", "Bound"],
                ["Totals", "Parts counted", "Complete"],
            ];
            const body = (widths, rows) => [
                "Before.", "", ".Component data",
                `[cols="${widths}",format=${format}${custom},options="header,footer"]`, "|===",
                ...rows.map((row) => row.join(split)), "|===", "", "After.", "",
            ].join("\n");
            const bytes = (text) => documentBytes(heading, "", text, "crlf");
            const original = bytes(body("1,^3e,2m", records));
            const revised = bytes(body("^3e,1,2m", records.map(([part, instruction, status]) => [instruction, part, status])));
            await open(page, `move-native-${format}-columns`, original, heading);
            const table = preview(page).locator("table.tableblock");
            const firstRow = table.locator(":scope > tbody > tr").first().locator("td");
            const button = (name) => page.getByRole("button", {name, exact: true});
            const cell = (name) => table.getByRole("cell", {name, exact: true});
            const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
            const active = (locator) => locator.evaluate((element) => element.contains(element.ownerDocument.activeElement));
            const widths = () => table.locator("colgroup > col").evaluateAll((cols) => cols.map((col) => col.style.width));
            const initialWidths = await widths();

            await cell(detailShown).click();
            await button("Move column left").click();
            assert(await active(firstRow.first()), "the caret follows the styled field moved left");
            await page.keyboard.press("Tab");
            assert(await active(firstRow.nth(1)), "Tab reaches the next field in the new column order");
            assertSaved(`move the complete ${format} column left`, revised, await save(page));
            await undo.click();
            assertSaved(`undo moving the ${format} column left in one action`, original, await save(page));

            await cell("Bolt").click();
            await button("Move column right").click();
            assert(await active(firstRow.nth(1)), "the caret follows the plain field moved right");
            await page.keyboard.press("Shift+Tab");
            assert(await active(firstRow.first()), "Shift+Tab reaches the styled field in its new column");
            const saved = await save(page);
            assertSaved(`move the neighboring ${format} column right`, revised, saved);
            await undo.click();
            assertSaved(`undo moving the ${format} column right in one action`, original, await save(page));

            await open(page, `reopen-native-${format}-moved-columns`, saved, heading);
            assert.deepEqual(await table.locator("thead th").allInnerTexts(), ["Instruction", "Part", "Record"]);
            assert.deepEqual(await widths(), [initialWidths[1], initialWidths[0], initialWidths[2]]);
            await firstRow.first().locator("em").waitFor();
            await firstRow.last().locator("code").waitFor();
            await table.locator("tfoot").getByText("Parts counted", {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Instruction\s+Part\s+Record[\s\S]*Inspect[^\n]*Bolt\s+Signed[\s\S]*Check fit\s+Washer\s+Bound[\s\S]*Parts counted\s+Totals\s+Complete[\s\S]*After\./);
                assert(text.includes(detailShown));
            }
        }
    }

    async function preserveDataBoundariesWhenMovingColumns(page) {
        const heading = "Preserve the fields during column moves";
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const table = preview(page).locator("table.tableblock");
        const left = page.getByRole("button", {name: "Move column left", exact: true});
        const right = page.getByRole("button", {name: "Move column right", exact: true});
        const protectedBody = '[format=dsv,cols=3*,separator=::]\n|===\nA::Retain\\::::Keep\nB::Measure::Second\n|===\n';
        await open(page, "preserve-escaped-field-from-a-terminal-position", bytes(protectedBody), heading);
        await table.getByRole("cell", {name: "Retain::", exact: true}).click();
        await left.waitFor();
        assert.equal(await right.count(), 0, "moving this field to the end would continue onto the next record");
        assertSaved("the unsafe direction cannot rewrite source", bytes(protectedBody), await save(page));

        const safe = '[format=dsv,cols=2*,separator=::]\n|===\nA::First\nB::Retain\\::\n|===\n';
        const revised = bytes(safe.replace("A::First\nB::Retain\\::", "First::A\nRetain\\::::B"));
        await open(page, "safely-move-the-terminal-field-to-the-left", bytes(safe), heading);
        await table.getByRole("cell", {name: "Retain::", exact: true}).click();
        await left.click();
        assertSaved("a safe move carries the terminal escape into an interior field", revised, await save(page));
        await open(page, "reopen-the-safely-moved-escaped-field", revised, heading);
        await table.getByRole("cell", {name: "Retain::", exact: true}).waitFor();
        if (pdfPreview) {
            const text = extractPdfText(await renderPdf(page));
            assert.match(text, /First\s+A[\s\S]*Retain::\s+B/);
        }
    }

    async function moveColumnsAcrossSharedDataRecords(page) {
        const heading = "Move columns in reflowed warehouse records";
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        for (const [format, separator] of [["csv", "::"], ["tsv", "\t"], ["dsv", ";"]]) {
            const record = (cells) => cells.join(separator) + "\n";
            const note = format === "dsv" ? "Keep label" : '"Keep label +\non file"';
            const prefix = 'Before table.\n\n[cols="3a,1",options=noheader]\n|===\n| Inner introduction.\n\n.Nested records\n'
                + `[format=${format},cols="1,2,1",separator="${separator}",options="header,footer"]\n!====\n`;
            const suffix = '!====\n\nInner conclusion.\n\n| Keep outer neighbor.\n|===\n\nAfter table.\n';
            const original = bytes(prefix
                + record(["Part", "Notes", "Action"])
                + record(["Bracket", note])
                + record(["Check twice", "Washer", "No change", "Pack"])
                + record(["End", "Complete", "Review"])
                + suffix);
            const expected = bytes(prefix.replace('cols="1,2,1"', 'cols="1,1,2"')
                + record(["Part", "Action", "Notes"])
                + record(["Bracket", "Check twice"])
                + record([note, "Washer", "Pack", "No change"])
                + record(["End", "Review", "Complete"])
                + suffix);
            await open(page, `move-columns-in-reflowed-${format}`, original, heading);
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock table.tableblock");
            const firstRow = table.locator(":scope > tbody > tr").first();
            const field = table.getByRole("cell", {name: /Keep label/});
            await field.click();
            await page.getByRole("button", {name: "Move column right", exact: true}).click();
            assert(await firstRow.locator("td").last().evaluate((element) => element.contains(element.ownerDocument.activeElement)),
                "focus follows the field to its new column");
            assertSaved(`move the ${format} fields across original record boundaries`, expected, await save(page));
            await field.click();
            await page.getByRole("button", {name: "Move column left", exact: true}).click();
            assertSaved(`move the ${format} column back without rewriting any fields`, original, await save(page));
            await undo.click();
            assertSaved(`one Undo restores the previous ${format} field order`, expected, await save(page));
            await open(page, `reopen-reflowed-${format}-column-order`, expected, heading);
            assert.equal(await firstRow.locator("td").last().locator("br").count(), format === "dsv" ? 0 : 1);
            await canvas.getByText("Keep outer neighbor.", {exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Action\s+Notes[\s\S]*Bracket\s+Check twice\s+Keep label[\s\S]*Washer\s+Pack\s+No change[\s\S]*End\s+Review\s+Complete/);
                assert.match(text, /Inner introduction\.\s+Keep outer neighbor\./);
                assert.match(text, /Inner conclusion\.[\s\S]*After table\./);
            }
        }

        const unsafe = bytes("[format=dsv,cols=3*,separator=::,options=header]\n|===\nPart::Notes::Action\nA::B\nC\\::::D::E::F\n|===\n");
        await open(page, "guard-dsv-escape-when-reordering-a-reflowed-column", unsafe, heading);
        const table = preview(page).locator("table.tableblock");
        await table.getByRole("cell", {name: "C::", exact: true}).click();
        await page.getByRole("button", {name: "Table properties", exact: true}).waitFor();
        assert.equal(await page.getByRole("button", {name: "Move column left", exact: true}).count(), 0);
        assertSaved("keep the DSV escape inside its original physical record", unsafe, await save(page));
    }

    async function insertDeleteColumnsAcrossSharedDataRecords(page) {
        const heading = "Insert and remove columns in reflowed records";
        const bytes = (body) => documentBytes(heading, "", body, "crlf");
        const control = (name) => page.getByRole("button", {name, exact: true});
        const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
        for (const [format, separator] of [["csv", "::"], ["tsv", "\t"], ["dsv", ";"]]) {
            const record = (cells) => cells.join(separator) + "\n";
            const wrap = (field) => format === "dsv" ? field : `"${field}"`;
            const blank = wrap("");
            const note = wrap(format === "dsv" ? "Keep label" : "Keep label +\non file");
            const tableSource = (columns, records) =>
                `[format=${format},cols="${columns}",separator="${separator}",options="header,footer"]\n|===\n`
                + records.map(record).join("") + "|===\n\nAfter table.\n";
            const original = bytes(tableSource("1,2,1", [
                ["Part", "Notes", "Action"], ["Bracket", note],
                ["Check twice", "Washer", "No change", "Pack"], ["End", "Complete", "Review"],
            ]));
            const inserted = (content) => bytes(tableSource("1,2,1,1", [
                ["Part", "Notes", blank, "Action"], ["Bracket", note],
                [content, "Check twice", "Washer", "No change", blank, "Pack"],
                ["End", "Complete", blank, "Review"],
            ]));
            await open(page, `insert-column-in-reflowed-${format}`, original, heading);
            const table = preview(page).locator("table.tableblock");
            const check = table.getByRole("cell", {name: "Check twice", exact: true});
            const notes = table.getByRole("cell", {name: /Keep label/});
            const firstRow = table.locator(":scope > tbody > tr").first();
            await check.click();
            await control("Insert column before").click();
            assert(await firstRow.locator("td").nth(2).evaluate((element) => element.contains(element.ownerDocument.activeElement)),
                "insertion focuses the new column");
            assertSaved(`insert blank cells and retain the original ${format} record boundaries`, inserted(blank), await save(page));
            await undo.click();
            assertSaved("undo removes the column and restores the original records", original, await save(page));
            await notes.click();
            await control("Insert column after").click();
            await page.keyboard.insertText("Fit");
            const authored = await save(page);
            assertSaved("type in the new column without changing neighboring field bytes", inserted(wrap("Fit")), authored);
            await table.getByRole("cell", {name: "Fit", exact: true}).click();
            await control("Delete column").click();
            assertSaved("delete only the selected logical column and its complete fields", original, await save(page));
            await undo.click();
            assertSaved("undo deletion restores the authored column", authored, await save(page));
            await open(page, `reopen-reflowed-${format}-inserted-column`, authored, heading);
            await firstRow.getByRole("cell", {name: "Fit", exact: true}).waitFor();
            if (pdfPreview) {
                const text = extractPdfText(await renderPdf(page));
                assert.match(text, /Part\s+Notes\s+Action[\s\S]*Bracket\s+Keep label\s+Fit\s+Check twice[\s\S]*Washer\s+No change\s+Pack[\s\S]*End\s+Complete\s+Review/);
            }
        }

        const withSoleRecord = bytes('[cols="1,2,1",options="header,footer"]\n,===\nPart,Notes,Action\nBracket\nKeep label,Check twice,Washer,No change,Pack\nEnd,Complete,Review\n,===\n');
        const removed = bytes('[cols="2,1",options="header,footer"]\n,===\nNotes,Action\nKeep label,Check twice,No change,Pack\nComplete,Review\n,===\n');
        await open(page, "remove-column-with-sole-field-in-a-record", withSoleRecord, heading);
        const table = preview(page).locator("table.tableblock");
        await table.getByRole("cell", {name: "Bracket", exact: true}).click();
        await control("Delete column").click();
        assertSaved("drop the isolated selected field and preserve all remaining raw fields", removed, await save(page));
        await undo.click();
        assertSaved("undo restores the isolated record and its original column", withSoleRecord, await save(page));
    }

    async function protectAmbiguousDelimitedCells(page) {
        const formats = [
            ["TSV", "[format=tsv,cols=2*]\n|===\nA\t\nB\tRetained tail\n|===\n", "B"],
            ["DSV", "[separator=::,cols=2*]\n:===\nA::escaped\\::\nB::Retained tail\n:===\n", "escaped"],
            ["DSV with a break delimiter", '[format=dsv,separator=" +",cols=2*]\n|===\nA +escaped\\ +\nContinuation +Retained tail\n|===\n', "escaped"],
        ];
        for (const [name, source, visibleText] of formats) {
            const heading = `Open ambiguous ${name} without changing it`;
            const original = documentBytes(heading, "", `Before.\n\n${source}\nAfter.\n`, "crlf");
            await open(page, `ambiguous-${name}`, original, heading);
            const cells = preview(page).locator("table.tableblock").getByRole("cell");
            const cell = cells.nth(1);
            await cell.click();
            assert.equal(await cells.count(), 2, `${name} has one visible complete row`);
            assert.match(await cell.innerText(), new RegExp(`^${visibleText}\\b`));
            assert(!await selectText(cell, visibleText, true), `${name} row boundaries cannot be proved across the editor and publisher`);
            assert.equal(await page.getByRole("button", {name: "Convert to editable table", exact: true}).count(), 0,
                `${name} conversion must preserve the authored fields that do not appear in the rendered table`);
            assertSaved(`preserve the ambiguous ${name} source`, original, await save(page));
            if (pdfPreview) {
                const [response] = await Promise.all([
                    page.waitForResponse((response) => new URL(response.url()).pathname === "/api/pdf-preview"
                        && response.request().method() === "POST", { timeout: 90000 }),
                    page.getByRole("button", {name: "PDF preview", exact: true}).click(),
                ]);
                assert.equal(response.status(), 422, `the publisher reports the incomplete row for ${name}`);
                assert.match((await response.json()).error, /dropping cells from incomplete row/);
                await page.getByRole("button", {name: "Back to editor", exact: true}).click();
            }
        }
    }

    async function convertDelimitedTables(page) {
        const formats = [
            {
                name: "CSV",
                source: '.Parts\n[cols="2,1",format=csv,options=header,role=reference,separator=;]\n|====\nPart;Notes\n*Bolt*;"comma, and ""quote"""\nWasher;"multi\nline"\n|====\n',
                converted: '.Parts\n[cols="2,1",options=header,role=reference]\n|====\n| Part | Notes\n\n| *Bolt* | comma, and "quote"\n| Washer | multi\nline\n|====\n',
                first: "Bolt",
            },
            {
                name: "DSV",
                source: "[separator=;]\n:===\nwasher\\; large;Available\nspacer;Ready\n:===\n",
                converted: "|===\n| washer; large | Available\n| spacer | Ready\n|===\n",
                first: "washer; large",
            },
            {
                name: "TSV",
                source: "[format=tsv]\n|===\nName\tNotes\nA\tB\n|===\n",
                converted: "|===\n| Name | Notes\n| A | B\n|===\n",
                first: "Name",
            },
        ];
        for (const { name, source, converted, first } of formats) {
            const heading = `Convert ${name} table`;
            const before = documentBytes(heading, "", `Before.\n\n${source}\nAfter.\n`, "crlf");
            const expected = documentBytes(heading, "", `Before.\n\n${converted}\nAfter.\n`, "crlf");
            await open(page, `raw-${name}`, before, heading);
            const table = preview(page).locator("table.tableblock");
            const originalCells = await table.locator("tr :is(th, td)").allInnerTexts();
            const publishedRows = /Part\s+Notes[\s\S]*Bolt\s+comma, and "quote"[\s\S]*Washer\s+multi\s+line/;
            if (pdfPreview && name === "CSV") {
                assert.match(extractPdfText(await renderPdf(page)), publishedRows);
            }
            await table.getByRole("cell", { name: first, exact: true }).click();
            await page.getByRole("button", { name: "Convert to editable table", exact: true }).click();
            assertSaved(`convert-${name}-to-editable-table`, expected, await save(page));
            assert.deepEqual(await table.locator("tr :is(th, td)").allInnerTexts(), originalCells);
            if (pdfPreview && name === "CSV") {
                assert.match(extractPdfText(await renderPdf(page)), publishedRows);
            }
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved(`undo-convert-${name}-table`, before, await save(page));
            await open(page, `reopen-converted-${name}-table`, expected, heading);
            const cell = table.getByRole("cell", { name: first, exact: true });
            await cell.click();
            await page.getByRole("button", { name: "Move row down", exact: true }).waitFor();
            assert(await selectText(cell, first, false), `converted ${name} cells must be editable`);
            await page.keyboard.insertText(" revised");
            const edited = await save(page);
            assert.match(edited.toString(), / revised/);
            await open(page, `reopen-edited-${name}-table`, edited, heading);
            await table.getByRole("cell", { name: `${first} revised`, exact: true }).waitFor();
            await preview(page).getByText("After.", { exact: true }).waitFor();
        }
    }
}
