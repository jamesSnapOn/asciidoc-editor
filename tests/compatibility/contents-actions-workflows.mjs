import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";

export function contentsActionsWorkflows({open, save, assertSaved, documentBytes, preview, publishedPdf, publishedPages, pdfLinkReport}) {
    return [
        {id: "remove-generated-contents-from-the-canvas", run: removeContents},
        {id: "insert-sections-around-a-focused-heading", run: insertSections},
        {id: "insert-a-book-part-next-to-an-existing-part", run: insertBookPart},
        {id: "move-an-entire-section-into-another-section", run: moveIntoSection},
        {id: "promote-a-section-and-its-subsections", run: promoteSection},
        {id: "promote-and-insert-sections-with-a-heading-offset", run: promoteOffsetSection},
        {id: "move-a-section-that-restores-its-document-settings", run: moveScopedSection},
        {id: "edit-and-remove-a-named-manual-contents-block", run: editNamedContents},
        {id: "edit-manually-placed-contents-options", run: editPlacedOptions},
        {id: "insert-contents-beside-a-literal-example", run: insertBesideExample},
    ];

    async function insertBesideExample(page) {
        const title = "Navigation guide";
        const intro = "Start here.\n\n";
        const body = "----\ntoc::[]\n----\n\n////\ntoc::[]\n////\n\n== Inspection\n\nKeep this text.\n";
        const original = documentBytes(title, "", intro + body, "crlf");
        const expected = documentBytes(title, ":toc: macro\n", intro + "toc::[]\n\n" + body, "crlf");
        await open(page, "toc-example", original, title);
        const canvas = preview(page);
        const link = canvas.locator("#toc").getByRole("link", {name: "Inspection", exact: true});
        await canvas.getByText("Start here.", {exact: true}).click();
        await chooseCommand(page, "insert", "Insert block…");
        const form = page.getByRole("form", {name: "Insert block", exact: true});
        await form.getByLabel("Block type", {exact: true}).selectOption({label: "Table of contents"});
        await form.getByRole("button", {name: "Insert", exact: true}).click();
        await link.waitFor();
        const saved = await save(page);
        assertSaved("leave the example and comment untouched", expected, saved);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo manual contents", original, await save(page));
        await open(page, "toc-with-example", saved, title);
        await link.waitFor();
        await canvas.locator(".listingblock").getByText("toc::[]", {exact: true}).waitFor();
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.equal(text.match(/toc::\[\]/g)?.length, 1);
            assert.equal(text.match(/Inspection/g)?.length, 2);
        }
    }

    async function editPlacedOptions(page) {
        const title = "Workshop index";
        const settings = ":doctype: book\n:toc: macro\n:toclevels: 2\n:toc-title: Printed workshop contents\n";
        const body = "toc::[id=workshop-outline, levels = \"2\",opts=keep,custom=stay]  \n\n== Inspection\n\nKeep the inspection instructions.\n\n=== Equipment\n\nKeep the equipment list.\n";
        const bytes = text => documentBytes(title, settings, text, "crlf");
        const original = bytes(body);
        const revised = bytes(body.replace('levels = "2"', 'levels = "1"')
            .replace("opts=keep", 'opts="keep,noheader,nofooter"'));
        const canvas = preview(page);
        const toc = canvas.locator("#workshop-outline");
        const controls = page.getByRole("form", {name: "Placed contents properties", exact: true});
        const depth = controls.getByRole("spinbutton", {name: "Canvas depth", exact: true});
        const header = controls.getByRole("checkbox", {name: "Hide printed header", exact: true});
        const footer = controls.getByRole("checkbox", {name: "Hide printed footer", exact: true});
        const openProperties = async () => {
            await page.locator(".dock-tabs").getByText("Outline", {exact: true}).click();
            await page.getByRole("button", {name: "Placed contents properties…", exact: true}).click();
        };
        await open(page, "placed-contents-settings", original, title);
        await toc.getByRole("link", {name: "Equipment", exact: true}).waitFor();
        await openProperties();
        assert.equal(await depth.inputValue(), "2");
        await depth.fill("1");
        await header.check();
        await depth.press("Escape");
        assertSaved("cancel preserves native macro settings", original, await save(page));
        await openProperties();
        await depth.fill("1");
        await header.check();
        await footer.check();
        await controls.getByRole("button", {name: "Apply contents settings", exact: true}).click();
        assertSaved("change canvas depth and only the two running-content options", revised, await save(page));
        assert.deepEqual(await toc.getByRole("link").allTextContents(), ["Inspection"]);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("Undo returns both options, depth, and exact macro spelling", original, await save(page));
        if (publishedPages && process.env.PLACED_CONTENTS_RUNNING_PROOF === "1") {
            const contents = (await publishedPages(page)).find(text => text.includes("Printed workshop contents"));
            assert.match(contents, /Proof running header/);
            assert.match(contents, /Proof running footer/);
        }
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await open(page, "reopen-placed-contents-settings", revised, title);
        await openProperties();
        assert.equal(await depth.inputValue(), "1");
        assert(await header.isChecked());
        assert(await footer.isChecked());
        await depth.press("Escape");
        if (publishedPages) {
            const pages = await publishedPages(page);
            const contents = pages.find(text => text.includes("Printed workshop contents"));
            assert.match(contents, /Inspection[\s\S]*Equipment/);
            if (process.env.PLACED_CONTENTS_RUNNING_PROOF === "1") {
                assert.doesNotMatch(contents, /Proof running (?:header|footer)/);
                const chapter = pages.find(text => text.includes("Keep the inspection instructions"));
                assert.match(chapter, /Proof running header/);
                assert.match(chapter, /Proof running footer/);
            }
        }
    }

    async function moveScopedSection(page) {
        const title = "Finishing guide";
        const settings = ":toc:\n:finish: satin\n";
        const paint = "== Paint\n\n:finish: gloss\n\nUse {finish}.\n\n:finish: satin\n\n";
        const trim = "== Trim\n\nRetain {finish}.\n\n";
        const summary = "== Summary\n\nCheck the {finish} finish.\n";
        const bytes = text => documentBytes(title, settings, text, "crlf");
        const original = bytes(paint + trim + summary);
        const moved = bytes(trim + paint + summary);
        const canvas = preview(page);
        const moveDown = async () => {
            await canvas.getByRole("heading", {name: "Paint", exact: true}).click();
            await page.getByRole("button", {name: "Move section down", exact: true}).click();
        };
        await open(page, "move-scoped-section", original, title);
        await moveDown();
        assertSaved("carry both setting changes with the selected section", moved, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("restore both sections", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await open(page, "reopen-scoped-section", await save(page), title);
        assert.deepEqual(await canvas.locator("#toc a").allTextContents(), ["Trim", "Paint", "Summary"]);
        for (const text of ["Retain satin.", "Use gloss.", "Check the satin finish."]) {
            await canvas.getByText(text, {exact: true}).waitFor();
        }
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.match(text, /Retain satin\.[\s\S]*Use gloss\.[\s\S]*Check the satin finish\./);
        }
        const shared = bytes(paint.replace(":finish: satin\n\n", "") + trim + summary);
        await open(page, "protect-shared-setting", shared, title);
        await moveDown();
        await page.getByText(/would change where the “finish” setting applies/).waitFor();
        assertSaved("avoid changing the neighboring section's finish", shared, await save(page));
        assert.equal(await page.locator("textarea.source").isVisible(), false);
    }

    async function promoteOffsetSection(page) {
        const title = "Calibration guide";
        const settings = ":toc:\n:toclevels: 3\n:leveloffset: +1\n";
        const lead = "See <<gate-readings>>.\n\n= Maintenance\n\nKeep this preparation.\n\n";
        const nested = "[[inspection]]\n== Inspection ==\n\nKeep this note.\n\n[[gate-readings]]\n=== Gate readings\n\nKeep the readings.\n\n";
        const next = "== Service\n\nKeep the service note.\n\n";
        const finish = "= Finish\n\nKeep the summary.\n";
        const bytes = text => documentBytes(title, settings, text, "crlf");
        const original = bytes(lead + nested + next + finish);
        const higher = nested.replace("== Inspection ==", "= Inspection =")
            .replace("=== Gate readings", "== Gate readings");
        const expected = bytes(lead + next + higher + finish);
        const canvas = preview(page);
        const inspection = canvas.getByRole("heading", {name: "Inspection", exact: true});
        await open(page, "promote-offset-section", original, title);
        await inspection.click();
        await page.getByRole("button", {name: "Promote section", exact: true}).click();
        assertSaved("promote the section and its child while preserving the offset", expected, await save(page));
        assert.equal(await inspection.evaluate(element => element.tagName), "H2");
        const child = canvas.getByRole("heading", {name: "Gate readings", exact: true});
        assert.equal(await child.evaluate(element => element.tagName), "H3");
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("restore both original levels and symmetric markers", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await inspection.click();
        await page.getByRole("button", {name: "Insert subsection", exact: true}).click();
        await page.getByRole("textbox", {name: "Text", exact: true}).fill("Extra checks");
        await page.getByRole("button", {name: "Add section", exact: true}).and(page.locator("form button")).click();
        const result = await save(page);
        assertSaved("insert a sibling at the inherited level",
            bytes(lead + next + higher + "== Extra checks\n\n" + finish), result);
        await open(page, "reopen-offset-sections", result, title);
        assert.equal(await canvas.getByRole("heading", {name: "Extra checks", exact: true}).evaluate(element => element.tagName), "H3");
        assert.deepEqual(await canvas.locator("#toc a").allTextContents(),
            ["Maintenance", "Service", "Inspection", "Gate readings", "Extra checks", "Finish"]);
        assert.equal(await canvas.getByText("See Gate readings.", {exact: true}).getByRole("link").getAttribute("href"), "#gate-readings");
        assert.equal(await page.locator("textarea.source").isVisible(), false);
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.match(text, /Keep the service note\.[\s\S]*Keep this note\.[\s\S]*Keep the readings\.[\s\S]*Extra checks[\s\S]*Keep the summary\./);
        }
    }

    async function promoteSection(page) {
        const title = "Reorganize the workshop guide";
        const settings = ":toc:\n:toclevels: 3\n";
        const lead = "See <<gate-readings>>.\n\n";
        const parent = "[[maintenance]]\n== Maintenance\n\nKeep this preparation.  \n\n<<<\n\n";
        const nested = "[[inspection]]\n=== Inspection\n\nKeep the inspection note.\n\n[[gate-readings]]\n==== Gate readings\n\nKeep the gate readings.\n\n";
        const next = "[[service]]\n=== Service\n\nKeep the service note.\n\n";
        const finish = "== Finish\n\nKeep the summary.\n";
        const bytes = text => documentBytes(title, settings, text, "crlf");
        const original = bytes(lead + parent + nested + next + finish);
        const higher = nested.replace("=== Inspection", "== Inspection")
            .replace("==== Gate readings", "=== Gate readings");
        const expected = bytes(lead + parent + next + higher + finish);
        const canvas = preview(page);
        const inspection = canvas.getByRole("heading", {name: "Inspection", exact: true});
        await open(page, "promote-section-with-its-child", original, title);
        await inspection.click();
        await page.getByRole("button", {name: "Promote section", exact: true}).click();
        const result = await save(page);
        assertSaved("promote the section after its complete former parent and retain its child", expected, result);
        assert.equal(await inspection.evaluate(element => element.tagName), "H2");
        assert.equal(await canvas.getByRole("heading", {name: "Gate readings", exact: true}).evaluate(element => element.tagName), "H3");
        assert.deepEqual(await canvas.locator("#toc a").allTextContents(),
            ["Maintenance", "Service", "Inspection", "Gate readings", "Finish"]);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("Undo returns both levels and the previous parent", original, await save(page));
        await open(page, "reopen-promoted-section", result, title);
        assert.equal(await canvas.getByText("See Gate readings.", {exact: true}).getByRole("link").getAttribute("href"), "#gate-readings");
        if (publishedPdf) {
            const {links} = pdfLinkReport(await publishedPdf(page));
            assert(links.some(([page, id, destination]) => page === 0 && id === "gate-readings" && destination === 1));
        }
    }

    async function editNamedContents(page) {
        const title = "Workshop guide";
        const settings = ":toc: macro\n:toc-title: Printed outline\n:toclevels: 2\n";
        const manual = ".Workshop outline\n" + "toc::[id=workshop-outline,role=local-index,levels=1]  \n\n";
        const lead = "Read link:#workshop-outline[the outline].\n\n";
        const sections = "[[inspection]]\n== Inspection\n\nKeep this inspection.\n\n=== Equipment\n\nKeep this equipment list.\n";
        const bytes = text => documentBytes(title, settings, text, "crlf");
        const original = bytes(lead + manual + sections);
        const updated = bytes(lead + manual.replace("Workshop outline", "Service overview") + sections);
        const canvas = preview(page);
        const toc = canvas.locator("#workshop-outline");
        const heading = toc.getByRole("textbox", {name: "Table of contents title", exact: true});
        await open(page, "edit-custom-contents", original, title);
        await heading.fill("Discard this title");
        await heading.press("Escape");
        assert.equal(await heading.textContent(), "Workshop outline");
        assertSaved("cancel keeps the original title and placement", original, await save(page));
        await heading.fill("Service overview");
        await heading.press("Enter");
        assertSaved("edit the local title and keep the global PDF title and macro options", updated, await save(page));
        await open(page, "reopen-custom-contents", updated, title);
        assert.equal(await heading.textContent(), "Service overview");
        assert.deepEqual(await toc.getByRole("link").allTextContents(), ["Inspection"]);
        await toc.getByRole("link", {name: "Inspection", exact: true}).press("Alt+Enter");
        assert.equal(await page.getByRole("textbox", {name: "Link to", exact: true}).inputValue(), "#inspection");
        await page.keyboard.press("Escape");
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.match(text, /Printed outline/);
            assert.doesNotMatch(text, /Service overview/);
        }
        await toc.press("Alt+Shift+Enter");
        const form = page.getByRole("form", {name: "Delete table of contents", exact: true});
        await form.getByRole("combobox", {name: "New link destination", exact: true}).selectOption({label: "Inspection"});
        await form.getByRole("button", {name: "Delete table of contents and move links", exact: true}).click();
        await toc.waitFor({state: "detached"});
        assertSaved("remove the named block and retarget its link without touching either heading",
            bytes(lead.replace("#workshop-outline", "#inspection") + sections), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("Undo restores the named contents and its incoming link", updated, await save(page));
    }

    async function moveIntoSection(page) {
        const title = "Organize the workshop guide";
        const settings = ":toc:\n:toclevels: 3\n";
        const lead = "Read <<supply>>.  \n\n";
        const moving = "[[calibrate]]\n== Calibrate\n\nKeep this calibration.\n\n[[supply]]\n###\tCheck the supply\t###\n\nKeep the measured result.  \n\n";
        const parent = "[[inventory]]\n== Inventory\n\nKeep this inventory.\n\n<<<\n\n=== Tools\n\nKeep the tool list.\n\n";
        const finish = "[[finish]]\n== Finish\n\nKeep the final check.\n";
        const bytes = text => documentBytes(title, settings, text, "crlf");
        const original = bytes(lead + moving + parent + finish);
        const relevelled = moving.replace("== Calibrate", "=== Calibrate")
            .replace("###\tCheck the supply\t###", "####\tCheck the supply\t####");
        const expected = bytes(lead + parent + relevelled + finish);
        const canvas = preview(page);
        const calibrate = canvas.getByRole("heading", {name: "Calibrate", exact: true});
        const supply = canvas.getByRole("heading", {name: "Check the supply", exact: true});
        const chooser = page.getByRole("form", {name: "Move into section", exact: true});
        const target = chooser.getByRole("combobox", {name: "Parent section", exact: true});
        const move = async () => {
            await calibrate.click();
            await page.getByRole("button", {name: "Move into section…", exact: true}).click();
        };
        await open(page, "move-into-another-section", original, title);
        await move();
        assert.deepEqual(await target.locator("option").allTextContents(), ["Choose a section", "Inventory", "Tools", "Finish"]);
        await target.selectOption({label: "Inventory"});
        await target.press("Escape");
        assertSaved("cancel leaves the original section and native hash heading", original, await save(page));
        await move();
        await target.selectOption({label: "Inventory"});
        await chooser.getByRole("button", {name: "Move section", exact: true}).click();
        await chooser.waitFor({state: "hidden"});
        assertSaved("move only the complete subtree and relevel its two headings", expected, await save(page));
        assert.equal(await calibrate.evaluate(element => element.tagName), "H3");
        assert.equal(await supply.evaluate(element => element.tagName), "H4");
        assert(await calibrate.evaluate(element => element === element.ownerDocument.activeElement));
        assert.deepEqual(await canvas.locator("#toc a").allTextContents(),
            ["Inventory", "Tools", "Calibrate", "Check the supply", "Finish"]);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("Undo returns both levels and the entire original subtree", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await open(page, "reopen-moved-subtree", expected, title);
        assert.equal(await canvas.getByText("Read Check the supply.", {exact: true}).getByRole("link").getAttribute("href"), "#supply");
        if (publishedPdf) {
            const {links} = pdfLinkReport(await publishedPdf(page));
            assert(links.some(([page, id, destination]) => page === 0 && id === "supply" && destination === 1));
        }
    }

    async function insertBookPart(page) {
        const title = "Workshop book";
        const settings = ":doctype: book\n:toc:\n:partnums:\n";
        const body = "See <<prepare>>.  \n\n= First phase\n\n[[prepare]]\n== Prepare\n\nKeep this preparation.\n\n= Last phase\n\n== Finish\n\nKeep this chapter.\n";
        const bytes = text => documentBytes(title, settings, text, "crlf");
        const original = bytes(body);
        const expected = bytes(body.replace("= Last phase", "[[materials]]\n= Materials\n\n== Check stock\n\n= Last phase"));
        const canvas = preview(page);
        await open(page, "insert-local-book-part", original, title);
        await canvas.getByRole("heading", {name: /First phase/}).click();
        await page.getByRole("button", {name: "Insert section after", exact: true}).click();
        await page.getByRole("textbox", {name: "Text", exact: true}).fill("Materials");
        await page.getByRole("textbox", {name: "Link to", exact: true}).fill("#materials");
        await page.getByRole("textbox", {name: "First chapter", exact: true}).fill("Check stock");
        await page.getByRole("button", {name: "Add section", exact: true}).and(page.locator("form button")).click();
        assertSaved("insert a part and its first chapter after the selected subtree", expected, await save(page));
        const navigation = canvas.locator("#toc");
        const materials = navigation.getByRole("link", {name: /Materials/});
        assert.equal(await materials.getAttribute("href"), "#materials");
        await navigation.getByRole("link", {name: /Check stock/}).waitFor();
        assert.equal(await canvas.getByText("See Prepare.", {exact: true}).getByRole("link").getAttribute("href"), "#prepare");
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("remove the whole new part with one Undo", original, await save(page));
        await open(page, "reopen-local-book-part", expected, title);
        await canvas.getByRole("heading", {name: /Check stock/}).waitFor();
        if (publishedPages) {
            const pdf = (await publishedPages(page)).join("\n");
            assert.match(pdf, /First phase[\s\S]*Prepare[\s\S]*Materials[\s\S]*Check stock[\s\S]*Last phase[\s\S]*Finish/);
        }
    }

    async function insertSections(page) {
        const title = "Workshop guide";
        const attributes = ":toc:\n:toclevels: 3\n";
        const originalText = "Read <<existing-checks>> first.  \n\n[[prepare]]\n== Prepare\n\nKeep this preparation.\n\n[[existing-checks]]\n=== Existing checks\n\nKeep the checked parts.\n\n[[record]]\n== Record\n\nKeep the record.\n";
        const bytes = text => documentBytes(title, attributes, text, "crlf");
        const before = originalText.replace("[[prepare]]", "== Safety review\n\n[[prepare]]");
        const after = before.replace("[[record]]", "[[inspection-log]]\n== Inspection log\n\n[[record]]");
        const withChild = after.replace("[[inspection-log]]", "=== Extra checks\n\n[[inspection-log]]");
        const canvas = preview(page);
        const prepare = canvas.getByRole("heading", {name: "Prepare", exact: true});
        const contents = canvas.locator("#toc");
        const text = page.getByRole("textbox", {name: "Text", exact: true});
        const address = page.getByRole("textbox", {name: "Link to", exact: true});
        const submit = page.getByRole("button", {name: "Add section", exact: true}).and(page.locator("form button"));
        const begin = async (label, heading) => {
            await prepare.click();
            await page.getByRole("button", {name: label, exact: true}).click();
            await text.fill(heading);
        };
        await open(page, "insert-around-an-existing-section", bytes(originalText), title);
        await begin("Insert section before", "Discard this heading");
        await page.keyboard.press("Escape");
        assertSaved("cancel keeps the original section tree", bytes(originalText), await save(page));
        await begin("Insert section before", "Safety review");
        await submit.click();
        const safety = canvas.getByRole("heading", {name: "Safety review", exact: true});
        assert(await safety.evaluate(element => element === element.ownerDocument.activeElement),
            "focus lands in the new section title");
        assertSaved("insert before the whole subtree and its anchor", bytes(before), await save(page));

        await begin("Insert section after", "Inspection log");
        await address.fill("#inspection-log");
        await submit.click();
        assertSaved("insert after its complete subtree and before the next sibling", bytes(after), await save(page));
        await begin("Insert subsection", "Extra checks");
        await submit.click();
        const saved = await save(page);
        assertSaved("add a child at the selected section's depth", bytes(withChild), saved);
        assert.equal(await canvas.getByRole("heading", {name: "Extra checks", exact: true}).evaluate(element => element.tagName), "H3");
        assert.deepEqual(await contents.locator("a").allTextContents(),
            ["Safety review", "Prepare", "Existing checks", "Extra checks", "Inspection log", "Record"]);
        assert.equal(await contents.getByRole("link", {name: "Inspection log", exact: true}).getAttribute("href"), "#inspection-log");
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("Undo removes only the newly added child", bytes(after), await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await open(page, "reopen-section-insertions", saved, title);
        await canvas.getByRole("heading", {name: "Extra checks", exact: true}).waitFor();
        const existing = canvas.getByText("Read Existing checks first.", {exact: true}).getByRole("link");
        assert.equal(await existing.getAttribute("href"), "#existing-checks");
        if (publishedPages) {
            const pdf = (await publishedPages(page)).join("\n");
            assert.match(pdf, /Safety review[\s\S]*Prepare[\s\S]*Existing checks[\s\S]*Extra checks[\s\S]*Inspection log[\s\S]*Record/);
            assert.match(pdf, /Keep this preparation\.[\s\S]*Keep the checked parts\.[\s\S]*Keep the record\./);
        }
    }

    async function removeContents(page) {
        const heading = "Workshop guide";
        const chrome = preview(page);
        const intro = "Keep the introduction.  \n\n";
        const topics = "[[inspection]]\n== Inspection\n\nKeep this step.\n\n== Finish\n\nKeep the closing text.\n";
        const formatting = ":toc-title: Workshop outline\n:toclevels: 2\n";
        for (const [mode, placement, content, keptAttributes, keptContent] of [
            ["auto", ":toc: auto\n", intro + topics, formatting, intro + topics],
            ["preamble", ":toc: preamble\n", intro + topics, formatting, intro + topics],
            ["legacy", ":toc2:\n", intro + topics, formatting, intro + topics],
            ["macro", ":toc: macro\n", intro + "toc::[]\n\n" + topics, ":toc: macro\n" + formatting, intro + topics],
        ]) {
            const original = documentBytes(heading, placement + formatting, content, "crlf");
            const expected = documentBytes(heading, keptAttributes, keptContent, "crlf");
            await open(page, `remove-${mode}-contents`, original, heading);
            const toc = chrome.locator("#toc");
            const inspection = chrome.getByRole("heading", {name: "Inspection", exact: true});
            await toc.getByRole("link", {name: "Inspection", exact: true}).waitFor();
            const target = await toc.boundingBox();
            await toc.hover({position: {x: target.width - 12, y: 12}});
            const remove = chrome.getByRole("button", {name: "Remove table of contents", exact: true});
            await remove.click();
            await toc.waitFor({state: "detached"});
            await inspection.waitFor();
            assertSaved("remove only the selected contents and keep every section", expected, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            await toc.getByRole("link", {name: "Inspection", exact: true}).waitFor();
            assertSaved("undo restores the contents in its original position", original, await save(page));
            await toc.press("Alt+Shift+Enter");
            await toc.waitFor({state: "detached"});
            assertSaved("remove using the keyboard", expected, await save(page));
            await open(page, `reopen-without-${mode}-contents`, expected, heading);
            await inspection.waitFor();
            assert.equal(await toc.count(), 0);
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.doesNotMatch(text, /Workshop outline/);
                assert.match(text, /Inspection[\s\S]*Keep this step[\s\S]*Finish[\s\S]*Keep the closing text/);
            }
        }

        const linked = documentBytes(heading, ":toc:\n" + formatting,
            "Jump to link:#toc[the contents].\n\n" + topics, "crlf");
        await open(page, "redirect-a-linked-table-of-contents", linked, heading);
        const linkedContents = chrome.locator("#toc");
        const panel = page.getByRole("form", {name: "Delete table of contents", exact: true});
        const choose = panel.getByRole("combobox", {name: "New link destination", exact: true});
        const confirm = panel.getByRole("button", {name: "Delete table of contents and move links", exact: true});
        await linkedContents.press("Alt+Shift+Enter");
        await choose.selectOption({label: "Inspection"});
        await choose.press("Escape");
        assertSaved("cancel preserves the referenced contents and link", linked, await save(page));
        await linkedContents.press("Alt+Shift+Enter");
        await choose.selectOption({label: "Inspection"});
        await confirm.click();
        await linkedContents.waitFor({state: "detached"});
        assert.equal(await chrome.getByRole("link", {name: "the contents", exact: true}).getAttribute("href"), "#inspection");
        const redirected = documentBytes(heading, formatting,
            "Jump to link:#inspection[the contents].\n\n" + topics, "crlf");
        assertSaved("remove contents and redirect its incoming link in one edit", redirected, await save(page));
        if (publishedPdf) {
            const {links, urls} = pdfLinkReport(await publishedPdf(page));
            assert(links.some(([, id]) => id === "inspection") || urls.includes("#inspection"));
            assert(!links.some(([, id]) => id === "toc") && !urls.includes("#toc"));
        }
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("Undo restores both the contents and the original destination", linked, await save(page));

        const rawLink = documentBytes(heading, ":toc:\n" + formatting,
            '++++\n<a href="#toc">Original contents</a>\n++++\n\n' + topics, "crlf");
        await open(page, "protect-an-unmapped-contents-link", rawLink, heading);
        await linkedContents.press("Alt+Shift+Enter");
        await choose.selectOption({label: "Inspection"});
        await confirm.click();
        await panel.getByRole("alert").getByText("A reference could not be redirected safely.").waitFor();
        await choose.press("Escape");
        await linkedContents.getByRole("link", {name: "Inspection", exact: true}).waitFor();
        assertSaved("keep the exact original for a link whose source cannot be mapped", rawLink, await save(page));
    }
}
