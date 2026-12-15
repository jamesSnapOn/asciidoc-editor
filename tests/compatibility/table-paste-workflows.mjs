import assert from "node:assert/strict";

export function tablePasteWorkflows({open, save, assertSaved, documentBytes, preview, selectText, dispatchPaste}) {
    return [
        { id: "paste-formatted-table", run: pasteFormattedTable },
        { id: "paste-unrepresentable-table-as-text", run: pasteUnrepresentableTable },
    ];

    async function pasteFormattedTable(page) {
        const heading = "Formatted table paste";
        const before = documentBytes(heading, "", "Before placeholder after.\n\nIndependent paragraph.\n", "crlf");
        const expected = documentBytes(heading, "", 'Before\n\n.Inventory\n[cols="2*",options="header,footer"]\n|===\n| Part | Status\n.2+h| Tray | **Ready** link:guide.html[__details__]\n| ``6 mm``\n2+| Final count\n|===\n\nafter.\n\nIndependent paragraph.\n', "crlf");
        await open(page, "paste-formatted-table", before, heading);
        const canvas = preview(page);
        const paragraph = canvas.getByText("Before placeholder after.", { exact: true });
        assert(await selectText(paragraph, "placeholder", true));
        await dispatchPaste(paragraph, `<table>
            <caption>Inventory</caption>
            <thead><tr><th>Part</th><th>Status</th></tr></thead>
            <tbody><tr><th scope="row" rowspan="2">Tray</th><td><strong>Ready</strong> <a href="guide.html"><em>details</em></a></td></tr>
            <tr><td><code>6 mm</code></td></tr></tbody>
            <tfoot><tr><td colspan="2">Final count</td></tr></tfoot>
        </table>`, "Part\tStatus\nTray\tReady details\n\t6 mm\nFinal count");
        const table = canvas.locator("table.tableblock");
        const verify = async () => {
            await table.locator("thead th").getByText("Part", { exact: true }).waitFor();
            assert.match(await table.locator("caption").textContent(), /Inventory$/);
            const rowHeader = table.locator("tbody th");
            await rowHeader.getByText("Tray", { exact: true }).waitFor();
            assert.equal(await rowHeader.getAttribute("rowspan"), "2");
            assert.equal(await table.locator("tbody strong").textContent(), "Ready");
            assert.equal(await table.locator("tbody a[href='guide.html'] em").textContent(), "details");
            assert.equal(await table.locator("tbody code").textContent(), "6 mm");
            assert.equal(await table.locator("tfoot td").getAttribute("colspan"), "2");
            await canvas.getByText("Independent paragraph.", { exact: true }).waitFor();
        };
        await verify();
        const saved = await save(page);
        assertSaved("one formatted table paste", expected, saved);
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the entire table paste", before, await save(page));
        await open(page, "reopen-pasted-table", saved, heading);
        await verify();
    }

    async function pasteUnrepresentableTable(page) {
        const heading = "Uneven HTML table";
        const source = documentBytes(heading, "", "Replace me.\n\nKeep this paragraph.\n");
        await open(page, "paste-uneven-table", source, heading);
        const canvas = preview(page);
        const paragraph = canvas.getByText("Replace me.", { exact: true });
        const malformed = '<table><tbody><tr><td rowspan="2">Large</td><td>A</td></tr><tr><td>B</td><td>C</td></tr></tbody></table>';
        assert(await selectText(paragraph, "Replace me.", true));
        await dispatchPaste(paragraph, malformed, "Large A\nB C");
        await canvas.getByText("Large A", { exact: false }).waitFor();
        assert.equal(await canvas.locator("table").count(), 0);
        assertSaved("keep ambiguous rows as literal clipboard text", documentBytes(heading, "", "Large A +\nB C\n\nKeep this paragraph.\n"), await save(page));
        await open(page, "paste-uneven-html-only-table", source, heading);
        assert(await selectText(paragraph, "Replace me.", true));
        await dispatchPaste(paragraph, malformed, "");
        assertSaved("preserve selection when unsupported HTML has no text fallback", source, await save(page));
    }
}
