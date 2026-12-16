import assert from "node:assert/strict";
import {extractPdfText} from "./pdf-text.mjs";

export function tablePaginationWorkflows({open, save, assertSaved, documentBytes, preview, publishedPdf, pdfLinkReport}) {
    const heading = "Calibrated tables";
    const attributes = ":pdf-page-size: [360pt, 280pt]\n:pdf-page-margin: [28pt, 36pt, 28pt, 36pt]\n:!pagenums:\n";
    const caption = "Table starts here";
    const expectedCases = [
        {
            id: "keep-a-table-together-in-pdf",
            mode: "unbreakable",
            lead: 3,
            rows: 5,
            initial: {caption: 0, first: 0, last: 1, destination: 0},
            selected: {caption: 1, first: 1, last: 1, destination: 1},
        },
        {
            id: "keep-a-table-caption-and-anchor-with-first-row",
            mode: "breakable",
            lead: 4,
            rows: 9,
            initial: {caption: 0, first: 1, last: 1, destination: 0},
            selected: {caption: 1, first: 1, last: 2, destination: 1},
        },
    ];
    const material = (lead, count) => {
        const paragraphs = Array.from({length: lead}, (_, i) => `Lead material ${i + 1}.`);
        const rows = Array.from({length: count}, (_, i) => {
            const row = String(i + 1).padStart(2, "0");
            return `| A${row} | Row ${row} reading`;
        });
        return [
            "See <<measurements,table details>>.", "",
            paragraphs.join("\n\n"), "",
            "[[measurements]]", `.${caption}`,
            `[cols="1,1", options='header, custom', role=review]`,
            "|===", "| Part | Reading", "", ...rows, "|===", "",
            "Tail note.", "",
        ].join("\n");
    };

    return expectedCases.map(({id, mode, lead, rows, initial, selected}) => ({
        id,
        async run(page) {
            const body = material(lead, rows);
            const document = (text) => documentBytes(heading, attributes, text, "crlf");
            const original = document(body);
            const changed = document(body.replace("|===\n", `[%${mode}]\n|===\n`));
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock");
            const form = page.getByRole("form", {name: "Table properties", exact: true});
            const pagination = form.getByLabel("Pagination in PDF", {exact: true});
            const edit = async () => {
                await table.getByRole("cell", {name: "Row 01 reading", exact: true}).click();
                await page.getByRole("button", {name: "Table properties", exact: true}).click();
                await form.getByText("Table layout", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply table properties", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const verifyPrint = async (positions) => {
                if (!publishedPdf) return;
                const pdf = await publishedPdf(page);
                const pages = extractPdfText(pdf).split("\f");
                const pageOf = (text) => pages.findIndex((textPage) => textPage.includes(text));
                assert.equal(pageOf(caption), positions.caption, "table caption page");
                assert.equal(pageOf("Row 01 reading"), positions.first, "first table row page");
                assert.equal(pageOf(`Row ${String(rows).padStart(2, "0")} reading`), positions.last, "last table row page");
                for (let index = positions.first; index <= positions.last; index += 1) {
                    assert.match(pages[index], /Part\s+Reading/, "printed header repeats on every table page");
                }
                if (process.env.PDF_GEOMETRY_PYTHON) {
                    assert.deepEqual(pdfLinkReport(pdf).links, [[0, "measurements", positions.destination]]);
                }
            };

            await open(page, id, original, heading);
            await verifyPrint(initial);
            await edit();
            assert.equal(await pagination.inputValue(), "");
            await pagination.selectOption(mode);
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel changes to table pagination", original, await save(page));
            await edit();
            await pagination.selectOption(mode);
            await apply();
            const saved = await save(page);
            assertSaved("only the chosen pagination option is added", changed, saved);
            assert.equal(await table.locator("tbody tr").count(), rows);
            assert.equal(await canvas.getByRole("link", {name: "table details", exact: true}).getAttribute("href"), "#measurements");
            await verifyPrint(selected);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the original table metadata and cells", original, await save(page));
            await verifyPrint(initial);

            await open(page, `reopen-${id}`, saved, heading);
            await verifyPrint(selected);
            await edit();
            assert.equal(await pagination.inputValue(), mode);
            await pagination.selectOption("");
            await apply();
            assertSaved("reset restores default table pagination", original, await save(page));
            await verifyPrint(initial);
        },
    }));
}
