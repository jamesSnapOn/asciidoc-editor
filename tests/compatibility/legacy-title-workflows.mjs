import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

export function legacyTitleWorkflows({ open, save, assertSaved, preview, publishedPages }) {
    if (!publishedPages) return [];
    return [{
        id: "convert-a-legacy-document-title",
        async run(page) {
            const canvas = preview(page);
            const panel = page.getByRole("form", { name: "Document settings", exact: true });
            const settings = () => page.getByRole("button", { name: "Document settings", exact: true }).click();
            const title = panel.getByLabel("Title", { exact: true });
            const convert = panel.getByRole("button", { name: "Convert title", exact: true });
            const close = async () => {
                await panel.getByRole("button", { name: "Cancel", exact: true }).click();
                await panel.waitFor({ state: "hidden" });
            };
            const hiddenSource = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
            const file = await readFile(new URL("../fixtures/legacy-heading/manual.adoc", import.meta.url), "utf8");
            const legacy = Buffer.from(file.replace("Workshop notes\n==============", "Workshop notes  \n==============  ").replaceAll("\n", "\r\n"));
            const converted = Buffer.from(legacy.toString().replace("Workshop notes  \r\n==============  \r\n", "= Workshop notes  \r\n"));
            const importLegacy = async (id, bytes) => {
                const filename = `${id}.adoc`;
                await page.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
                    name: filename, mimeType: "text/plain", buffer: bytes,
                });
                await page.locator(`.preview[data-document-filename=${JSON.stringify(filename)}]`).waitFor();
                await canvas.locator("#content").getByText(/Workshop notes/).first().waitFor();
                await hiddenSource();
            };

            await importLegacy("legacy-title", legacy);
            assertSaved("legacy-title-import", legacy, await save(page));
            const publicationBefore = await publishedPages(page);
            const textBefore = publicationBefore.join("\n");
            for (const text of ["Workshop notes", "Morgan Example", "2026-12-04", "Inspect the pressure gauge."]) {
                assert(textBefore.includes(text), text);
            }
            await settings();
            await convert.waitFor({ timeout: 90000 });
            assert.equal(await title.isVisible(), false);
            await close();
            assertSaved("legacy-title-cancel", legacy, await save(page));

            await settings();
            await convert.waitFor({ timeout: 90000 });
            await convert.click();
            await title.waitFor();
            assert.equal(await title.inputValue(), "Workshop notes");
            await close();
            await canvas.getByRole("heading", { level: 1, name: "Workshop notes", exact: true }).waitFor();
            await canvas.getByRole("heading", { level: 2, name: "Instruments", exact: true }).waitFor();
            assertSaved("legacy-title-conversion", converted, await save(page));
            assert.deepEqual(await publishedPages(page), publicationBefore);

            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("legacy-title-undo", legacy, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("legacy-title-redo", converted, await save(page));
            await open(page, "legacy-title-reopened", converted, "Workshop notes");
            await settings();
            assert.equal(await title.inputValue(), "Workshop notes");
            assert.equal(await convert.isVisible(), false);
            await title.fill("Pump servicing and inspection");
            await panel.getByRole("button", { name: "Apply settings", exact: true }).click();
            await panel.waitFor({ state: "hidden" });
            const renamed = Buffer.from(converted.toString().replace("= Workshop notes", "= Pump servicing and inspection"));
            assertSaved("converted-title-rename", renamed, await save(page));
            const published = (await publishedPages(page)).join("\n");
            assert.match(published, /Pump servicing and inspection/);
            assert.match(published, /Morgan Example/);

            const compatibility = Buffer.from(legacy.toString().replace("*pressure gauge*", "+pressure gauge+"));
            await importLegacy("legacy-title-compatibility", compatibility);
            await settings();
            await panel.getByRole("alert").waitFor({ timeout: 90000 });
            assert.match(await panel.getByRole("alert").textContent(), /equivalent conversion/i);
            assert.equal(await convert.isVisible(), false);
            assert.equal(await title.isVisible(), false);
            await close();
            assertSaved("legacy-title-incompatible", compatibility, await save(page));
            await hiddenSource();
        },
    }, {
        id: "convert-underlined-headings-with-conditional-content",
        async run(page) {
            const heading = "Field instructions";
            const text = [
                "= " + heading, ":edition: shop", ":toc:", ":reproducible:", "",
                "ifdef::edition[]", "Calibration", "-----------", "",
                'ifeval::["{edition}" == "shop"]', "Check the gauge.", "endif::[]", "endif::edition[]", "",
                "ifndef::edition[Field copy.]", "", "Return to <<_calibration>>.", "",
            ].join("\r\n");
            const before = Buffer.from(text);
            const after = Buffer.from(text.replace("Calibration\r\n-----------", "== Calibration"));
            await open(page, "conditional-heading", before, heading);
            const baseline = await publishedPages(page);
            assert.match(baseline.join(" "), /Check the gauge/);
            const settings = page.getByRole("form", {name: "Document settings", exact: true});
            await page.getByRole("button", {name: "Document settings", exact: true}).click();
            const convert = settings.getByRole("button", {name: "Convert headings", exact: true});
            await convert.waitFor({timeout: 20000});
            await convert.click();
            await settings.getByRole("button", {name: "Cancel", exact: true}).click();
            await preview(page).locator("h2#_calibration").waitFor();
            assertSaved("convert the enabled conditional heading only", after, await save(page));
            assert.deepEqual(await publishedPages(page), baseline);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("restore the underlined conditional heading", before, await save(page));
            await open(page, "reopen-conditional-heading", after, heading);
            await preview(page).locator("h2#_calibration").waitFor();
        },
    }, {
        id: "convert-legacy-section-headings",
        async run(page) {
            const canvas = preview(page);
            const panel = page.getByRole("form", { name: "Document settings", exact: true });
            const settings = () => page.getByRole("button", { name: "Document settings", exact: true }).click();
            const convert = panel.getByRole("button", { name: "Convert headings", exact: true });
            const close = async () => {
                await panel.getByRole("button", { name: "Cancel", exact: true }).click();
                await panel.waitFor({ state: "hidden" });
            };
            const pdf = async () => {
                const [response] = await Promise.all([
                    page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
                        && response.request().method() === "POST", { timeout: 90000 }),
                    page.getByRole("button", { name: "PDF preview", exact: true }).click(),
                ]);
                assert(response.ok(), `PDF preview returned HTTP ${response.status()}`);
                const bytes = await response.body();
                await page.getByRole("button", { name: "Back to editor", exact: true }).click();
                return bytes;
            };
            const file = await readFile(new URL("../fixtures/legacy-heading/sections.adoc", import.meta.url), "utf8");
            const legacy = Buffer.from(file.replace("Panel inspection\n----------------", "Panel inspection  \n----------------  ").replaceAll("\n", "\r\n"));
            const converted = Buffer.from(legacy.toString()
                .replace("Panel inspection  \r\n----------------  \r\n", "== Panel inspection  \r\n")
                .replace("Signal flow\r\n~~~~~~~~~~~\r\n", "=== Signal flow\r\n"));
            await open(page, "legacy-section-headings", legacy, "Field operations");
            const baselinePdf = await pdf();
            await settings();
            await convert.waitFor({ timeout: 90000 });
            assert.equal(await panel.getByLabel("Title", { exact: true }).inputValue(), "Field operations");
            await close();
            assertSaved("cancel the certified section conversion", legacy, await save(page));

            await settings();
            await convert.waitFor({ timeout: 90000 });
            await convert.click();
            await close();
            const heading = canvas.getByRole("heading", { level: 2, name: /Panel inspection$/ });
            await heading.waitFor();
            assert.equal(await heading.getAttribute("id"), "panel");
            const nested = canvas.getByRole("heading", { level: 3, name: /Signal flow$/ });
            assert.equal(await nested.getAttribute("id"), "_signal_flow");
            for (const [label, target] of [["inspection", "panel"], ["signal flow", "_signal_flow"], ["more notes", "resume"]]) {
                assert.equal(await canvas.getByRole("link", { name: label, exact: true }).getAttribute("href"), `#${target}`);
            }
            assertSaved("convert only the AST-certified section headings", converted, await save(page));
            assert.deepEqual(await pdf(), baselinePdf);

            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo both section conversions in one step", legacy, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("redo both section conversions in one step", converted, await save(page));
            await open(page, "reopen-converted-section-headings", converted, "Field operations");
            const point = await heading.evaluate((element) => {
                const document = element.ownerDocument;
                const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
                const label = "Panel inspection";
                for (let node = walker.nextNode(); node; node = walker.nextNode()) {
                    const start = node.nodeValue.indexOf(label);
                    if (start < 0) continue;
                    const end = start + label.length;
                    const glyph = document.createRange();
                    glyph.setStart(node, end - 1);
                    glyph.setEnd(node, end);
                    const letter = glyph.getBoundingClientRect();
                    const box = element.getBoundingClientRect();
                    return { x: letter.right - box.left - letter.width / 4,
                        y: letter.top - box.top + letter.height / 2 };
                }
                throw new Error("The converted heading has no editable label text.");
            });
            await heading.click({ position: point });
            assert(await heading.evaluate((element) => {
                const selection = element.ownerDocument.getSelection();
                const label = "Panel inspection";
                const start = selection.focusNode?.nodeValue?.indexOf(label) ?? -1;
                return start >= 0 && selection.focusOffset === start + label.length;
            }), "The caret must be at the end of the heading label.");
            await page.keyboard.insertText(" and setup");
            const edited = Buffer.from(converted.toString().replace("== Panel inspection  ", "== Panel inspection and setup  "));
            assertSaved("edit the converted heading directly and keep its explicit ID", edited, await save(page));
            assert.equal(await canvas.getByRole("link", { name: "inspection", exact: true }).getAttribute("href"), "#panel");
            assert.match((await publishedPages(page)).join("\n"), /Panel inspection and setup/);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }];
}
