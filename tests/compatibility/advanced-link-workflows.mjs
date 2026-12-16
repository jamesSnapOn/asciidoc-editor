import assert from "node:assert/strict";

export function advancedLinkWorkflows({open, save, assertSaved, documentBytes, preview, selectText, publishedPdf, publishedPages, pdfLinkReport, testPng}) {
    return [
        { id: "clear-formatted-link-label-with-options", run: clearFormattedLink },
        { id: "edit-link-window-and-tooltip-from-the-canvas", run: editLinkBehavior },
        { id: "create-and-edit-a-document-cross-reference-from-the-link-form", run: documentReference },
        { id: "keep-selected-formatting-when-adding-a-link", run: keepSelectedFormatting },
        { id: "switch-between-generated-and-custom-reference-text", run: switchGeneratedReferenceText },
        { id: "choose-a-reference-style-for-one-link", run: chooseReferenceStyle },
        { id: "rename-inline-anchor-and-repair-incoming-links", run: renameInlineAnchor },
        { id: "delete-a-bookmark-and-move-its-links", run: deleteInlineAnchor },
        { id: "repair-bookmark-links-in-headings-and-structured-content", run: linksInStructuredContent },
        { id: "rename-a-shared-footnote-and-keep-its-references", run: renameSharedFootnote },
        { id: "delete-one-shared-footnote-and-its-marks", run: deleteSharedFootnote },
        { id: "delete-one-footnote-reference-or-anonymous-note", run: deleteOneFootnote },
        { id: "remove-indexing-while-keeping-visible-text", run: removeIndexing },
        { id: "type-directly-in-a-formatted-visible-index-term", run: typeInVisibleIndexTerm },
    ];

    async function chooseReferenceStyle(page) {
        const heading = "Numbered reference style";
        const attributes = ":sectnums:\n:xrefstyle: full\n";
        const body = "See xref:pump[xrefstyle=short,role=nav].  \n\nRead <<pump>> when needed.\n\n<<<\n\n[[pump]]\n== Check the pump\n\nKeep this note.\n";
        const bytes = text => documentBytes(heading, attributes, text, "crlf");
        const original = bytes(body);
        const titleOnly = body.replace("xrefstyle=short,role=nav", "xrefstyle=basic,role=nav");
        const inherited = body.replace("xrefstyle=short,role=nav", "role=nav");
        const canvas = preview(page);
        const native = canvas.locator("a.nav[href='#pump']");
        const generated = page.getByRole("checkbox", {name: "Use destination text", exact: true});
        const style = page.getByRole("combobox", {name: "Reference text style", exact: true});
        const apply = () => page.getByRole("button", {name: "Save link", exact: true}).click();
        await open(page, "reference-style", original, heading);
        assert.equal(await native.textContent(), "Section 1");
        await native.press("Alt+Enter");
        assert(await generated.isChecked());
        assert.equal(await style.inputValue(), "short");
        await style.selectOption("basic");
        await page.keyboard.press("Escape");
        assertSaved("cancel keeps the original style and role", original, await save(page));
        await native.press("Alt+Enter");
        await style.selectOption("basic");
        await apply();
        assert.equal(await native.textContent(), "Check the pump");
        assertSaved("change exactly the selected reference's style", bytes(titleOnly), await save(page));
        await native.press("Alt+Enter");
        await style.selectOption("");
        await apply();
        assert.match(await native.textContent(), /Section 1, .Check the pump./);
        assertSaved("restore the document style without removing the role", bytes(inherited), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo restoring the document style", bytes(titleOnly), await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await open(page, "reopen-reference-style", bytes(inherited), heading);
        await native.press("Alt+Enter");
        assert.equal(await style.inputValue(), "");
        await page.keyboard.press("Escape");

        const shorthand = canvas.locator("a[href='#pump']:not(.nav)");
        await shorthand.press("Alt+Enter");
        await style.selectOption("short");
        await apply();
        assert.equal(await shorthand.textContent(), "Section 1");
        const mixed = bytes(inherited.replace("<<pump>>", "xref:pump[xrefstyle=short]"));
        assertSaved("add a native per-link override to an imported short reference", mixed, await save(page));
        if (publishedPdf) {
            const {links} = pdfLinkReport(await publishedPdf(page));
            assert.deepEqual(links.filter(([, target]) => target === "pump"), [[0, "pump", 1], [0, "pump", 1]]);
        }
        if (publishedPages) {
            const [first] = await publishedPages(page);
            assert.match(first, /See Section 1, .Check the pump.[\s\S]*Read Section 1 when needed/);
        }
    }

    async function switchGeneratedReferenceText(page) {
        const heading = "Review equipment references";
        const raw = "Read xref:pump[the old checklist].  \n\nSee the work area.\n\n<<<\n\n[[pump]]\n== Check the pump\n\nKeep this note.\n";
        const bytes = text => documentBytes(heading, "", text, "crlf");
        const original = bytes(raw);
        const automatic = raw.replace("xref:pump[the old checklist]", "xref:pump[]");
        const canvas = preview(page);
        const generated = page.getByRole("checkbox", {name: "Use destination text", exact: true});
        const label = page.getByRole("textbox", {name: "Text", exact: true});
        const old = canvas.getByRole("link", {name: "the old checklist", exact: true});
        const current = canvas.getByRole("link", {name: "Check the pump", exact: true});
        const apply = () => page.getByRole("button", {name: "Save link", exact: true}).click();
        await open(page, "choose-automatic-reference-label", original, heading);
        await old.press("Alt+Enter");
        assert(!(await generated.isChecked()));
        await generated.check();
        assert(await label.isDisabled());
        await page.keyboard.press("Escape");
        assertSaved("cancel keeps the original label", original, await save(page));
        await old.press("Alt+Enter");
        await generated.check();
        await apply();
        await current.waitFor();
        assertSaved("use the rendered destination text and preserve exact CRLF", bytes(automatic), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("Undo restores the explicit text", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await open(page, "reopen-generated-reference-label", bytes(automatic), heading);
        await current.press("Alt+Enter");
        assert(await generated.isChecked());
        await apply();
        assertSaved("applying reopened automatic settings leaves the native form intact", bytes(automatic), await save(page));
        await current.press("Alt+Enter");
        await generated.uncheck();
        await label.fill("Pump procedure");
        await apply();
        const customized = automatic.replace("xref:pump[]", "xref:pump[Pump procedure]");
        await canvas.getByRole("link", {name: "Pump procedure", exact: true}).waitFor();
        assertSaved("restore a writer-authored label", bytes(customized), await save(page));

        assert(await selectText(canvas.getByText("See the work area.", {exact: true}), "the work area", true));
        await page.getByTitle("Insert a link", {exact: true}).click();
        await page.getByRole("combobox", {name: "Destination in this document", exact: true}).selectOption({label: "Check the pump"});
        await generated.check();
        await page.getByRole("button", {name: "Insert link", exact: true}).click();
        const both = bytes(customized.replace("the work area", "xref:pump[]"));
        assertSaved("create a generated reference through the same form", both, await save(page));
        await open(page, "reopen-custom-and-generated-reference-labels", both, heading);
        await current.waitFor();
        if (publishedPdf) {
            const {links} = pdfLinkReport(await publishedPdf(page));
            assert.deepEqual(links.filter(([, target]) => target === "pump"), [[0, "pump", 1], [0, "pump", 1]]);
        }
    }

    async function keepSelectedFormatting(page) {
        const heading = "References in service notes";
        const body = "Read the *valve guide* before starting.  \n\n[[check]]\n== Check the station\n\nKeep this note.\n";
        const bytes = text => documentBytes(heading, "", text, "crlf");
        const original = bytes(body);
        const canvas = preview(page);
        const start = async () => {
            const prose = canvas.getByText("Read the valve guide before starting.", {exact: true});
            await prose.evaluate(paragraph => {
                const document = paragraph.ownerDocument;
                paragraph.closest('[contenteditable="true"]').focus();
                const range = document.createRange();
                range.setStart(paragraph.firstChild, "Read ".length);
                range.setEndAfter(paragraph.querySelector("strong"));
                const selection = document.getSelection();
                selection.removeAllRanges();
                selection.addRange(range);
            });
            await page.getByTitle("Insert a link", {exact: true}).click();
        };
        await open(page, "keep-formatting-when-adding-links", original, heading);
        await start();
        await page.getByRole("textbox", {name: "Link to", exact: true}).fill("https://example.test/valve");
        await page.getByRole("button", {name: "Insert link", exact: true}).click();
        let link = canvas.getByRole("link", {name: "the valve guide", exact: true});
        assert.equal(await link.locator("strong").textContent(), "valve guide");
        assertSaved("insert a link around the selected bold phrase", bytes(body.replace(
            "the *valve guide*", "https://example.test/valve[the *valve guide*]",
        )), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo without losing the selected formatting", original, await save(page));

        await start();
        await page.getByRole("textbox", {name: "Link to", exact: true}).fill("https://example.test/valve");
        await page.getByText("Link behavior", {exact: true}).click();
        await page.getByRole("combobox", {name: "Open link in", exact: true}).selectOption("_blank");
        await page.getByRole("button", {name: "Insert link", exact: true}).click();
        assert.equal(await link.locator("strong").textContent(), "valve guide");
        assert.equal(await link.getAttribute("target"), "_blank");
        assertSaved("keep the selected style with native link options", bytes(body.replace(
            "the *valve guide*", "link:https://example.test/valve[the *valve guide*,window=_blank]",
        )), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the link and its window option", original, await save(page));

        await start();
        await page.getByRole("combobox", {name: "Destination in this document", exact: true}).selectOption({label: "Check the station"});
        await page.getByRole("button", {name: "Insert link", exact: true}).click();
        const expected = bytes(body.replace("the *valve guide*", "xref:check[the *valve guide*]"));
        assertSaved("insert a heading reference without flattening the label", expected, await save(page));
        await open(page, "reopen-formatted-link-label", expected, heading);
        link = canvas.getByRole("link", {name: "the valve guide", exact: true});
        assert.equal(await link.locator("strong").textContent(), "valve guide");
        assert.equal(await link.getAttribute("href"), "#check");
        if (publishedPdf) assert(pdfLinkReport(await publishedPdf(page)).links.some(([, id]) => id === "check"));
    }

    async function editLinkBehavior(page) {
        const heading = "Equipment reference links";
        const raw = 'Read link:https://example.test/guide[*Safety guide*^,role=nav, opts=custom].\n\nFollow the manuals.\n';
        const bytes = text => documentBytes(heading, "", text, "crlf");
        const original = bytes(raw);
        const revised = raw.replace('*Safety guide*^,role=nav, opts=custom',
            '*Safety guide*,role=nav, opts="custom,nofollow,noopener",window=read-later,title="Check, then close"');
        const canvas = preview(page);
        const anchor = canvas.getByRole("link", {name: "Safety guide", exact: true});
        const behavior = page.getByText("Link behavior", {exact: true});
        const window = page.getByRole("combobox", {name: "Open link in", exact: true});
        const tooltip = page.getByRole("textbox", {name: "Link tooltip", exact: true});
        const nofollow = page.getByRole("checkbox", {name: "Discourage search engines from following", exact: true});
        const noopener = page.getByRole("checkbox", {name: "Keep the linked window independent", exact: true});
        const edit = async () => {
            await anchor.press("Alt+Enter");
            await behavior.click();
        };
        const apply = () => page.getByRole("button", {name: "Save link", exact: true}).click();

        await open(page, "edit-link-behavior", original, heading);
        await edit();
        assert.equal(await window.inputValue(), "_blank");
        await tooltip.fill("Discard this tooltip");
        await page.keyboard.press("Escape");
        assertSaved("cancel the property change", original, await save(page));
        await edit();
        await window.selectOption("named");
        await page.getByRole("textbox", {name: "Window name", exact: true}).fill("read-later");
        await tooltip.fill("Check, then close");
        await nofollow.check();
        await noopener.check();
        await apply();
        assertSaved("change only the native window, tooltip and selected options", bytes(revised), await save(page));
        assert.equal(await anchor.getAttribute("target"), "read-later");
        assert.equal(await anchor.getAttribute("title"), "Check, then close");
        assert.deepEqual(new Set((await anchor.getAttribute("rel")).split(" ")), new Set(["nofollow", "noopener"]));
        assert.equal(await anchor.locator("strong").textContent(), "Safety guide");
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the whole link behavior edit", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await open(page, "reopen-link-behavior", bytes(revised), heading);
        await edit();
        assert.equal(await window.inputValue(), "named");
        assert.equal(await tooltip.inputValue(), "Check, then close");
        assert(await noopener.isChecked());
        await apply();
        assertSaved("save the reopened settings as an exact no-op", bytes(revised), await save(page));

        const prose = canvas.getByText("Follow the manuals.", {exact: true});
        assert(await selectText(prose, "the manuals", true));
        await page.getByTitle("Insert a link", {exact: true}).click();
        await page.getByRole("textbox", {name: "Link to", exact: true}).fill("https://example.test/manuals");
        await behavior.click();
        await window.selectOption("_blank");
        await tooltip.fill("Open the manuals");
        await nofollow.check();
        await page.getByRole("button", {name: "Insert link", exact: true}).click();
        const added = revised.replace("the manuals", 'link:https://example.test/manuals[the manuals,window=_blank,title=Open the manuals,opts=nofollow]');
        assertSaved("apply the same settings while creating a new link", bytes(added), await save(page));
        if (publishedPdf) assert.deepEqual(pdfLinkReport(await publishedPdf(page)).urls,
            ["https://example.test/guide", "https://example.test/manuals"]);
    }

    async function typeInVisibleIndexTerm(page) {
        const title = "Update an indexed term";
        const attributes = ":doctype: book\n:pdf-theme: default\n";
        const body = "== Inspect the assembly\n\nUse the ((calibrated *controller* check)) before recording the result.  \n\n[index]\n== Subject index\n";
        const bytes = text => documentBytes(title, attributes, text, "crlf");
        const original = bytes(body);
        const expected = bytes(body.replace("*controller*", "*module*"));
        const canvas = preview(page);
        const bold = canvas.locator("strong").filter({ hasText: /^controller$/ });
        await open(page, "edit-formatted-index-text-directly", original, title);
        assert(await selectText(bold, "controller", true));
        await page.keyboard.insertText("module");
        await canvas.locator("strong").filter({ hasText: /^module$/ }).waitFor();
        assertSaved("typing keeps both index and bold markup", expected, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the text edit without rewriting the index", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        await open(page, "reopen-typed-index-text", expected, title);
        assert(await selectText(canvas.locator("strong").filter({ hasText: /^module$/ }), "module", false));
        await page.keyboard.press("Alt+Enter");
        const form = page.getByRole("form", { name: "Edit inline element", exact: true });
        const indexLabel = form.getByLabel("Index term", { exact: true });
        assert.equal(await indexLabel.inputValue(), "calibrated module check");
        await page.keyboard.press("Escape");
        await form.waitFor({state: "hidden"});
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.match(text, /Use the calibrated module check before recording the result\./);
            assert.match(text.slice(text.lastIndexOf("Subject index")), /calibrated module check/);
        }
    }

    async function removeIndexing(page) {
        const title = "Retire index entries";
        const attributes = ":doctype: book\n:pdf-theme: default\n";
        const chapter = "== Inspect the assembly\n\n";
        const concealed = "Review the procedure.(((Discarded category, Old instructions)))  \n\n";
        const visible = "Use the ((calibrated *controller* check)) controls.  \n\n";
        const rest = "Check the settings.(((Retained category, Settings)))\n\n[index]\n== Subject index\n";
        const bytes = text => documentBytes(title, attributes, chapter + text + rest, "crlf");
        const original = bytes(concealed + visible);
        const withoutConcealed = concealed.replace("(((Discarded category, Old instructions)))", "");
        const withoutVisible = visible.replace("((calibrated *controller* check))", "calibrated *controller* check");
        const expected = bytes(withoutConcealed + withoutVisible);
        const canvas = preview(page);
        const form = page.getByRole("form", { name: "Edit inline element", exact: true });
        const hidden = canvas.locator('.paragraph').filter({ hasText: "Review the procedure." })
            .locator('[data-edit-inline-macro][aria-label="Concealed index entry"]');
        const visibleToken = canvas.locator('[data-edit-inline-macro][aria-label="Visible index term"]');
        await open(page, "remove-index-entries", original, title);
        await hidden.press("Alt+Enter");
        await form.getByLabel("Index term", { exact: true }).press("Escape");
        assertSaved("cancel editing a concealed entry", original, await save(page));
        await hidden.press("Alt+Enter");
        await form.getByRole("button", { name: "Remove from index", exact: true }).click();
        assertSaved("remove only the concealed term", bytes(withoutConcealed + visible), await save(page));
        await visibleToken.press("Alt+Enter");
        await form.getByRole("button", { name: "Remove from index", exact: true }).click();
        assertSaved("keep the original bold text of the visible term", expected, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo only the visible term removal", bytes(withoutConcealed + visible), await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        await open(page, "reopen-removed-index-entries", expected, title);
        await canvas.locator("strong").filter({ hasText: /^controller$/ }).waitFor();
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            const index = text.slice(text.lastIndexOf("Subject index"));
            assert.match(index, /Retained category[\s\S]*Settings/);
            assert.doesNotMatch(index, /Discarded category|calibrated controller check/);
        }
    }

    async function deleteOneFootnote(page) {
        const title = "Edit individual note marks";
        const intro = "Original meter.footnote:shared[Keep this shared note.]\n\n";
        const references = "First result.footnote:shared[] Second result.footnote:shared[]  \n\n";
        const anonymous = "Third result.footnote:[Same comment.] Fourth result.footnote:[Same comment.]  \n";
        const bytes = text => documentBytes(title, "", text, "crlf");
        const original = bytes(intro + references + anonymous);
        const removedReference = references.replace("Second result.footnote:shared[]", "Second result.");
        const removedAnonymous = anonymous.replace("Fourth result.footnote:[Same comment.]", "Fourth result.");
        const expected = bytes(intro + removedReference + removedAnonymous);
        const canvas = preview(page);
        const form = page.getByRole("form", { name: "Edit inline element", exact: true });
        await open(page, "remove-one-note-mark", original, title);
        const ref = canvas.locator('.paragraph').nth(1).locator('[data-edit-inline-macro]').last();
        await ref.press("Alt+Enter");
        await form.getByRole("button", { name: "Delete this footnote reference", exact: true }).click();
        await form.waitFor({ state: "hidden" });
        assertSaved("the selected duplicate reference is removed", bytes(intro + removedReference + anonymous), await save(page));
        const note = canvas.locator('.paragraph').nth(2).locator('[data-edit-inline-macro]').last();
        await note.press("Alt+Enter");
        await form.getByRole("button", { name: "Delete footnote", exact: true }).click();
        await form.waitFor({ state: "hidden" });
        assertSaved("the second of two identical anonymous footnotes is removed", expected, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo only deletion of the anonymous footnote", bytes(intro + removedReference + anonymous), await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        await open(page, "reopen-individual-note-edits", expected, title);
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.equal(text.match(/Same comment\./g)?.length, 1);
            assert.equal(text.match(/Keep this shared note\./g)?.length, 1);
        }
    }

    async function deleteSharedFootnote(page) {
        const title = "Retire a calibration note";
        const body = "Inspect the *meter*.footnote:reading[Keep the original settings.]  \n\n"
            + "Repeat the inspection.footnote:reading[]  \n\n"
            + "Check the serial.footnoteref:[reading]\n\n"
            + "Keep this instruction.footnote:retained[Keep this separate note.]\n\n"
            + "----\nExample only: footnote:reading[]\n----\n";
        const bytes = text => documentBytes(title, "", text, "crlf");
        const original = bytes(body);
        const expected = bytes(body.replace("footnote:reading[Keep the original settings.]", "")
            .replace("footnote:reading[]", "").replace("footnoteref:[reading]", ""));
        const canvas = preview(page);
        const firstNote = canvas.locator('.paragraph').first().locator('[data-edit-inline-macro][aria-label="Footnote"]');
        const form = page.getByRole("form", { name: "Edit inline element", exact: true });
        await open(page, "remove-shared-note", original, title);
        await firstNote.press("Alt+Enter");
        await form.getByLabel("Footnote text", { exact: true }).press("Escape");
        assertSaved("cancel the footnote form", original, await save(page));
        await firstNote.press("Alt+Enter");
        await form.getByRole("button", { name: "Delete footnote and references", exact: true }).click();
        await form.waitFor({ state: "hidden" });
        assertSaved("delete only the chosen note and its reference macros", expected, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the entire note removal in one step", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        await open(page, "reopen-removed-shared-note", expected, title);
        assert.equal(await canvas.locator("sup.footnote").count(), 1);
        assert.equal(await canvas.locator("sup.footnote").innerText(), "[1]");
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.match(text, /Inspect the meter\./);
            assert.match(text, /Keep this separate note\./);
            assert.doesNotMatch(text, /Keep the original settings\./);
        }
    }

    async function deleteInlineAnchor(page) {
        const title = "Retire a pressure bookmark";
        const entry = "Read <<pressure,*the reading*>> during calibration.  \n\n";
        const anchor = "Open [[pressure,Station slot]]the pressure gauge.  \n\n";
        const after = "<<<\n\n[#inspection]\n== Inspection\n\nKeep this inspection step.\n";
        const bytes = text => documentBytes(title, "", text, "crlf");
        const original = bytes(entry + anchor + after);
        const expected = bytes(entry.replace("<<pressure,", "<<inspection,")
            + anchor.replace("[[pressure,Station slot]]", "") + after);
        const canvas = preview(page);
        const token = canvas.locator('[data-edit-inline-macro][aria-label="Anchor"]');
        const edit = page.getByRole("form", { name: "Edit inline element", exact: true });
        const repair = page.getByRole("form", { name: "Delete anchor", exact: true });
        const act = async () => {
            await token.press("Alt+Enter");
            await edit.getByRole("button", { name: "Delete anchor", exact: true }).click();
        };
        await open(page, "delete-referenced-bookmark", original, title);
        await act();
        const destination = repair.getByLabel("New link destination", { exact: true });
        await destination.selectOption("inspection");
        await destination.press("Escape");
        assertSaved("cancel the anchor removal", original, await save(page));
        await act();
        await destination.selectOption("inspection");
        await repair.getByRole("button", { name: "Delete anchor and move links", exact: true }).click();
        await repair.waitFor({ state: "hidden" });
        assertSaved("one edit removes the anchor and retargets the formatted reference", expected, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the anchor removal and incoming links", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        await open(page, "reopen-bookmark-removal", expected, title);
        assert.equal(await canvas.getByRole("link", { name: "the reading", exact: true }).getAttribute("href"), "#inspection");
        assert.equal(await token.count(), 0);
        if (publishedPdf) {
            const links = pdfLinkReport(await publishedPdf(page)).links;
            assert.deepEqual(links.filter(([, name]) => name === "inspection"), [[0, "inspection", 1]]);
            assert(!links.some(([, name]) => name === "pressure"));
        }

        const unlinked = anchor.replace("[[pressure,Station slot]]", "anchor:pressure[Station slot]");
        await open(page, "delete-unreferenced-bookmark", bytes(unlinked + after), title);
        await act();
        await edit.waitFor({ state: "hidden" });
        assertSaved("remove an unreferenced anchor macro directly", bytes(anchor.replace("[[pressure,Station slot]]", "") + after), await save(page));
    }

    async function renameSharedFootnote(page) {
        const title = "Notes for calibration";
        const body = "Inspect the meter.footnote:gauge-note[*Keep the gauge calibrated.*]\n\n"
            + "Repeat the inspection.footnote:gauge-note[]\n\n"
            + "Check the serial.footnoteref:[gauge-note]\n\n"
            + "Review the recorded value.footnote:gauge-note[This note body is ignored.]\n\n"
            + "----\nExample only: footnote:gauge-note[]\n----\n";
        const bytes = text => documentBytes(title, "", text, "crlf");
        const edited = bytes(body.replaceAll("gauge-note", "calibration-note")
            .replace("Example only: footnote:calibration-note", "Example only: footnote:gauge-note"));
        const canvas = preview(page);
        const token = canvas.locator('.paragraph').first().locator('[data-edit-inline-macro][aria-label="Footnote"]');
        const form = page.getByRole("form", {name: "Edit inline element", exact: true});
        const id = form.getByLabel("Footnote ID for reuse (optional)", {exact: true});
        const apply = form.getByRole("button", {name: "Apply inline changes", exact: true});
        await open(page, "rename-shared-footnote", bytes(body), title);
        const targets = () => canvas.locator("#content .paragraph :is(sup.footnote, sup.footnoteref) a")
            .evaluateAll(anchors => anchors.map(anchor => anchor.getAttribute("href")));
        const baseline = await targets();
        assert.equal(baseline.length, 4);
        assert.equal(new Set(baseline).size, 1);
        await canvas.locator('.paragraph').nth(2)
            .locator('[data-edit-inline-macro][aria-label="Reference to a footnote"]').press("Alt+Enter");
        const existing = form.getByLabel("Existing target", {exact: true});
        assert.equal(await existing.inputValue(), "gauge-note");
        await existing.press("Escape");
        assertSaved("cancel editing the legacy reference", bytes(body), await save(page));
        await token.press("Alt+Enter");
        assert.equal(await id.inputValue(), "gauge-note");
        await id.fill("discarded-name");
        await id.press("Escape");
        assertSaved("cancel changing the footnote identity", bytes(body), await save(page));

        await token.press("Alt+Enter");
        await id.fill("calibration-note");
        await apply.click();
        await form.waitFor({state: "hidden"});
        assert.equal((await targets()).length, 4);
        assertSaved("rename the shared footnote and all native references", edited, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the footnote rename as one edit", bytes(body), await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await open(page, "reopen-renamed-shared-footnote", edited, title);
        assert.equal(new Set(await targets()).size, 1);
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.equal(text.match(/Keep the gauge calibrated\./g)?.length, 1);
            assert.doesNotMatch(text, /This note body is ignored/);
        }
        await token.press("Alt+Enter");
        await id.fill("");
        await apply.click();
        assert.match(await form.getByRole("alert").innerText(), /reuse|reference/i);
        await id.press("Escape");
        assertSaved("keep the identity of a note that still has references", edited, await save(page));
    }

    async function linksInStructuredContent(page) {
        const title = "Cross-references in rich content";
        const asset = `image:data:image/png;base64,${testPng}[Dial,12,12]`;
        const body = `Read xref:station-target[_the note_] next to ${asset}.\n\n`
            + "== Heading with <<station-target,station details>>\n\n"
            + "See <<station-target,**list term destination**>>:: Definition.\n\n"
            + '[cols="1,1"]\n|===\n|Station |xref:station-target[_table cell destination_]\n|===\n\n'
            + "<<<\n\nCheck [[station-target,Station]]the gauge.  \n\nKeep this note.\n";
        const bytes = text => documentBytes(title, "", text, "crlf");
        const updated = bytes(body.replaceAll("station-target", "inspection-target"));
        await open(page, "links-in-structured-content", bytes(body), title);
        const canvas = preview(page);
        await canvas.locator('[data-edit-inline-macro][aria-label="Anchor"]').press("Alt+Enter");
        const form = page.getByRole("form", {name: "Edit inline element", exact: true});
        await form.getByLabel("Anchor ID", {exact: true}).fill("inspection-target");
        await form.getByRole("button", {name: "Apply inline changes", exact: true}).click();
        try {
            await form.waitFor({state: "hidden", timeout: 3500});
        } catch (error) {
            const alerts = await form.getByRole("alert").allTextContents();
            if (alerts.length) throw new Error(alerts.join("\n"), {cause: error});
            throw error;
        }
        assert.equal(await canvas.locator('a[href="#inspection-target"]').count(), 4);
        assertSaved("repair links alongside an image, inside a heading or term, and in a table cell", updated, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo every reference change as one operation", bytes(body), await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await open(page, "reopen-repaired-links-in-structured-content", updated, title);
        assert.equal(await canvas.locator('a[href="#inspection-target"]').count(), 4);
        if (publishedPdf) {
            const report = pdfLinkReport(await publishedPdf(page));
            const references = report.links.filter(([, name]) => name === "inspection-target");
            assert(references.length >= 3 && references.every(([, , destination]) => destination === 1));
        }
    }

    async function renameInlineAnchor(page) {
        const title = "References to a reading";
        const body = "See <<pressure>> or xref:pressure[_the reading_].\n\n<<<\n\n"
            + "Check [[pressure,Station slot]]the gauge, then see <<pressure,*this reading*>>.  \n\nKeep this note.\n";
        const bytes = text => documentBytes(title, "", text, "crlf");
        const original = bytes(body);
        const revised = bytes(body.replaceAll("pressure", "final-reading"));
        const canvas = preview(page);
        const token = canvas.locator('[data-edit-inline-macro][aria-label="Anchor"]');
        const form = page.getByRole("form", {name: "Edit inline element", exact: true});
        const anchor = form.getByLabel("Anchor ID", {exact: true});
        const apply = form.getByRole("button", {name: "Apply inline changes", exact: true});
        await open(page, "rename-inline-anchor", original, title);
        await token.press("Alt+Enter");
        assert.equal(await anchor.inputValue(), "pressure");
        await anchor.fill("discarded-name");
        await anchor.press("Escape");
        assertSaved("cancel the anchor edit", original, await save(page));
        await token.press("Alt+Enter");
        await anchor.fill("final-reading");
        await apply.click();
        await form.waitFor({state: "hidden"});
        const links = canvas.locator('a[href="#final-reading"]');
        assert.equal(await links.count(), 3);
        await canvas.getByRole("link", {name: "Station slot", exact: true}).waitFor();
        assertSaved("rename the anchor and preserve every authored link label", revised, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the rename and references together", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        assertSaved("redo the complete anchor rename", revised, await save(page));
        await open(page, "reopen-renamed-inline-anchor", revised, title);
        assert.equal(await links.count(), 3);
        if (publishedPdf) {
            const report = pdfLinkReport(await publishedPdf(page));
            const references = report.links.filter(([, name]) => name === "final-reading");
            assert(references.length >= 2 && references.every(([, , destination]) => destination === 1));
        }

        const guarded = bytes(body.replace("See ", 'Read +++<a href="#pressure">this raw link</a>+++ and see '));
        await open(page, "guard-an-unmapped-anchor-reference", guarded, title);
        await token.press("Alt+Enter");
        await anchor.fill("final-reading");
        await apply.click();
        assert.match(await form.getByRole("alert").innerText(), /reference|link/i);
        await anchor.press("Escape");
        assertSaved("guard the anchor when an incoming link cannot be repaired", guarded, await save(page));

        const macroBody = body.replace("[[pressure,Station slot]]", "anchor:pressure[Station slot]");
        await open(page, "rename-the-inline-anchor-macro", bytes(macroBody), title);
        await token.press("Alt+Enter");
        assert.equal(await anchor.inputValue(), "pressure");
        await anchor.fill("final-reading");
        await apply.click();
        await form.waitFor({state: "hidden"});
        assertSaved("retain the macro spelling and shared label", bytes(macroBody.replaceAll("pressure", "final-reading")), await save(page));
        assert.equal(await links.count(), 3);
    }

    async function documentReference(page) {
        const title = "Equipment links";
        const label = "the instrument guide";
        const body = `Read ${label} before working.\n\nKeep this note.  \n`;
        const bytes = text => documentBytes(title, "", text, "crlf");
        const initial = bytes(body);
        const first = "guides/inspection.adoc#the-check";
        const revised = "guides/inspection#printed-step";
        const canvas = preview(page);
        const form = page.locator("form.link-panel");
        const field = form.getByLabel("Link to", {exact: true});
        const select = async () => {
            assert(await selectText(canvas.getByText(`Read ${label} before working.`, {exact: true}), label, true));
            await page.getByTitle("Insert a link", {exact: true}).click();
            await form.getByLabel("Cross-reference to another AsciiDoc document", {exact: true}).check({timeout: 3500});
        };
        await open(page, "author-document-reference", initial, title);
        await select();
        await field.fill(first);
        await field.press("Escape");
        assertSaved("cancel the new reference", initial, await save(page));

        await select();
        await field.fill(first);
        await form.getByRole("button", {name: "Insert link", exact: true}).click();
        const link = canvas.getByRole("link", {name: label, exact: true});
        await link.waitFor();
        assert.equal(await link.getAttribute("href"), "guides/inspection.html#the-check");
        const inserted = bytes(body.replace(label, `xref:${first}[${label}]`));
        assertSaved("insert a native cross-document target with the shared form", inserted, await save(page));

        await link.hover();
        await canvas.getByRole("button", {name: "Edit link", exact: true}).click();
        assert.equal(await field.inputValue(), first);
        assert.equal(await form.getByLabel("Text", {exact: true}).inputValue(), label);
        await field.fill(revised);
        await form.getByRole("button", {name: "Save link", exact: true}).click();
        const updated = bytes(body.replace(label, `xref:${revised}[${label}]`));
        assertSaved("change only the referenced destination", updated, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the destination edit", inserted, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await open(page, "reopen-document-reference", updated, title);
        assert.equal(await link.getAttribute("href"), "guides/inspection.html#printed-step");
        assert.equal(await page.locator("textarea.source").isVisible(), false);
        if (publishedPdf) assert.deepEqual(pdfLinkReport(await publishedPdf(page)).urls, ["guides/inspection.pdf#printed-step"]);
    }

    async function clearFormattedLink(page) {
        const heading = "Formatted links with options";
        const options = ',role=reference, window=_blank, title="Service handbook"';
        const body = `Read link:guide.html[_inside_ *deep*${options}] and link:guide.html[spare label, role=related].\n\nRead https://example.invalid/guide["*first*, _second_", role=nav, options=nofollow].\n`;
        const original = documentBytes(heading, "", body, "crlf");
        await open(page, "formatted-link-with-options", original, heading);
        const canvas = preview(page);
        const link = canvas.getByRole("link", { name: "inside deep", exact: true });
        const clear = async () => {
            const command = page.getByRole("button", { name: "Clear formatting", exact: true });
            if (!(await command.isVisible())) await page.getByTitle("More text styles", { exact: true }).click();
            await command.click();
        };

        assert(await selectText(link, "insi", true), "a link label with options should be editable");
        await clear();
        const clearedBody = body.replace("_inside_", "insi__de__");
        const cleared = documentBytes(heading, "", clearedBody, "crlf");
        assertSaved("clear-part-of-labelled-link", cleared, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo-clear-labelled-link", original, await save(page));

        await open(page, "reopen-formatted-link-with-options", cleared, heading);
        assert.equal(await link.getAttribute("href"), "guide.html");
        assert.equal(await link.getAttribute("class"), "reference");
        assert.equal(await link.getAttribute("target"), "_blank");
        assert.equal(await link.getAttribute("title"), "Service handbook");
        assert.equal(await link.locator("em").textContent(), "de");
        assert.equal(await link.locator("strong").textContent(), "deep");
        assert(await selectText(link, "insi", true));
        await page.keyboard.insertText("outsi");
        const editedBody = clearedBody.replace("insi__de__", "outsi__de__");
        assertSaved("edit-label-with-options-after-reopen", documentBytes(heading, "", editedBody, "crlf"), await save(page));

        const edited = canvas.getByRole("link", { name: "outside deep", exact: true });
        assert(await selectText(edited, "outsi", false));
        await page.keyboard.insertText(", ]");
        const withPunctuation = editedBody.replace(`outsi__de__ *deep*${options}`, `"outsi, &#93;__de__ *deep*"${options}`);
        const punctuation = documentBytes(heading, "", withPunctuation, "crlf");
        assertSaved("punctuation-stays-in-link-label", punctuation, await save(page));
        await open(page, "reopen-label-with-typed-punctuation", punctuation, heading);
        const punctuatedLink = canvas.getByRole("link", { name: "outsi, ]de deep", exact: true });
        assert.equal(await punctuatedLink.getAttribute("title"), "Service handbook");
        assert(await selectText(punctuatedLink, "outsi", false));

        const quoted = canvas.getByRole("link", { name: "first, second", exact: true });
        assert(await selectText(quoted, "first", true));
        await clear();
        const quotedBody = withPunctuation.replace('"*first*, _second_"', '"first, _second_"');
        const quotedEdit = documentBytes(heading, "", quotedBody, "crlf");
        assertSaved("clear-quoted-label-with-options", quotedEdit, await save(page));
        await open(page, "reopen-quoted-label-with-options", quotedEdit, heading);
        assert.equal(await quoted.getAttribute("href"), "https://example.invalid/guide");
        assert.equal(await quoted.locator("em").textContent(), "second");
        assert.equal(await quoted.locator("strong").count(), 0);
        await canvas.getByRole("link", { name: "spare label", exact: true }).waitFor();
    }
}
