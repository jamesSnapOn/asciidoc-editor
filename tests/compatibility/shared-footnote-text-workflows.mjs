import assert from "node:assert/strict";
import {extractPdfText} from "./pdf-text.mjs";

export function sharedFootnoteTextWorkflows({open, preview, save, assertSaved, documentBytes, publishedPdf, pdfLinkReport}) {
    const checkPublishedNotes = async (page, notes) => {
        const pdf = await publishedPdf(page);
        const printed = extractPdfText(pdf).replace(/\s+/g, " ");
        const links = process.env.PDF_GEOMETRY_PYTHON ? pdfLinkReport(pdf).links : undefined;
        for (const [index, [body, marks]] of notes.entries()) {
            const number = index + 1;
            assert.equal(printed.split(body).length - 1, 1, `note ${number} prints once`);
            assert.equal(printed.split(`[${number}]`).length - 1, marks + 1,
                `note ${number} prints its label and every reference`);
            if (links) {
                const incoming = links.filter(([, target]) => target === `_footnotedef_${number}`);
                assert.equal(incoming.length, marks, `the marks reach the named destination for note ${number}`);
                assert.equal(new Set(incoming.map(([, , destinationPage]) => destinationPage)).size, 1);
                assert.equal(links.filter(([, target]) => target === `_footnoteref_${number}`).length, 1,
                    `note ${number} links back to its first mark`);
            }
        }
        return printed;
    };
    return [{
        id: "edit-shared-footnote-text-from-a-reference",
        async run(page) {
            const title = "Routine inspection notes";
            const body = "Read the gauge.footnoteref:[reading,  Use the calibrated gauge.  ]  \n\n"
                + "Check the dial.footnote:reading[]\n\n"
                + "Recheck the reading.footnoteref:[reading]\n\n"
                + "Log the result.footnote:reading[Original ignored wording.]\n\n"
                + "Keep this instruction.footnote:[The unrelated note stays here.]\n\n";
            const original = documentBytes(title, "", body, "crlf");
            const revisedText = "Use the digital gauge & record the reading.";
            const revised = documentBytes(title, "", body.replace("Use the calibrated gauge.", revisedText.replace("&", "&amp;")), "crlf");
            const canvas = preview(page);
            const inline = page.getByRole("form", {name: "Edit inline element", exact: true});
            const editor = page.getByRole("form", {name: "Edit shared footnote", exact: true});
            const begin = async text => {
                await canvas.locator('.paragraph p').filter({hasText: text}).locator('[data-edit-inline-macro]').press("Alt+Enter");
                assert.equal(await inline.getByLabel("Existing footnote ID", {exact: true}).inputValue(), "reading");
                await inline.getByRole("button", {name: "Edit shared footnote text", exact: true}).click({timeout: 5000});
            };
            const field = editor.getByLabel("Footnote text", {exact: true});
            const apply = editor.getByRole("button", {name: "Apply shared text", exact: true});
            const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);

            await open(page, "edit-shared-footnote-from-reuse", original, title);
            await sourceHidden();
            await begin("Check the dial.");
            assert.equal(await field.inputValue(), "Use the calibrated gauge.");
            await field.fill("Cancel this change.");
            await field.press("Escape");
            await editor.waitFor({state: "hidden"});
            assertSaved("cancel editing the shared note", original, await save(page));

            await begin("Recheck the reading.");
            await field.fill(revisedText);
            await apply.click();
            await editor.waitFor({state: "hidden"});
            const rendered = canvas.locator("#footnotes").getByText(/Use the digital gauge & record the reading/);
            await rendered.waitFor();
            assert.equal(await rendered.count(), 1);
            const destinations = await canvas.locator('sup.footnoteref a').evaluateAll(nodes => nodes.map(node => node.getAttribute("href")));
            assert.equal(destinations.length, 3);
            assert(destinations.every(destination => destination === destinations[0]));
            assertSaved("edit only the original shared note text", revised, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the one change to the shared note", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-shared-footnote-from-reuse", revised, title);
            await sourceHidden();
            await begin("Check the dial.");
            assert.equal(await field.inputValue(), revisedText);
            await field.press("Escape");
            if (publishedPdf) {
                const printed = await checkPublishedNotes(page, [[revisedText, 4], ["The unrelated note stays here.", 1]]);
                for (const paragraph of ["Read the gauge.", "Check the dial.", "Recheck the reading.", "Log the result."]) {
                    assert(printed.includes(paragraph));
                }
                assert(!printed.includes("Original ignored wording."));
            }
        },
    }, {
        id: "edit-ordinary-words-around-shared-footnote-formatting",
        async run(page) {
            const title = "Calibrated inspection";
            const attrs = ":product: Flow meter\n";
            const body = "Read the gauge.footnoteref:[reading,  Compare the *calibrated* {product} and the `console` after shutdown.  ]  \n\n"
                + "Recheck the reading.footnote:reading[]\n\n"
                + "Keep the unrelated note.footnote:[Keep the reference record.]\n\n";
            const original = documentBytes(title, attrs, body, "crlf");
            const revised = documentBytes(title, attrs, body.replace("Compare the", "Review the")
                .replace("and the", "alongside the").replace("after shutdown.", "before the shift."), "crlf");
            const canvas = preview(page);
            const edit = page.getByRole("form", {name: "Edit inline element", exact: true});
            const editor = page.getByRole("form", {name: "Edit shared footnote", exact: true});
            const begin = async () => {
                await canvas.locator('.paragraph p').filter({hasText: "Recheck the reading."})
                    .locator('[data-edit-inline-macro]').press("Alt+Enter");
                await edit.getByRole("button", {name: "Edit shared footnote text", exact: true}).click();
                const error = edit.getByRole("alert");
                await editor.or(error).waitFor({timeout: 5000});
                if (await error.isVisible()) assert.fail(await error.textContent());
            };
            const first = editor.getByRole("textbox", {name: "Footnote text 1", exact: true});
            const middle = editor.getByRole("textbox", {name: "Footnote text 2", exact: true});
            const last = editor.getByRole("textbox", {name: "Footnote text 3", exact: true});

            await open(page, "revise-formatted-shared-footnote", original, title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await begin();
            assert.deepEqual(await Promise.all([first.inputValue(), middle.inputValue(), last.inputValue()]),
                ["Compare the", "and the", "after shutdown."]);
            assert.match(await editor.textContent(), /calibrated\s+Flow meter/);
            assert.match(await editor.textContent(), /console/);
            await first.fill("Cancel this change");
            await first.press("Escape");
            await editor.waitFor({state: "hidden"});
            assertSaved("cancel editing literal text in a formatted shared footnote", original, await save(page));

            await begin();
            await first.fill("Review the");
            await middle.fill("alongside the");
            await last.fill("before the shift.");
            await editor.getByRole("button", {name: "Apply shared text", exact: true}).click();
            await editor.waitFor({state: "hidden"});
            const note = canvas.locator("#footnotes .footnote").filter({hasText: "before the shift."});
            await note.waitFor();
            assert.equal(await note.locator("strong").textContent(), "calibrated");
            assert.equal(await note.locator("code").textContent(), "console");
            assert.match(await note.textContent(), /Review the calibrated Flow meter alongside the console before the shift\./);
            assertSaved("write only the three literal source runs", revised, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the complete edit as one action", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo all three literal runs", revised, await save(page));
            await open(page, "reopen-formatted-shared-footnote", revised, title);
            await begin();
            assert.deepEqual(await Promise.all([first.inputValue(), middle.inputValue(), last.inputValue()]),
                ["Review the", "alongside the", "before the shift."]);
            await first.press("Escape");
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (publishedPdf) {
                const printed = await checkPublishedNotes(page, [
                    ["Review the calibrated Flow meter alongside the console before the shift.", 2],
                    ["Keep the reference record.", 1],
                ]);
                assert(printed.includes("Read the gauge."));
                assert(printed.includes("Recheck the reading."));
            }
        },
    }, {
        id: "guard-a-shared-footnote-with-indirect-text",
        async run(page) {
            const title = "Footnote with a configured product";
            const original = documentBytes(title, ":product: Flow meter\n",
                "First reading.footnote:meter[*{product}*]\n\nSecond reading.footnote:meter[]\n", "crlf");
            await open(page, "guard-shared-footnote-indirection", original, title);
            const canvas = preview(page);
            const reuse = canvas.locator(".paragraph p").filter({hasText: "Second reading."}).locator("[data-edit-inline-macro]");
            await reuse.press("Alt+Enter");
            const edit = page.getByRole("form", {name: "Edit inline element", exact: true});
            await edit.getByRole("button", {name: "Edit shared footnote text", exact: true}).click();
            await edit.getByRole("alert").getByText(/formatting or an attribute/).waitFor();
            await page.keyboard.press("Escape");
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            assertSaved("leave protected note formatting and the attribute untouched", original, await save(page));
            const strong = canvas.locator("#footnotes strong");
            await strong.waitFor();
            assert.equal(await strong.textContent(), "Flow meter");
        },
    }, {
        id: "preserve-an-unset-attribute-in-a-shared-footnote",
        async run(page) {
            const title = "Notes by output variant";
            const body = "First use.footnote:meter[Inspect the {gauge-label} before a reading.]\n\nSecond use.footnote:meter[]\n\n";
            const original = documentBytes(title, ":attribute-missing: skip\n", body, "crlf");
            await open(page, "preserve-unset-shared-footnote-attribute", original, title);
            const canvas = preview(page);
            const note = canvas.locator("#footnotes .footnote").filter({hasText: "{gauge-label}"});
            await note.waitFor();
            await canvas.locator(".paragraph p").filter({hasText: "Second use."}).locator("[data-edit-inline-macro]").press("Alt+Enter");
            const inline = page.getByRole("form", {name: "Edit inline element", exact: true});
            await inline.getByRole("button", {name: "Edit shared footnote text", exact: true}).click();
            const editor = page.getByRole("form", {name: "Edit shared footnote", exact: true});
            const guard = inline.getByRole("alert");
            await editor.or(guard).waitFor({timeout: 5000});
            if (await guard.isVisible()) assert.fail(await guard.textContent());
            assert.equal(await editor.getByRole("textbox", {name: "Footnote text", exact: true}).count(), 0,
                "A computed attribute must never be treated as ordinary text, even when currently unset");
            const text = editor.getByRole("textbox", {name: "Footnote text 1", exact: true});
            assert.equal(await text.inputValue(), "Inspect the");
            assert.equal(await editor.getByRole("textbox", {name: "Footnote text 2", exact: true}).inputValue(), "before a reading.");
            await text.fill("Check the");
            await editor.getByRole("button", {name: "Apply shared text", exact: true}).click();
            await editor.waitFor({state: "hidden"});
            const revised = documentBytes(title, ":attribute-missing: skip\n", body.replace("Inspect the", "Check the"), "crlf");
            assertSaved("keep the unset attribute beside the revised words", revised, await save(page));
            await note.filter({hasText: /Check the \{gauge-label\} before a reading\./}).waitFor();
            if (publishedPdf) {
                const printed = await checkPublishedNotes(page, [["Check the {gauge-label} before a reading.", 2]]);
                assert(printed.includes("First use."));
                assert(printed.includes("Second use."));
            }
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "guard-a-legacy-shared-footnote-with-a-padded-id",
        async run(page) {
            const title = "Imported footnote IDs";
            const original = documentBytes(title, "",
                "First reading.footnoteref:[ reading , Inspect the dial.]\n\nSecond reading.footnote:reading[]\n", "crlf");
            await open(page, "guard-legacy-footnote-id-spaces", original, title);
            const reuse = preview(page).locator(".paragraph p").filter({hasText: "Second reading."}).locator("[data-edit-inline-macro]");
            await reuse.press("Alt+Enter");
            const edit = page.getByRole("form", {name: "Edit inline element", exact: true});
            await edit.getByRole("button", {name: "Edit shared footnote text", exact: true}).click();
            const alert = edit.getByRole("alert");
            await alert.waitFor();
            assert.match(await alert.textContent(), /shared note and its selected reference could not be located/);
            await page.keyboard.press("Escape");
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            assertSaved("preserve the profile-specific legacy ID and both marks", original, await save(page));
        },
    }];
}
