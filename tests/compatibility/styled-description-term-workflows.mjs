import assert from "node:assert/strict";

export function styledDescriptionTermWorkflows({open, preview, save, assertSaved, documentBytes, selectText, publishedPages, publishedPdf, pdfLinkReport}) {
    return [{
        id: "nest-a-description-inside-a-definition",
        async run(page) {
            const title = "Terminology";
            const bytes = body => documentBytes(title, "", "Valve:: Maintains pressure.\n" + body + "Gauge:: Displays pressure.\n\nClosing note.\n", "crlf");
            const child = "+\nSeal::: Keeps fluid inside.\n";
            const detail = "+\n----\nSeal size 15\n----\n";
            const canvas = preview(page);
            const tools = page.getByRole("toolbar", {name: "This block", exact: true});
            const add = tools.getByRole("button", {name: "Insert in definition…", exact: true});
            const form = page.getByRole("form", {name: "Insert block", exact: true});
            const kind = form.getByLabel("Block type", {exact: true});
            const insert = form.getByRole("button", {name: "Insert", exact: true});
            const nested = canvas.locator(".dlist dd > .dlist");
            await open(page, "nested-definitions", bytes(""), title);
            await canvas.getByText("Maintains pressure.", {exact: true}).click();
            await add.click();
            await kind.selectOption({label: "Description list"});
            await form.getByLabel("Term", {exact: true}).fill("Seal");
            await form.getByLabel("Definition", {exact: true}).fill("Keeps fluid inside.");
            await insert.click();
            await nested.getByText("Seal", {exact: true}).waitFor();
            assertSaved("attach a nested description instead of adding another peer", bytes(child), await save(page));
            await nested.getByText("Keeps fluid inside.", {exact: true}).click();
            await add.click();
            await kind.selectOption({label: "Listing"});
            await form.getByLabel("Code or text", {exact: true}).fill("Seal size 15");
            await insert.click();
            await nested.locator(".listingblock").waitFor();
            const saved = await save(page);
            assertSaved("keep the listing in the nested definition", bytes(child + detail), saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the nested listing", bytes(child), await save(page));
            await open(page, "reopen-nested-definitions", saved, title);
            await nested.locator(".listingblock").waitFor();
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Valve[\s\S]*Seal[\s\S]*Seal size 15[\s\S]*Gauge[\s\S]*Closing note/);
            }
        },
    }, {
        id: "attach-a-quotation-and-image-to-a-shared-definition",
        async run(page) {
            const title = "Vocabulary";
            const heading = ".Equipment terms\n[horizontal,labelwidth=35]\n";
            const term = "Isolation valve::\nValve:: Maintains pressure.  \n";
            const neighbor = "Gauge:: Displays pressure.\n";
            const quote = "\n+\n.Field notes\n[quote,\"Avery Lane\"]\n____\nCheck the dial.\n____\n";
            const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIW2P4z8DwHwAFgAI/ScLttAAAAABJRU5ErkJggg==";
            const figure = "\n+\nimage::data:image/png;base64," + png + "[meter]\n";
            const bytes = entries => documentBytes(title, "", heading + entries + "\nKeep the closing note.\n", "crlf");
            const original = bytes(term + neighbor);
            await open(page, "definition-attachments", original, title);
            const canvas = preview(page);
            const tools = page.getByRole("toolbar", {name: "This block", exact: true});
            const alias = canvas.getByText("Isolation valve", {exact: true});
            const definition = canvas.getByText("Maintains pressure.", {exact: true});
            const owner = canvas.locator(".hdlist2").filter({hasText: "Maintains pressure."});
            const insert = page.getByRole("form", {name: "Insert block", exact: true});
            await alias.click();
            await tools.getByRole("button", {name: "Insert in definition…", exact: true}).click();
            await insert.getByLabel("Block type", {exact: true}).selectOption({label: "Quotation"});
            await insert.getByLabel("Title", {exact: true}).fill("Field notes");
            await insert.getByLabel("Attribution", {exact: true}).fill("Avery Lane");
            await insert.getByLabel("Text", {exact: true}).fill("Check the dial.");
            await insert.getByRole("button", {name: "Insert", exact: true}).click();
            await owner.locator(".quoteblock").waitFor();
            assertSaved("attach to the definition shared by both terms", bytes(term + quote + neighbor), await save(page));
            const imageForm = page.getByRole("form", {name: "Insert image", exact: true});
            const imageButton = tools.getByRole("button", {name: "Insert image in definition…", exact: true});
            await definition.click();
            await imageButton.click();
            await imageForm.getByLabel("Description", {exact: true}).press("Escape");
            assertSaved("cancel a new image", bytes(term + quote + neighbor), await save(page));
            await definition.click();
            await imageButton.click();
            await imageForm.locator('input[type="file"]').setInputFiles({
                name: "meter.png", mimeType: "image/png", buffer: Buffer.from(png, "base64"),
            });
            await imageForm.getByText("meter.png", {exact: true}).waitFor();
            await imageForm.getByRole("button", {name: "Insert image", exact: true}).click();
            await owner.getByRole("img", {name: "meter", exact: true}).waitFor();
            const attached = await save(page);
            assertSaved("both attachments precede the following term", bytes(term + quote + figure + neighbor), attached);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the attached image", bytes(term + quote + neighbor), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-definition-attachments", attached, title);
            await definition.click();
            await tools.getByRole("button", {name: "Move entry down", exact: true}).click();
            assertSaved("move the shared definition with all of its children", bytes(neighbor + term + quote + figure), await save(page));
            await owner.getByRole("img", {name: "meter", exact: true}).waitFor();
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Gauge[\s\S]*Isolation valve[\s\S]*Check the dial\.[\s\S]*Avery Lane[\s\S]*Keep the closing note/);
            }
        },
    }, {
        id: "add-an-alternate-term-to-a-description-entry",
        async run(page) {
            const title = "Alternate names for equipment";
            const original = "[horizontal]\nValve:: Maintains pressure.  \nGauge:: Displays pressure.\n\nRetain this note.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const edited = bytes(original.replace("Valve::", "Isolation valve::\nValve::"));
            const canvas = preview(page);
            const tools = page.getByRole("toolbar", {name: "This block", exact: true});
            const add = tools.getByRole("button", {name: "Add alternate term", exact: true});
            const form = page.getByRole("form", {name: "Add alternate term", exact: true});
            const definition = canvas.getByText("Maintains pressure.", {exact: true});
            await open(page, "add-description-alias", bytes(original), title);
            await definition.click();
            await add.click({timeout: 3500});
            await form.getByLabel("Term", {exact: true}).fill("Discarded");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel adding an alias", bytes(original), await save(page));
            await definition.click();
            await add.click();
            await form.getByLabel("Term", {exact: true}).fill("Isolation valve");
            await form.getByRole("button", {name: "Add alternate term", exact: true}).click();
            await form.waitFor({state: "hidden"});
            const label = canvas.locator(".hdlist1").filter({hasText: "Isolation valve"});
            assert.equal(await label.getByText("Valve", {exact: true}).count(), 1);
            assertSaved("add a separate term with the existing definition", edited, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo adding the alternate name", bytes(original), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-description-alias", edited, title);
            assert(await selectText(label.getByText("Isolation valve", {exact: true}), "Isolation", true));
            await page.keyboard.insertText("Control");
            const updated = bytes(original.replace("Valve::", "Control valve::\nValve::"));
            assertSaved("type directly into the saved alternate name", updated, await save(page));
            const alternate = canvas.locator(".hdlist1").getByText("Control valve", {exact: true});
            await alternate.click();
            await tools.getByRole("button", {name: "Delete alternate term", exact: true}).click();
            assertSaved("remove the alias while its original term and definition survive", bytes(original), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo removing only the alternate term", updated, await save(page));
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Control valve[\s\S]*Valve[\s\S]*Gauge/);
                assert.equal(text.match(/Maintains pressure\./g)?.length, 1);
            }
        },
    }, {
        id: "type-directly-in-plain-description-terms",
        async run(page) {
            const title = "Calibration terms";
            const original = "[horizontal]\nValve alias::\nValve::  Keeps pressure steady.  \n\nRetain this note.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const canvas = preview(page);
            await open(page, "edit-direct-description-terms", bytes(original), title);
            const term = canvas.locator(".hdlist1 [contenteditable=true]").filter({hasText: /^Valve$/});
            await term.waitFor({timeout: 3500});
            const alias = canvas.locator(".hdlist1 [contenteditable=true]").filter({hasText: /^Valve alias$/});
            assert(await selectText(alias, "alias", true));
            await page.keyboard.insertText("model");
            assert(await selectText(term, "Valve", true));
            await page.keyboard.insertText("Control valve");
            const definition = canvas.getByText("Keeps pressure steady.", {exact: true});
            assert(await selectText(definition, "steady", true));
            await page.keyboard.insertText("stable");
            const edited = bytes(original.replace("Valve alias", "Valve model")
                .replace("Valve::", "Control valve::").replace("steady", "stable"));
            assertSaved("type in both terms and the definition without losing owned spacing", edited, await save(page));
            await open(page, "reopen-direct-description-terms", edited, title);
            await canvas.locator(".hdlist1 [contenteditable=true]").filter({hasText: /^Control valve$/}).waitFor();
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Valve model[\s\S]*Control valve/);
                assert.match(text, /Keeps pressure stable\./);
            }
        },
    }, {
        id: "organize-description-entries-from-the-canvas",
        async run(page) {
            const title = "Service manual vocabulary";
            const heading = '.Equipment terms\n[horizontal,labelwidth=35]\n';
            const valve = "Valve alias::\nValve:: Maintains pressure.  \n+\n[source,text]\n----\nrecord torque\n----\n";
            const gauge = "Gauge:: Displays pressure.\n";
            const seal = "Seal:: Keeps debris out.\n";
            const tail = "\nKeep this note.  \n";
            const bytes = entries => documentBytes(title, "", heading + entries + tail, "crlf");
            const canvas = preview(page);
            const form = page.getByRole("form", {name: "Insert description entry", exact: true});
            const tools = page.getByRole("toolbar", {name: "This block", exact: true});
            const insert = tools.getByRole("button", {name: "Insert entry before", exact: true});
            const definition = text => canvas.getByText(text, {exact: true});
            await open(page, "organize-description-entries", bytes(valve + gauge), title);
            await definition("Displays pressure.").click();
            await insert.click();
            await form.getByLabel("Term", {exact: true}).fill("Discarded");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel inserting a description entry", bytes(valve + gauge), await save(page));
            await definition("Displays pressure.").click();
            await insert.click();
            await form.getByLabel("Term", {exact: true}).fill("Seal");
            await form.getByLabel("Definition", {exact: true}).fill("Keeps debris out.");
            await form.getByRole("button", {name: "Insert entry", exact: true}).click();
            await form.waitFor({state: "hidden"});
            assertSaved("insert between complete description entries", bytes(valve + seal + gauge), await save(page));

            await definition("Maintains pressure.").click();
            await tools.getByRole("button", {name: "Move entry down", exact: true}).click();
            const moved = bytes(seal + valve + gauge);
            assertSaved("move the aliases and continuation with their definition", moved, await save(page));
            await definition("Keeps debris out.").hover();
            await canvas.getByRole("button", {name: "Delete description entry", exact: true}).click();
            assertSaved("delete one entry through its local action", bytes(valve + gauge), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the entry deletion", moved, await save(page));
            await open(page, "reopen-organized-description-entries", moved, title);
            await definition("Maintains pressure.").press("Alt+Shift+Enter");
            assertSaved("delete a whole compound entry using the keyboard", bytes(seal + gauge), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the compound deletion", moved, await save(page));
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Seal[\s\S]*Valve alias[\s\S]*Valve[\s\S]*record torque[\s\S]*Gauge[\s\S]*Keep this note/);
            }
        },
    }, {
        id: "format-horizontal-description-list-columns",
        async run(page) {
            const title = "Calibration vocabulary";
            const body = ".Key terms\n[horizontal#key-terms.guide%strong,labelwidth=\"25%\",itemwidth=75,custom=\"opaque,value\"]  \nValve:: Maintains steady pressure.  \nGauge:: Displays pressure.\n\nRetain this note.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const changed = body.replace('%strong,labelwidth="25%",itemwidth=75', ',labelwidth="40%",itemwidth=60');
            const reset = changed.replace(',labelwidth="40%",itemwidth=60', '');
            const canvas = preview(page);
            const shell = canvas.locator(".hdlist#key-terms[data-edit-description-layout]");
            const form = page.getByRole("form", {name: "Description list layout", exact: true});
            const terms = form.getByLabel("Term column width (%)", {exact: true});
            const definitions = form.getByLabel("Definition column width (%)", {exact: true});
            const bold = form.getByLabel("Bold terms", {exact: true});
            const openLayout = () => shell.press("Alt+Enter");
            const apply = async () => {
                await form.getByRole("button", {name: "Apply layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const widths = () => shell.locator("colgroup > col").evaluateAll(columns =>
                columns.map(column => column.style.width));
            await open(page, "horizontal-description-widths", bytes(body), title);
            await openLayout();
            assert.equal(await terms.inputValue(), "25%");
            assert.equal(await definitions.inputValue(), "75");
            assert(await bold.isChecked());
            await terms.fill("40%");
            await terms.press("Escape");
            assertSaved("cancel the column width edit", bytes(body), await save(page));
            await openLayout();
            await terms.fill("40%");
            await definitions.fill("60");
            await bold.uncheck();
            await apply();
            assert.deepEqual(await widths(), ["40%", "60%"]);
            assert.equal(await shell.locator(".hdlist1.strong").count(), 0);
            assertSaved("apply column widths while leaving neighboring metadata", bytes(changed), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo both column widths and the bold option together", bytes(body), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo the description list format", bytes(changed), await save(page));
            await open(page, "reopen-horizontal-description-widths", bytes(changed), title);
            assert.deepEqual(await widths(), ["40%", "60%"]);
            await openLayout();
            await terms.fill("");
            await definitions.fill("");
            await apply();
            assert.deepEqual(await widths(), []);
            assertSaved("restore automatic column widths", bytes(reset), await save(page));
            const definition = shell.getByText("Maintains steady pressure.", {exact: true});
            assert(await selectText(definition, "steady", true));
            await page.keyboard.insertText("stable");
            assertSaved("keep the definition visually editable", bytes(reset.replace("steady", "stable")), await save(page));
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Valve[^\n]*Maintains stable pressure\./);
                assert.match(text, /Gauge[^\n]*Displays pressure\./);
            }
        },
    }, {
        id: "format-marked-description-lists-for-publishing",
        async run(page) {
            const title = "Equipment terms";
            const body = "[.equipment]\n*Valve*:: Maintains steady pressure.  \nGauge:: Displays pressure.\n\nRetain this note.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const numbered = body.replace("[.equipment]", '[.equipment]\n[ordered]\n[subject-stop=" —"]');
            const stacked = body.replace("[.equipment]", "[.equipment]\n[unordered]\n[.stack]");
            const canvas = preview(page);
            const shell = canvas.locator(".dlist[data-edit-description-layout]");
            const selector = page.getByRole("form", {name: "Description list layout", exact: true});
            const openLayout = () => shell.press("Alt+Enter");
            const layout = selector.getByLabel("Layout", {exact: true});
            const custom = selector.getByLabel("Use a custom separator", {exact: true});
            const stop = selector.getByLabel("Separator after term", {exact: true});
            const stack = selector.getByLabel("Stack term above definition", {exact: true});
            const apply = async () => {
                await selector.getByRole("button", {name: "Apply layout", exact: true}).click();
                try {
                    await selector.waitFor({state: "hidden"});
                } catch (error) {
                    const alerts = await selector.getByRole("alert").allTextContents();
                    if (alerts.length) throw new Error(alerts.join("\n"), {cause: error});
                    throw error;
                }
            };
            await open(page, "marked-description-list", bytes(body), title);
            await openLayout();
            await layout.selectOption({label: "Numbered terms"}, {timeout: 3500});
            await custom.check();
            await stop.fill(" —");
            await stop.press("Escape");
            assertSaved("cancel the description layout change", bytes(body), await save(page));

            await openLayout();
            await layout.selectOption({label: "Numbered terms"});
            await custom.check();
            await stop.fill(" —");
            await apply();
            const term = shell.locator('dt[data-description-marker="1."]');
            await term.waitFor();
            assert(await term.evaluate(element => {
                const view = element.ownerDocument.defaultView;
                return view.getComputedStyle(element, "::before").content.includes("1.") &&
                    view.getComputedStyle(element, "::after").content.includes("—");
            }));
            assertSaved("number the authored terms with an exact custom separator", bytes(numbered), await save(page));
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /1\.\s+Valve — Maintains steady pressure\.[\s\S]*2\.\s+Gauge — Displays pressure\./);
            }
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire marked layout change", bytes(body), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-numbered-terms", bytes(numbered), title);
            await openLayout();
            assert.equal(await stop.inputValue(), " —");
            await layout.selectOption({label: "Bulleted terms"});
            await stack.check();
            await custom.uncheck();
            await apply();
            await shell.locator('dt[data-description-marker="•"]').first().waitFor();
            assertSaved("use stacked bullet markers with the default separator", bytes(stacked), await save(page));
            const definition = shell.getByText("Maintains steady pressure.", {exact: true});
            assert(await selectText(definition, "steady", true));
            await page.keyboard.insertText("stable");
            const edited = bytes(stacked.replace("steady", "stable"));
            assertSaved("edit the definition without changing its published layout", edited, await save(page));
            await open(page, "reopen-stacked-terms", edited, title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /•\s+Valve[^\n]*\n[^\n]*Maintains stable pressure\./);
            }
        },
    }, {
        id: "edit-styled-description-terms-in-the-canvas",
        async run(page) {
            const title = "Calibration terms";
            const href = "https://example.invalid/guide";
            const original = "Compact alias::\n" +
                `Before **gauge** after link:${href}[service guide]  ::  Keep *all* original definition bytes.  \n\n` +
                "Neighbor:: Unchanged definition.\n\nKeep this note.\n";
            const bytes = body => documentBytes(title, "", body, "crlf");
            const canvas = preview(page);
            const terms = canvas.locator(".dlist > dl > dt");
            const term = terms.nth(1);
            const description = canvas.locator(".dlist > dl > dd > p").first();
            await open(page, "styled-description-term", bytes(original), title);
            await term.getByRole("link", {name: "service guide", exact: true}).waitFor();
            assert.equal(await term.getAttribute("contenteditable"), "true");
            await term.locator("strong").hover();
            await canvas.getByRole("button", {name: "Edit description term", exact: true}).click();
            assert.equal(await page.getByRole("form", {name: "Description term", exact: true}).count(), 0);
            assert(await term.evaluate(element => element.ownerDocument.activeElement === element));
            await page.keyboard.press("Escape");
            assert(await term.evaluate(element => element.ownerDocument.activeElement !== element));
            assertSaved("leave the term without editing its source", bytes(original), await save(page));

            assert(await selectText(term, "Before", true));
            await page.keyboard.insertText("Inspect");
            const first = original.replace("Before", "Inspect");
            assertSaved("type before bold in the term", bytes(first), await save(page));

            assert(await selectText(term.locator("strong"), "gauge", false));
            await page.keyboard.insertText(" head");
            const second = first.replace("**gauge**", "**gauge head**");
            assertSaved("type inside the term's existing bold", bytes(second), await save(page));

            assert(await selectText(term, "after", true));
            await page.keyboard.insertText("then review");
            assert(await selectText(description, "original", true));
            await page.keyboard.insertText("approved");
            const third = second.replace("after link:", "then review link:").replace("original definition", "approved definition");
            assertSaved("edit the term and its same-line definition without restoring the old term", bytes(third), await save(page));

            await open(page, "styled-description-term-history", bytes(third), title);
            assert(await selectText(term, "Inspect", true));
            await page.keyboard.insertText("Check");
            const edited = third.replace("Inspect", "Check");
            assertSaved("save the final term edit with the authored link and spacing", bytes(edited), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the final term edit", bytes(third), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo the final term edit", bytes(edited), await save(page));

            await open(page, "reopen-styled-description-term", bytes(edited), title);
            assert.equal(await term.locator("strong").textContent(), "gauge head");
            assert.equal(await term.getByRole("link", {name: "service guide", exact: true}).getAttribute("href"), href);
            assert.equal(await terms.first().textContent(), "Compact alias");
            assert.equal(await description.locator("strong").textContent(), "all");
            assertSaved("reopen the edited term and its grouped definition byte for byte", bytes(edited), await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Compact alias\s+Check gauge head then review service guide\s+Keep all approved definition bytes\./);
                assert.match(printed, /Neighbor\s+Unchanged definition\.[\s\S]*Keep this note\./);
            }
            if (publishedPdf) {
                assert(pdfLinkReport(await publishedPdf(page)).urls.includes(href));
            }
        },
    }, {
        id: "edit-styled-horizontal-and-qanda-terms",
        async run(page) {
            const title = "Term layouts";
            const source = "[horizontal]\nAlternate term::\nBefore **target** after:: Keep *definition*.\n\n//-\n\n" +
                "[qanda]\nAlternate question::\nBefore **target** after?:: Keep *answer*.\n";
            const bytes = body => documentBytes(title, "", body, "crlf");
            const canvas = preview(page);
            await open(page, "styled-description-term-layouts", bytes(source), title);
            const horizontal = canvas.locator(".hdlist .hdlist1 span").filter({hasText: "Before target after"});
            const question = canvas.locator(".qlist li > p > em").filter({hasText: "Before target after?"});
            for (const [editor, text] of [[horizontal, " gauge"], [question, " reading"]]) {
                assert.equal(await editor.getAttribute("contenteditable"), "true");
                assert(await selectText(editor.locator("strong"), "target", false));
                await page.keyboard.insertText(text);
            }
            const edited = source.replace("**target** after::", "**target gauge** after::")
                .replace("**target** after?::", "**target reading** after?::");
            assertSaved("edit the two displayed layouts without converting their generated markup to source", bytes(edited), await save(page));
            await open(page, "reopen-styled-description-term-layouts", bytes(edited), title);
            assert.equal(await canvas.locator(".hdlist .hdlist1 strong").textContent(), "target gauge");
            assert.equal(await canvas.locator(".qlist li > p > em strong").textContent(), "target reading");
            assertSaved("reopen the two layouts with their original authoring", bytes(edited), await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Alternate term[\s\S]*Before target gauge after/);
                assert.match(printed, /Alternate question[\s\S]*Before target reading after\?[\s\S]*Keep answer\./);
            }
        },
    }];
}
