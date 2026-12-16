import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";

export function passthroughBlockWorkflows({open, preview, save, assertSaved, documentBytes, publishedPages}) {
    return [{
        id: "edit-plain-pass-paragraphs-and-nested-open-blocks",
        async run(page) {
            const title = "Calibration ranges";
            const body = "Before.\n\n[pass]\nStart < 3 & finish > 1.\nKeep *literal*.\n\nOutside.\n\n" +
                "****\n[pass,subs=\"attributes,specialchars,quotes\"]\n--\nPrint the number.\n--\n****\n\nAfter.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const canvas = preview(page);
            const text = canvas.locator("[data-edit-plain-passthrough]");
            const paragraph = text.filter({hasText: "Start <"});
            const nested = canvas.locator(".sidebarblock [data-edit-plain-passthrough]");
            const form = page.getByRole("form", {name: "Plain passthrough", exact: true});
            const field = form.getByLabel("Text", {exact: true});
            const apply = () => form.getByRole("button", {name: "Apply changes", exact: true}).click();
            await open(page, "styled-passthroughs", bytes(body), title);
            await paragraph.waitFor();
            assert.equal(await text.count(), 2);
            await paragraph.press("Alt+Enter");
            assert.equal(await field.inputValue(), "Start < 3 & finish > 1.\nKeep *literal*.");
            await field.fill("Start < 5 & finish > 1.\nKeep *literal*.");
            await apply();
            await form.waitFor({state: "hidden"});
            const first = body.replace("< 3", "< 5");
            assertSaved("keep the paragraph style and literal punctuation", bytes(first), await save(page));
            await nested.press("Alt+Enter");
            await field.fill("Print *markup*.");
            await apply();
            await form.getByRole("alert").waitFor();
            await field.press("Escape");
            assertSaved("reject changes activating inline markup in a custom profile", bytes(first), await save(page));
            await nested.hover();
            await canvas.getByRole("button", {name: "Edit plain passthrough", exact: true}).click();
            await field.fill("Print the result.");
            await apply();
            await form.waitFor({state: "hidden"});
            const second = first.replace("Print the number.", "Print the result.");
            const saved = await save(page);
            assertSaved("preserve the sidebar, substitution order and open delimiters", bytes(second), saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the nested edit", bytes(first), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo nested passthrough edit", saved, await save(page));
            await open(page, "reopen-styled-passthroughs", saved, title);
            await nested.waitFor();
            assert.equal((await nested.textContent()).trim(), "Print the result.");
            assert.match(await paragraph.textContent(), /Start < 5 & finish > 1\./);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Start < 5 & finish > 1\.\s+Keep \*literal\*\./);
                assert.match(printed, /Outside\.[\s\S]*Print the result\.[\s\S]*After\./);
            }
        },
    }, {
        id: "insert-literal-ranges-without-printing-html-entities",
        async run(page) {
            const title = "Printed limits";
            const original = documentBytes(title, "", "Before.\n", "crlf");
            const expected = documentBytes(title, "", "Before.\n\n++++\nA < B & C > D\n++++\n", "crlf");
            const canvas = preview(page);
            await open(page, "literal-comparisons", original, title);
            await canvas.getByText("Before.", {exact: true}).click();
            await chooseCommand(page, "insert", "Insert block…");
            const form = page.getByRole("form", {name: "Insert block", exact: true});
            await form.getByLabel("Block type", {exact: true}).selectOption({label: "Plain passthrough"});
            await form.getByLabel("Text", {exact: true}).fill("A < B & C > D");
            await form.getByRole("button", {name: "Insert", exact: true}).click();
            const block = canvas.locator("[data-edit-plain-passthrough]");
            await block.waitFor();
            const saved = await save(page);
            assertSaved("use portable literal comparisons", expected, saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo literal comparison insertion", original, await save(page));
            await open(page, "reopen-literal-comparisons", saved, title);
            assert.equal((await block.textContent()).trim(), "A < B & C > D");
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (publishedPages) assert.match((await publishedPages(page)).join("\n"), /A < B & C > D/);
        },
    }, {
        id: "edit-plain-passthrough-block-with-document-fields",
        async run(page) {
            const title = "Calibration instructions";
            const attrs = ":model: CM14\n";
            const body = "Before the block.\n\n[subs=\"specialchars,attributes\"]\n+++++\n\nUse {model} in the test.\n" +
                "Keep *typed* markings. \n\n+++++\n\nAfter the first block.\n\n++++\n<strong>Raw formatting remains opaque.</strong>\n++++\n\nKeep this note.\n";
            const bytes = text => documentBytes(title, attrs, text, "crlf");
            const canvas = preview(page);
            const block = canvas.locator("[data-edit-plain-passthrough]");
            const panel = page.getByRole("form", {name: "Plain passthrough", exact: true});
            const action = canvas.getByRole("button", {name: "Edit plain passthrough", exact: true});
            const relativeBounds = () => block.evaluate(element => {
                const bounds = element.getBoundingClientRect();
                const origin = element.ownerDocument.querySelector("#content").getBoundingClientRect();
                return [bounds.x - origin.x, bounds.y - origin.y, bounds.width, bounds.height];
            });
            await open(page, "plain-passthrough-document-fields", bytes(body), title);
            await block.waitFor();
            assert.equal(await block.count(), 1);
            assert.match(await block.textContent(), /Use CM14 in the test\.\nKeep \*typed\* markings\./);
            const baseline = await relativeBounds();
            await block.hover();
            await action.waitFor();
            assert.deepEqual(await relativeBounds(), baseline);
            await action.click();
            await panel.getByText("Document fields expand in the output.", {exact: true}).waitFor();
            assert.match(await panel.innerText(), /Document field model shows CM14/);
            assert.deepEqual(await relativeBounds(), baseline);
            const first = panel.getByLabel("Text 1", {exact: true});
            const second = panel.getByLabel("Text 2", {exact: true});
            assert.equal(await first.inputValue(), "\nUse ");
            assert.equal(await second.inputValue(), " in the test.\nKeep *typed* markings. \n");
            await first.fill("\nIgnored ");
            await first.press("Escape");
            assertSaved("cancel the plain passthrough changes", bytes(body), await save(page));
            await block.press("Alt+Enter");
            await first.fill("\nInspect ");
            await second.fill(" after calibration.\nKeep *typed* markings. \n");
            await panel.getByRole("button", {name: "Apply changes", exact: true}).click();
            const edited = body.replace("Use {model} in the test.", "Inspect {model} after calibration.");
            await block.getByText("Inspect CM14 after calibration.", {exact: false}).waitFor();
            assertSaved("preserve the field, substitution order, whitespace, and five original delimiters", bytes(edited), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire plain passthrough edit", bytes(body), await save(page));
            await open(page, "reopen-plain-passthrough-document-fields", bytes(edited), title);
            await block.getByText("Inspect CM14 after calibration.", {exact: false}).waitFor();
            assert.equal(await canvas.getByText("Raw formatting remains opaque.", {exact: true}).getAttribute("data-edit-plain-passthrough"), null);
            assertSaved("reopen the plain and opaque blocks exactly", bytes(edited), await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Inspect CM14 after calibration\.\s+Keep \*typed\* markings\./);
                assert.match(printed, /After the first block\.[\s\S]*Keep this note\./);
            }
        },
    }, {
        id: "insert-plain-passthrough-block-from-rich-text",
        async run(page) {
            const title = "Printed instructions";
            const before = "Retain this note.";
            const original = documentBytes(title, "", before + "\n", "crlf");
            const expected = documentBytes(title, "", before + "\n\n[subs=specialchars]\n++++\nKeep *all* text as typed ...\nNext line.\n++++\n", "crlf");
            const canvas = preview(page);
            await open(page, "insert-plain-passthrough", original, title);
            await canvas.getByText(before, {exact: true}).click();
            await chooseCommand(page, "insert", "Insert block…");
            const form = page.getByRole("form", {name: "Insert block", exact: true});
            await form.getByLabel("Block type", {exact: true}).selectOption({label: "Plain passthrough"});
            const field = form.getByLabel("Text", {exact: true});
            await field.fill("<em>HTML must remain outside this form</em>");
            await form.getByRole("button", {name: "Insert", exact: true}).click();
            await form.getByRole("alert").waitFor();
            assertSaved("reject markup in the plain form before changing source", original, await save(page));
            await field.fill("Keep *all* text as typed ...\nNext line.");
            await form.getByRole("button", {name: "Insert", exact: true}).click();
            const block = canvas.locator("[data-edit-plain-passthrough]");
            await block.waitFor();
            assertSaved("insert the delimited plain text block", expected, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo just the new plain text block", original, await save(page));
            await open(page, "reopen-inserted-plain-passthrough", expected, title);
            await block.waitFor();
            assertSaved("reopen the new block without changing the saved bytes", expected, await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Keep \*all\* text as typed \.\.\.\s+Next line\./);
            }
        },
    }];
}
