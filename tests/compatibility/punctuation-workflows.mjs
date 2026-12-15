import assert from "node:assert/strict";

export function punctuationWorkflows({open, preview, save, assertSaved, documentBytes, selectText, publishedPages}) {
    return [{
        id: "edit-next-to-multi-character-entities",
        async run(page) {
            const title = "Type specimen";
            const bytes = word => documentBytes(title, "",
                `Use &fjlig; for the ${word} sample. Check a&NotEqualTilde;b and 12&ThickSpace;mm.  \n\nRetain this note.\n`, "crlf");
            const line = preview(page).locator(".paragraph p").first();
            const check = async word => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assert.equal(await line.textContent(), `Use fj for the ${word} sample. Check a\u2242\u0338b and 12\u205f\u200amm.`);
                assert.equal(await line.locator('[data-edit-inline-source="&fjlig;"]').textContent(), "fj");
                assert.equal(await line.locator('[data-edit-inline-source="&NotEqualTilde;"]').textContent(), "\u2242\u0338");
                assert.equal(await line.locator('[data-edit-inline-source="&ThickSpace;"]').textContent(), "\u205f\u200a");
            };
            await open(page, "multi-character-entities", bytes("first"), title);
            await check("first");
            assert(await selectText(line, "first", true));
            await page.keyboard.insertText("second");
            const saved = await save(page);
            assertSaved("leave all three pairs of characters intact", bytes("second"), saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo without losing a character", bytes("first"), await save(page));
            await open(page, "reopen-multi-character-entities", saved, title);
            await check("second");
        },
    }, {
        id: "edit-words-among-named-character-references",
        async run(page) {
            const title = "Artwork legend";
            const body = "Mark &copy; 2026 on the **left &mdash; label** at 45&deg; using 12&nbsp;mm type.  \n\n"
                + "Read &ldquo;align&rdquo; and verify &plusmn;2&thinsp;mm.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const canvas = preview(page);
            const paragraphs = canvas.locator(".paragraph p");
            await open(page, "named-character-references", bytes(body), title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            assert.deepEqual(await paragraphs.allTextContents(), [
                "Mark © 2026 on the left — label at 45° using 12\u00a0mm type.",
                "Read “align” and verify ±2\u2009mm.",
            ]);
            assert(await selectText(paragraphs.first().locator("strong"), "left", true));
            await page.keyboard.insertText("right");
            const revised = body.replace("left", "right");
            const saved = await save(page);
            assertSaved("keep the exact entity names inside and outside the mark", bytes(revised), saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo without changing named typography", bytes(body), await save(page));
            await open(page, "reopen-named-character-references", saved, title);
            assert(await selectText(paragraphs.last(), "align", true));
            await page.keyboard.insertText("adjust");
            const authored = revised.replace("align", "adjust");
            assertSaved("edit between the authored quotes", bytes(authored), await save(page));
            if (publishedPages) {
                const panel = page.getByRole("region", {name: "PDF preview", exact: true});
                const repair = panel.getByRole("button", {name: "Use print-compatible characters", exact: true});
                const offer = async () => {
                    await page.getByRole("button", {name: "PDF preview", exact: true}).click();
                    await repair.waitFor({timeout: 90000});
                    assert.match(await panel.getByRole("alert").textContent(), /7 characters/);
                };
                const portable = authored.replace("&copy;", "&#169;")
                    .replace("&mdash;", "&#8212;").replace("&deg;", "&#176;")
                    .replace("&ldquo;", "&#8220;").replace("&rdquo;", "&#8221;")
                    .replace("&plusmn;", "&#177;").replace("&thinsp;", "&#8201;");
                const visible = await paragraphs.allTextContents();
                await offer();
                await panel.getByRole("button", {name: "Cancel", exact: true}).click();
                assertSaved("cancel without rewriting a single character", bytes(authored), await save(page));
                await offer();
                await repair.click();
                await panel.locator('iframe[title="Rendered PDF"]').waitFor({timeout: 90000});
                await panel.getByRole("button", {name: "Back to editor", exact: true}).click();
                assert.deepEqual(await paragraphs.allTextContents(), visible);
                assertSaved("update only unsupported references with one action", bytes(portable), await save(page));
                await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
                assertSaved("undo exactly the seven conversions", bytes(authored), await save(page));
                await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
                const repaired = await save(page);
                assertSaved("redo the conversion", bytes(portable), repaired);
                await open(page, "reopen-printable-characters", repaired, title);
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assert.deepEqual(await paragraphs.allTextContents(), visible);
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /© 2026[\s\S]*right — label[\s\S]*45°[\s\S]*“adjust”[\s\S]*±2/);
            }
        },
    }, {
        id: "edit-the-active-guarded-attribute-before-a-paragraph",
        async run(page) {
            const title = "Inspection duty variants";
            const header = ":duty: Standard duty\n";
            const body = "Keep {duty} in the introduction.  \n\n"
                + "ifdef::training[]\n:duty: Training duty\nendif::training[]\n"
                + "ifndef::training[]\n:duty: Routine duty\nendif::training[]\n"
                + "Inspect the {duty} instructions.  \n\nKeep this note.  \n";
            const bytes = text => documentBytes(title, header, text, "crlf");
            const original = bytes(body);
            const trainingOnly = body.replace(":duty: Training duty", ":duty: Guided duty");
            const both = trainingOnly.replace(":duty: Routine duty", ":duty: Field duty");
            const canvas = preview(page);
            const variant = page.getByRole("form", {name: "Preview variant", exact: true});
            const form = page.getByRole("form", {name: "Attributes before paragraph", exact: true});
            const authored = form.getByLabel("Authored attribute", {exact: true});
            const value = form.getByLabel("Value", {exact: true});
            const setVariant = async (enabled, visible) => {
                await page.getByRole("button", {name: "Preview variant…", exact: true}).click();
                if (enabled) {
                    await variant.getByLabel("training preview setting").selectOption("set");
                    await variant.getByRole("button", {name: "Apply preview settings", exact: true}).click();
                } else {
                    await variant.getByRole("button", {name: "Use document values", exact: true}).click();
                }
                await canvas.getByText(`Inspect the ${visible} instructions.`, {exact: true}).waitFor();
            };
            const begin = async current => {
                await canvas.getByText(`Inspect the ${current} instructions.`, {exact: true}).click();
                await page.getByRole("button", {name: "Attributes before paragraph…", exact: true}).click();
                await form.waitFor();
                assert.equal(await authored.getByRole("option", {name: "duty", exact: true}).count(), 1);
                await authored.selectOption({label: "duty"});
                assert.equal(await value.inputValue(), current);
            };
            const apply = async next => {
                await value.fill(next);
                await form.getByRole("button", {name: "Apply attribute", exact: true}).click();
                await canvas.getByText(`Inspect the ${next} instructions.`, {exact: true}).waitFor();
                await form.getByRole("button", {name: "Close", exact: true}).click();
            };
            const checkPrinted = async visible => {
                if (publishedPages) {
                    const printed = (await publishedPages(page)).join("\n");
                    assert.match(printed, /Keep Standard duty in the introduction\./);
                    assert(printed.includes(`Inspect the ${visible} instructions.`));
                    assert.match(printed, /Keep this note\./);
                }
            };

            await open(page, "edit-active-guarded-attribute", original, title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await setVariant(true, "Training duty");
            await begin("Training duty");
            await value.fill("Discard this change");
            await value.press("Escape");
            assertSaved("cancel editing the active guarded declaration", original, await save(page));
            await begin("Training duty");
            await apply("Guided duty");
            assertSaved("change only the physical attribute in the active training guard", bytes(trainingOnly), await save(page));
            await checkPrinted("Guided duty");
            await setVariant(false, "Routine duty");
            await begin("Routine duty");
            await apply("Field duty");
            assertSaved("edit the other guarded declaration without touching the first", bytes(both), await save(page));
            await checkPrinted("Field duty");
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the default branch value", bytes(trainingOnly), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the training branch value", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-guarded-attribute-edits", bytes(both), title);
            await canvas.getByText("Inspect the Field duty instructions.", {exact: true}).waitFor();
            await setVariant(true, "Guided duty");
            await begin("Guided duty");
            await value.press("Escape");
            assertSaved("reopen the selected branch without changing guard markers or line endings", bytes(both), await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "edit-an-imported-attribute-before-a-paragraph",
        async run(page) {
            const title = "Independent inspection values";
            const header = ":tier: first\n:profile: local\n";
            const body = "Use {tier}.\n\n:tier: {profile}\n:unit: mm\n.Parameters\nInspect {tier} in {unit}.  \n\nRetain this note.\n";
            const bytes = text => documentBytes(title, header, text, "crlf");
            const canvas = preview(page);
            const form = page.getByRole("form", {name: "Attributes before paragraph", exact: true});
            const openForm = async caption => {
                await canvas.getByText(caption, {exact: true}).click();
                await page.getByRole("button", {name: "Attributes before paragraph…", exact: true}).click();
                await form.getByLabel("Authored attribute", {exact: true}).selectOption({label: "tier"});
            };
            const apply = () => form.getByRole("button", {name: "Apply attribute", exact: true}).click();
            await open(page, "edit-imported-local-attribute", bytes(body), title);
            await openForm("Inspect local in mm.");
            assert.equal(await form.getByLabel("Value", {exact: true}).inputValue(), "{profile}");
            await apply();
            assertSaved("preserve the inherited value until a writer changes it", bytes(body), await save(page));
            await form.getByLabel("Value", {exact: true}).fill("12");
            await apply();
            await canvas.getByText("Inspect 12 in mm.", {exact: true}).waitFor();
            await canvas.getByText("Use first.", {exact: true}).waitFor();
            const updated = body.replace(":tier: {profile}", ":tier: 12");
            assertSaved("change only the local value and preserve the block title", bytes(updated), await save(page));
            await form.getByRole("button", {name: "Close", exact: true}).click();
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the attribute change", bytes(body), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-local-attribute", bytes(updated), title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await openForm("Inspect 12 in mm.");
            assert.equal(await form.getByLabel("Value", {exact: true}).inputValue(), "12");
            await form.getByRole("button", {name: "Close", exact: true}).click();
            if (publishedPages) {
                const out = (await publishedPages(page)).join("\n");
                assert.match(out, /Use first\.[\s\S]*Parameters[\s\S]*Inspect 12 in mm\.[\s\S]*Retain this note\./);
            }
        },
    }, {
        id: "reset-a-sequence-at-an-editable-paragraph",
        async run(page) {
            const title = "Independent inspection sequences";
            const body = "Read lots {counter:lot:4} and {counter:lot}.\n\n== Second instrument\n\nCheck lot {counter:lot}.  \n\nRead the remaining lot {counter:lot}.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const revised = body.replace("Check lot", ":!lot:\nCheck lot");
            const canvas = preview(page);
            const openForm = async caption => {
                await canvas.getByText(caption, {exact: true}).click();
                await page.getByRole("button", {name: "Attributes before paragraph…", exact: true}).click({timeout: 3500});
                const form = page.getByRole("form", {name: "Attributes before paragraph", exact: true});
                await form.waitFor();
                return form;
            };
            await open(page, "reset-inspection-sequence", bytes(body), title);
            let form = await openForm("Check lot 6.");
            await form.getByLabel("Name", {exact: true}).fill("lot");
            await form.getByLabel("Action", {exact: true}).selectOption("unset");
            await form.getByLabel("Action", {exact: true}).press("Escape");
            assertSaved("cancel the scoped reset", bytes(body), await save(page));

            form = await openForm("Check lot 6.");
            await form.getByLabel("Name", {exact: true}).fill("lot");
            await form.getByLabel("Action", {exact: true}).selectOption("unset");
            await form.getByRole("button", {name: "Apply attribute", exact: true}).click();
            await canvas.getByText("Read lots 4 and 5.", {exact: true}).waitFor();
            await canvas.getByText("Check lot 1.", {exact: true}).waitFor();
            await canvas.getByText("Read the remaining lot 2.", {exact: true}).waitFor();
            assertSaved("reset only the sequence after the selected paragraph", bytes(revised), await save(page));
            await form.getByRole("button", {name: "Close", exact: true}).click();
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Read lots 4 and 5\.[\s\S]*Check lot 1\.[\s\S]*Read the remaining lot 2\./);
            }
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the reset", bytes(body), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-reset-sequence", bytes(revised), title);
            form = await openForm("Check lot 1.");
            await form.getByLabel("Authored attribute", {exact: true}).selectOption({label: "lot"});
            await form.getByLabel("Action", {exact: true}).selectOption("remove");
            await form.getByRole("button", {name: "Apply attribute", exact: true}).click();
            await canvas.getByText("Check lot 6.", {exact: true}).waitFor();
            assertSaved("remove the local reset without rewriting any counter", bytes(body), await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "author-and-edit-a-sequence-counter",
        async run(page) {
            const title = "Numbered inspection steps";
            const body = "Read *lot* {counter:lot:4}, then review lot {counter:lot}.  \n\nRecord sample.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            await open(page, "inspection-sequence", bytes(body), title);
            const canvas = preview(page);
            const paragraph = canvas.locator(".paragraph p").filter({hasText: "then review lot"});
            assert.equal((await paragraph.textContent()).trim(), "Read lot 4, then review lot 5.");
            const counters = paragraph.locator('[aria-label="Sequence counter"]');
            const first = counters.first();
            await first.hover({timeout: 3500});
            await canvas.getByRole("button", {name: "Edit inline element", exact: true}).click();
            const edit = page.getByRole("form", {name: "Edit inline element", exact: true});
            await edit.waitFor();
            await edit.getByLabel("Sequence name", {exact: true}).evaluate(element => {
                if (element.value !== "lot") throw new Error("Wrong sequence selected");
            });
            const seed = edit.getByLabel("Starting value (optional)", {exact: true});
            assert.equal(await seed.inputValue(), "4");
            await seed.fill("8");
            await seed.press("Escape");
            assertSaved("cancel the starting value change", bytes(body), await save(page));

            await first.press("Alt+Enter");
            await seed.fill("8");
            await edit.getByRole("button", {name: "Apply inline changes", exact: true}).click();
            await canvas.getByText("Read lot 8, then review lot 9.", {exact: true}).waitFor();
            const later = body.replace("lot:4", "lot:8");
            assertSaved("change only the authored starting value", bytes(later), await save(page));

            const end = canvas.getByText("Record sample.", {exact: true});
            assert(await selectText(end, "sample", true));
            await page.getByRole("button", {name: "Insert inline element…", exact: true}).click();
            const insert = page.getByRole("form", {name: "Insert inline element", exact: true});
            await insert.getByLabel("Element type", {exact: true}).selectOption({label: "Sequence counter"});
            await insert.getByLabel("Sequence name", {exact: true}).fill("lot");
            await insert.getByRole("button", {name: "Insert", exact: true}).click();
            await canvas.getByText("Record 10.", {exact: true}).waitFor();
            const added = later.replace("Record sample.", "Record {counter:lot}.");
            assertSaved("create a new counter occurrence with the visual insert form", bytes(added), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the counter insertion", bytes(later), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-inspection-sequence", bytes(added), title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            assertSaved("reopen the edited counter occurrences byte for byte", bytes(added), await save(page));
            if (publishedPages) {
                const out = (await publishedPages(page)).join("\n");
                assert.match(out, /Read lot 8, then review lot 9\./);
                assert.match(out, /Record 10\./);
            }
        },
    }, {
        id: "advance-a-sequence-without-printing-a-number",
        async run(page) {
            const title = "Numbered inspection steps";
            const label = "Advance sequence without displaying a value";
            const body = "Begin {counter2:lot:3}the test.  \n\nRead lot {counter:lot}.\n\nSkip the closing test.\n\nCheck lot {counter:lot}.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const canvas = preview(page);
            await open(page, "silent-sequence", bytes(body), title);
            const paragraph = canvas.getByText("Begin the test.", {exact: true});
            const hidden = paragraph.locator(`[aria-label="${label}"]`);
            assert.equal(await paragraph.getAttribute("contenteditable"), "true");
            assert.equal(await hidden.textContent(), "");
            await hidden.press("Alt+Enter");
            const form = page.getByRole("form", {name: "Edit inline element", exact: true});
            await form.getByLabel("Starting value (optional)", {exact: true}).fill("5");
            await form.getByRole("button", {name: "Apply inline changes", exact: true}).click();
            const after = body.replace("lot:3", "lot:5");
            await canvas.getByText("Read lot 6.", {exact: true}).waitFor();
            assertSaved("edit a silent counter and preserve the adjoining paragraph", bytes(after), await save(page));

            const closing = canvas.getByText("Skip the closing test.", {exact: true});
            assert(await selectText(closing, "the closing test", true));
            await page.getByRole("button", {name: "Insert inline element…", exact: true}).click();
            const insert = page.getByRole("form", {name: "Insert inline element", exact: true});
            await insert.getByLabel("Element type", {exact: true}).selectOption({label});
            await insert.getByLabel("Sequence name", {exact: true}).fill("lot");
            await insert.getByRole("button", {name: "Insert", exact: true}).click();
            const revised = after.replace("Skip the", "Skip {counter2:lot}the");
            await canvas.getByText("Check lot 8.", {exact: true}).waitFor();
            assert.equal(await closing.textContent(), "Skip the closing test.");
            assertSaved("advance an existing sequence without replacing the selection", bytes(revised), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the invisible advance in one step", bytes(after), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-silent-sequence", bytes(revised), title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            assertSaved("reopen the two silent advances without expanding them", bytes(revised), await save(page));
            if (publishedPages) {
                const out = (await publishedPages(page)).join("\n");
                assert.match(out, /Begin the test\.[\s\S]*Read lot 6\.[\s\S]*Skip the closing test\.[\s\S]*Check lot 8\./);
            }
        },
    }, {
        id: "read-the-current-sequence-value-between-advances",
        async run(page) {
            const title = "Counter source order";
            const attributes = ":attribute-missing: drop-line\n";
            const original = "Read {counter2:lot:3}lot {lot} then lot {counter:lot}.  \n\n" +
                "Batch {counter2:batch:7}value *{batch}* then {counter:batch} and *{batch}*.\n\n" +
                "Retained first line.\nMissing line *{drop}* before {counter:drop:3}.\nRetained last line after {drop}.\n\n" +
                "Next paragraph reads {lot}.\n";
            const bytes = body => documentBytes(title, attributes, body, "crlf");
            const canvas = preview(page);
            const first = canvas.locator(".paragraph p").filter({hasText: "then lot"});
            const assertRender = async (seed) => {
                await canvas.getByText(`Read lot ${seed} then lot ${seed + 1}.`, {exact: true}).waitFor();
                await canvas.getByText(`Next paragraph reads ${seed + 1}.`, {exact: true}).waitFor();
                const batch = canvas.locator(".paragraph p").filter({hasText: "Batch value"});
                assert.deepEqual(await batch.locator("strong").allTextContents(), ["7", "8"]);
                assert.equal(await canvas.getByText("Missing line", {exact: false}).count(), 0);
                await canvas.getByText("Retained last line after 3.", {exact: false}).waitFor();
                if (publishedPages) {
                    const printed = (await publishedPages(page)).join("\n");
                    for (const phrase of [
                        `Read lot ${seed} then lot ${seed + 1}.`,
                        "Batch value 7 then 8 and 8.",
                        "Retained last line after 3.",
                        `Next paragraph reads ${seed + 1}.`,
                    ]) {
                        assert(printed.includes(phrase), printed);
                    }
                    assert(!printed.includes("Missing line"));
                }
            };
            await open(page, "same-line-sequence-order", bytes(original), title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await assertRender(3);
            assert.equal(await first.getAttribute("contenteditable"), "true");
            const silent = first.locator('[aria-label="Advance sequence without displaying a value"]');
            const openSequence = () => silent.press("Alt+Enter");
            const form = page.getByRole("form", {name: "Edit inline element", exact: true});
            const start = form.getByLabel("Starting value (optional)", {exact: true});
            await openSequence();
            assert.equal(await start.inputValue(), "3");
            await start.fill("5");
            await start.press("Escape");
            assertSaved("cancel the starting value edit", bytes(original), await save(page));
            await openSequence();
            await start.fill("5");
            await form.getByRole("button", {name: "Apply inline changes", exact: true}).click();
            await assertRender(5);
            const updated = original.replace("counter2:lot:3", "counter2:lot:5");
            assertSaved("keep each authored read and only change the starting value", bytes(updated), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            await canvas.getByText("Read lot 3 then lot 4.", {exact: true}).waitFor();
            assertSaved("undo the entire sequence change", bytes(original), await save(page));
            await open(page, "same-line-sequence-reopened", bytes(updated), title);
            await assertRender(5);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "edit-a-padded-paragraph-with-custom-substitutions",
        async run(page) {
            const title = "Calibration instructions";
            const header = ":instrument: Bench gauge\n";
            const body = 'Keep this introduction.  \n\n[subs="normal,-replacements"]\n'
                + "Read the **primary {instrument} dial** (C)  \t\n"
                + "before recording the _pressure_. +\n"
                + "Enter the value in the log.  \n\n:instrument: Test valve\n\nContinue with {instrument} (C).\n";
            const bytes = text => documentBytes(title, header, text, "crlf");
            const canvas = preview(page);
            const paragraph = canvas.locator(".paragraph p").filter({hasText: "recording"});
            const check = async kind => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assert.equal(await paragraph.locator("strong").textContent(), `${kind} Bench gauge dial`);
                assert.equal(await paragraph.locator('strong [data-edit-inline-source="{instrument}"]').textContent(), "Bench gauge");
                assert.equal(await paragraph.locator("em").textContent(), "pressure");
                assert.equal(await paragraph.locator("br").count(), 1);
                assert.match(await paragraph.textContent(), /dial \(C\)/);
                await canvas.getByText("Continue with Test valve ©.", {exact: true}).waitFor();
            };
            await open(page, "padded-paragraph-substitutions", bytes(body), title);
            await check("primary");
            assert(await selectText(paragraph, "before", true));
            await page.keyboard.insertText("while");
            const afterWrap = body.replace("before recording", "while recording");
            assertSaved("keep the tab, spaces, soft wrap, field and explicit break", bytes(afterWrap), await save(page));
            await open(page, "reopen-padded-soft-wrap", bytes(afterWrap), title);
            assert(await selectText(paragraph.locator("strong"), "primary", true));
            await page.keyboard.insertText("backup");
            const afterField = afterWrap.replace("primary", "backup");
            const saved = await save(page);
            assertSaved("edit next to the substituted field", bytes(afterField), saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the word beside the field", bytes(afterWrap), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo the word edit without changing punctuation handling", saved, await save(page));
            await open(page, "reopen-padded-paragraph-substitutions", saved, title);
            await check("backup");
            assert(await selectText(paragraph, "while", true));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /backup Bench gauge dial \(C\)\s+while recording the pressure\.\s*\n\s*Enter the value/);
                assert.match(printed, /Continue with Test valve ©\./);
            }
        },
    }, {
        id: "edit-around-substituted-nonbreaking-phrase",
        async run(page) {
            const title = "Valve inspection";
            const attributes = ":gauge-label: Valve {two-colons} 12{nbsp}mm (C) & gate\n";
            const original = 'Keep these settings.\n\n[subs="normal,-replacements"]\n' +
                "Read the **primary {gauge-label} gauge** before _closing_.\n\n" +
                "Use the second copy **{gauge-label} plate**.\n\nKeep this last paragraph.\n";
            const bytes = body => documentBytes(title, attributes, body, "crlf");
            const canvas = preview(page);
            const paragraph = canvas.locator(".paragraph p").filter({hasText: "before closing."});
            const formatted = paragraph.locator("strong");
            const second = canvas.locator(".paragraph p").filter({hasText: "Use the second copy"}).locator("strong");

            await open(page, "substituted-phrase", bytes(original), title);
            assert.equal(await formatted.textContent(), "primary Valve :: 12\u00a0mm (C) & gate gauge");
            assert.equal(await second.textContent(), "Valve :: 12\u00a0mm © & gate plate");
            assert.equal(await paragraph.getAttribute("contenteditable"), "true", await paragraph.evaluate(element => element.outerHTML));
            assert(await selectText(formatted, "primary", true), "text beside the reference inside bold should be editable");
            const reference = formatted.locator('[data-edit-inline-source="{gauge-label}"]');
            assert.equal(await reference.textContent(), "Valve :: 12\u00a0mm (C) & gate");

            await page.keyboard.insertText("backup");
            const first = original.replace("primary {gauge-label}", "backup {gauge-label}");
            assertSaved("type before the styled substitution", bytes(first), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo without expanding the substituted source", bytes(original), await save(page));

            await open(page, "substituted-phrase-reopened", bytes(first), title);
            const textAfterReference = " gauge";
            assert(await selectText(formatted, textAfterReference, false));
            for (const _ of textAfterReference) await page.keyboard.press("Shift+ArrowLeft");
            assert.equal(await formatted.evaluate(element => element.ownerDocument.getSelection().toString()), textAfterReference);
            await page.keyboard.insertText(" valve");
            const edited = first.replace("{gauge-label} gauge", "{gauge-label} valve");
            assert(await formatted.evaluate(element => {
                const selection = element.ownerDocument.getSelection();
                return selection?.isCollapsed && selection.anchorNode?.parentElement === element &&
                    selection.anchorNode.nodeValue === " valve" && selection.anchorOffset === " valve".length;
            }), "the caret should stay inside the original bold text after replacement");
            assertSaved("type after the styled substitution", bytes(edited), await save(page));
            assert(await selectText(formatted, " valve", false));
            await page.keyboard.press("ControlOrMeta+z");
            assertSaved("undo the edit after the substitution", bytes(first), await save(page));
            assert(await selectText(formatted, " gauge", false));
            await page.keyboard.press("ControlOrMeta+Shift+z");
            assertSaved("redo the edit inside the same bold phrase", bytes(edited), await save(page));
            await open(page, "substituted-phrase-edited", bytes(edited), title);
            assert.equal(await formatted.textContent(), "backup Valve :: 12\u00a0mm (C) & gate valve");
            assert.equal(await paragraph.locator("em").textContent(), "closing");
            assert.equal(await reference.textContent(), "Valve :: 12\u00a0mm (C) & gate");
            assertSaved("save the reopened document byte for byte", bytes(edited), await save(page));

            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Read the backup Valve :: 12\smm \(C\) & gate valve before closing\./);
                assert.match(text, /Use the second copy Valve :: 12\smm © & gate plate\./);
                assert.match(text, /Keep this last paragraph\./);
            }
        },
    }];
}
