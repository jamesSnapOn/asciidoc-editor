import assert from "node:assert/strict";

export function listSplitWorkflows({open, save, assertSaved, documentBytes, preview, selectText, publishedPages}) {
    return [
        { id: "split-wrapped-list-item", run: (page) => splitWrappedItem(page, false) },
        { id: "indent-and-outdent-wrapped-bullets", run: page => changeDepth(page, false) },
        { id: "indent-and-outdent-explicit-numbers", run: page => changeDepth(page, true) },
        { id: "convert-wrapped-bullets-to-steps-and-back", run: convertWrappedList },
        { id: "convert-a-checklist-to-bullets-or-steps", run: convertChecklist },
        { id: "exit-a-list-by-pressing-enter-twice", run: leaveList },
        { id: "type-a-sibling-in-a-projected-list", run: typeSibling },
        { id: "split-hard-wrapped-ordered-item", run: (page) => splitWrappedItem(page, true) },
        { id: "mixed-list-numbering-styles", run: editMixedNumbering },
        { id: "edit-nested-task-with-attachments", run: editNestedTask },
        { id: "attach-a-tip-and-listing-to-a-nested-task", run: attachToNestedTask },
        { id: "attach-and-delete-a-titled-child-list", run: attachChildList },
        { id: "share-a-callout-across-code-lines", run: repeatCallout },
        { id: "attach-a-note-to-a-callout-explanation", run: attachToCallout },
        { id: "insert-a-local-image-in-a-callout-explanation", run: illustrateCallout },
        { id: "repair-missing-code-markers-and-explanations", run: repairCallouts },
        { id: "write-multiline-code-explanations", run: multilineCallout },
        { id: "edit-figures-after-separated-list-metadata", run: editFiguresAfterMetadata },
        { id: "click-interactive-checklist", run: clickInteractiveChecklist },
        { id: "author-interactive-checklist", run: authorInteractiveChecklist },
    ];

    async function attachToCallout(page) {
        const title = "Calibration notes";
        const body = "----\nfirst <1>\nsecond <2>\n----\n<1> First\n<2> Second\n\nClosing note.\n";
        const note = "\n+\n[NOTE]\n====\nCheck the dial.\n====\n";
        const bytes = text => documentBytes(title, "", text, "crlf");
        const original = bytes(body);
        const attached = bytes(body.replace("<2> Second", note + "<2> Second"));
        const moved = bytes("----\nfirst <2>\nsecond <1>\n----\n<1> Second\n<2> First\n" + note + "\nClosing note.\n");
        const canvas = preview(page);
        const form = page.getByRole("form", {name: "Code callouts", exact: true});
        const insert = page.getByRole("form", {name: "Insert block", exact: true});
        const firstCallout = async () => {
            assert(await selectText(canvas.locator(".listingblock pre"), "first", false));
            await page.getByRole("button", {name: "Callouts", exact: true}).click();
            await form.getByLabel("Callout", {exact: true}).selectOption("1");
        };
        const add = async () => {
            await firstCallout();
            await form.getByRole("button", {name: "Insert in explanation…", exact: true}).click();
            await insert.getByLabel("Block type", {exact: true}).selectOption({label: "Note"});
            await insert.getByLabel("Text", {exact: true}).fill("Check the dial.");
        };
        await open(page, "callout-attachment", original, title);
        await add();
        await page.keyboard.press("Escape");
        assertSaved("cancel inserting a callout attachment", original, await save(page));
        await add();
        await insert.getByRole("button", {name: "Insert", exact: true}).click();
        await canvas.locator(".colist .admonitionblock").waitFor();
        assertSaved("keep the note under the selected explanation", attached, await save(page));
        await firstCallout();
        await form.getByRole("button", {name: "Move later", exact: true}).click();
        assertSaved("move the note and update the code markers together", moved, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the move", attached, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await open(page, "reopen-callout-attachment", moved, title);
        await canvas.locator(".colist .admonitionblock").waitFor();
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.match(text, /Second[\s\S]*First[\s\S]*Check the dial\.[\s\S]*Closing note\./);
        }
    }

    async function repairCallouts(page) {
        const title = "Calibration readings";
        const body = "----\nfirst <1>\nsecond\nthird <3>\n----\n<1>   Keep *this*.\n+\nA note.\n<2>   Second.\n\nClosing note.\n";
        const bytes = text => documentBytes(title, "", text, "crlf");
        const original = bytes(body);
        const fixed = bytes(body.replace("second\n", "second <2>\n")
            .replace("Second.\n", "Second.\n<3>   Third. +\nCheck twice.\n"));
        const canvas = preview(page);
        const form = page.getByRole("form", {name: "Repair code callouts", exact: true});
        const showCallouts = async () => {
            assert(await selectText(canvas.locator(".listingblock pre"), "first", false));
            await page.getByRole("button", {name: "Callouts", exact: true}).click();
        };
        const choose = async () => {
            await showCallouts();
            const line = form.getByLabel("Code line for callout 2", {exact: true});
            assert.equal(await line.inputValue(), "1");
            await line.selectOption({label: "2 — second"});
            await form.getByLabel("Explanation for callout 3", {exact: true}).fill("Third.\nCheck twice.");
        };
        await open(page, "repair-code-callouts", original, title);
        await choose();
        await page.keyboard.press("Escape");
        assertSaved("cancel without replacing missing content", original, await save(page));
        await choose();
        await form.getByRole("button", {name: "Repair callouts", exact: true}).click();
        await form.waitFor({state: "hidden"});
        const saved = await save(page);
        assertSaved("add exactly one marker and one explanation", fixed, saved);
        assert.equal(await canvas.locator(".colist strong").textContent(), "this");
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo both repairs in one step", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        assertSaved("redo both repairs", saved, await save(page));
        await open(page, "reopen-repaired-code", saved, title);
        await showCallouts();
        const edit = page.getByRole("form", {name: "Code callouts", exact: true});
        await edit.getByLabel("Callout", {exact: true}).selectOption("3");
        assert.equal(await edit.getByLabel("Explanation", {exact: true}).inputValue(), "Third.\nCheck twice.");
        await page.keyboard.press("Escape");
        assert.equal(await page.locator("textarea.source").isVisible(), false);
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.match(text, /Keep this\.[\s\S]*A note\.[\s\S]*Second\.[\s\S]*Third\.[\s\S]*Check twice\.[\s\S]*Closing note\./);
        }
    }

    async function illustrateCallout(page) {
        const title = "Calibration diagrams";
        const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIW2P4z8DwHwAFgAI/ScLttAAAAABJRU5ErkJggg==";
        const figure = "\n+\nimage::data:image/png;base64," + png + "[Meter dial]\n";
        const body = "----\nfirst <1>\nsecond <2>\n----\n<1> Inspect the dial.\n<2> Record the reading.\n\nClosing note.\n";
        const bytes = text => documentBytes(title, "", text, "crlf");
        const original = bytes(body);
        const attached = bytes(body.replace("<2> Record", figure + "<2> Record"));
        const canvas = preview(page);
        const form = page.getByRole("form", {name: "Code callouts", exact: true});
        const image = page.getByRole("form", {name: "Insert image", exact: true});
        const openImage = async () => {
            assert(await selectText(canvas.locator(".listingblock pre"), "first", false));
            await page.getByRole("button", {name: "Callouts", exact: true}).click();
            await form.getByLabel("Callout", {exact: true}).selectOption("1");
            await form.getByRole("button", {name: "Insert image in explanation…", exact: true}).click();
            await image.getByText("In the selected callout explanation", {exact: true}).waitFor();
        };
        await open(page, "illustrate-callout", original, title);
        await openImage();
        await image.getByLabel("Description", {exact: true}).press("Escape");
        await image.waitFor({state: "hidden"});
        assertSaved("cancel attaching an image to a code explanation", original, await save(page));
        await openImage();
        await image.locator('input[type="file"]').setInputFiles({
            name: "meter.png", mimeType: "image/png", buffer: Buffer.from(png, "base64"),
        });
        await image.getByText("meter.png", {exact: true}).waitFor();
        await image.getByLabel("Description", {exact: true}).fill("Meter dial");
        await image.getByRole("button", {name: "Insert image", exact: true}).click();
        const illustration = canvas.locator(".colist").getByRole("img", {name: "Meter dial", exact: true});
        await illustration.waitFor();
        assertSaved("keep the figure inside the first explanation", attached, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("cancel only the inserted figure", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await open(page, "illustrated-callouts-reopened", await save(page), title);
        await illustration.waitFor();
        assert(await illustration.evaluate(node => node.complete && node.naturalWidth === 1));
        assert.equal(await page.locator("textarea.source").isVisible(), false);
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.match(text, /Inspect the dial\.[\s\S]*Record the reading\.[\s\S]*Closing note\./);
        }
    }

    async function multilineCallout(page) {
        const title = "Inspection log";
        const body = "[source,text,line-comment=\"%\"]\n----\nfirst % <1>\nsecond\n----\n<1>   Check the *dial*. +\n  Record the value.\n+\nKeep the attachment.\n";
        const draft = content => documentBytes(title, "", content, "crlf");
        const original = draft(body);
        const modified = body.replace("Record", "Print");
        const appended = modified.replace("second", "second % <2>") + "<2>   Keep both results. +\nSave a copy.\n";
        await open(page, "multiline-callouts", original, title);
        const canvas = preview(page);
        const form = page.getByRole("form", {name: "Code callouts", exact: true});
        const field = form.getByLabel("Explanation", {exact: true});
        const show = async (text, number) => {
            assert(await selectText(canvas.locator(".listingblock pre"), text, false));
            await page.getByRole("button", {name: "Callouts", exact: true}).click();
            await form.waitFor();
            if (number) await form.getByLabel("Callout", {exact: true}).selectOption(number);
        };
        const submit = async name => {
            await form.getByRole("button", {name, exact: true}).click();
            await form.waitFor({state: "hidden"});
        };
        await show("first", "1");
        assert.equal(await field.inputValue(), "Check the dial.\nRecord the value.");
        await field.fill("Check the dial.\nPrint the value.");
        await submit("Save explanation");
        assertSaved("edit the second line only", draft(modified), await save(page));
        await show("second");
        await field.fill("Keep both results.\nSave a copy.");
        await submit("Add callout");
        const saved = await save(page);
        assertSaved("match the custom comment, spacing, and line endings", draft(appended), saved);
        assert.equal(await canvas.locator(".colist br").count(), 2);
        assert.equal(await canvas.locator(".colist strong").textContent(), "dial");
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo multiline insertion", draft(modified), await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        assertSaved("redo multiline insertion", saved, await save(page));
        await open(page, "reopen-multiline-callouts", saved, title);
        await show("second", "2");
        assert.equal(await field.inputValue(), "Keep both results.\nSave a copy.");
        await field.fill("Aborted edit");
        await page.keyboard.press("Escape");
        assertSaved("cancel editing the multiline explanation", saved, await save(page));
        assert.equal(await page.locator("textarea.source").isVisible(), false);
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.match(text, /Check the dial\.\s+Print the value\.[\s\S]*Keep the attachment\.[\s\S]*Keep both results\.\s+Save a copy\./);
        }
    }

    async function repeatCallout(page) {
        const title = "Shared code annotations";
        const body = "[source,text]\n----\n  start // <.>\n  check // <.>\n  finish  \n----\n<.> Inspect the *valve*.\n<.> Check pressure.\n\nNext paragraph.\n";
        const draft = content => documentBytes(title, "", content, "crlf");
        const original = draft(body);
        const repeated = body.replace("  finish  ", "  finish   // <1>");
        await open(page, "shared-callout", original, title);
        const canvas = preview(page);
        const form = page.getByRole("form", {name: "Code callouts", exact: true});
        const show = async text => {
            assert(await selectText(canvas.locator(".listingblock pre"), text, false));
            await page.getByRole("button", {name: "Callouts", exact: true}).click();
            await form.getByLabel("Callout", {exact: true}).selectOption("1");
        };
        const command = async name => {
            await form.getByRole("button", {name, exact: true}).click();
            await form.waitFor({state: "hidden"});
        };
        await show("finish");
        await page.keyboard.press("Escape");
        assertSaved("cancel sharing a marker", original, await save(page));
        await show("finish");
        await command("Also mark this line");
        const saved = await save(page);
        assertSaved("add a second reference without copying the explanation", draft(repeated), saved);
        assert.equal(await canvas.locator(".colist strong").count(), 1);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo sharing a marker", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        assertSaved("redo sharing a marker", saved, await save(page));
        await open(page, "reopen-shared-callout", saved, title);
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.equal(text.match(/Inspect the valve\./g)?.length, 1);
            assert.match(text, /Check pressure\.[\s\S]*Next paragraph\./);
        }
        await show("start");
        await command("Remove marker from this line");
        assertSaved("keep the other marker, explanations and numbering",
            draft(repeated.replace("start // <.>", "start").replace("check // <.>", "check // <2>")), await save(page));
        await show("finish");
        assert.equal(await form.getByRole("button", {name: "Remove marker from this line", exact: true}).count(), 0);
        await page.keyboard.press("Escape");
        assert.equal(await page.locator("textarea.source").isVisible(), false);
    }

    async function leaveList(page) {
        const title = "Checks";
        const canvas = preview(page);
        for (const [name, first, rest] of [
            ["plain", "* First", "\n* Second"],
            ["projected", "* We'll *check* first.", "\n* Second"],
            ["last", "1. Inspect", ""],
        ]) {
            const bytes = body => documentBytes(title, "", body + "\n\nAfter the list.\n", "crlf");
            const original = bytes(first + rest);
            await open(page, "exit-" + name, original, title);
            const item = canvas.locator("li > p").first();
            await item.click();
            await page.keyboard.press("End");
            await page.keyboard.press("Enter");
            await page.keyboard.press("Enter");
            await page.keyboard.type("Body text.");
            const saved = await save(page);
            assertSaved("press Enter on an empty " + name + " item",
                bytes(first + "\n\nBody text." + (rest ? "\n" + rest : "")), saved);
            await canvas.locator(".paragraph").getByText("Body text.", {exact: true}).waitFor();
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo new body text", original, await save(page));
            await open(page, "reopen-exit-" + name, saved, title);
            assert.equal(await canvas.locator("li").count(), rest ? 2 : 1);
            await canvas.locator(".paragraph").getByText("Body text.", {exact: true}).waitFor();
            if (publishedPages) assert.match((await publishedPages(page)).join("\n"), /Body text\.[\s\S]*After the list\./);
        }
    }

    async function typeSibling(page) {
        const title = "Readings";
        const bytes = text => documentBytes(title, "", text + "\n\nDone.\n", "crlf");
        const initial = "1. We'll inspect\n2. Record the results";
        const original = bytes(initial);
        await open(page, "type-sibling", original, title);
        const canvas = preview(page);
        await canvas.locator("ol > li > p").first().click();
        await page.keyboard.press("End");
        await page.keyboard.press("Enter");
        const draft = canvas.locator("ol > li > p").nth(1);
        assert.equal(await draft.textContent(), "");
        await page.keyboard.type("Measure again");
        const saved = await save(page);
        assertSaved("real typing replaces only the new entry",
            bytes(initial.replace("2. Record", "2. Measure again\n3. Record")), saved);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("one undo returns to the original list", original, await save(page));
        await open(page, "reopen-sibling", saved, title);
        assert.equal(await draft.textContent(), "Measure again");
        if (publishedPages) assert.match((await publishedPages(page)).join("\n"), /Measure again[\s\S]*Record the results/);
    }

    async function changeDepth(page, ordered) {
        const heading = "Instrument checks";
        const format = content => documentBytes(heading, "", content + "\n\nAfter the list.\n", "crlf");
        const start = ordered ? "[start=3]\n03. First\n" : "* We'll start\n";
        const second = "Inspect the *dial* +\n  and record the result.";
        const original = format(start + (ordered ? "04. " : "* ") + second + (ordered ? "\n05. Last" : "\n* Last"));
        const nested = format(start + (ordered ? ".. " : "** ") + second + (ordered ? "\n04. Last" : "\n* Last"));
        await open(page, "change-list-depth", original, heading);
        const canvas = preview(page);
        const list = canvas.locator(ordered ? "ol" : "ul").first();
        const child = list.locator("li li > p").first();
        const choose = async () => {
            assert(await selectText(list.locator(":scope > li > p").nth(1), "Inspect", false));
        };
        await choose();
        await page.keyboard.press("Tab");
        await child.waitFor();
        assert.equal(await child.locator("strong").textContent(), "dial");
        assert.equal(await child.locator("br").count(), 1);
        await page.keyboard.insertText(" carefully");
        assertSaved("type in the same position after indent", Buffer.from(nested.toString().replace("Inspect", "Inspect carefully")), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the typing alone", nested, await save(page));
        assert(await selectText(child, "Inspect", false));
        await page.keyboard.press("Shift+Tab");
        assertSaved("promote to the original location", original, await save(page));
        await choose();
        await page.getByTitle("Indent: nest this item under the one above (tab)", {exact: true}).click();
        const edited = await save(page);
        assertSaved("indent using the button", nested, edited);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the level change", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        assertSaved("redo the level change", edited, await save(page));
        await open(page, "reopen-list-depth", edited, heading);
        assert(await selectText(child, "Inspect", false));
        await page.getByTitle("Outdent: lift this item out a level (shift+tab)", {exact: true}).click();
        assertSaved("outdent using the button", original, await save(page));
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.match(text, /Inspect the dial\s+and record the result\.[\s\S]*Last[\s\S]*After the list\./);
        }
    }

    async function convertChecklist(page) {
        const title = "Calibration tasks";
        const bytes = body => documentBytes(title, "", body + "\nClosing note.\n", "crlf");
        const body = ".Checks\n[.review%interactive]\n* [x] Inspect the *dial*.  \n+\n----\n[x] literal\n----\n** [*] Nested\n* Plain\n* [ ]  Close the valve.\n";
        const original = bytes(body);
        const numbered = bytes(body.replace("%interactive", "")
            .replace("* [x] Inspect", ". Done — Inspect")
            .replace("* Plain", ". Plain")
            .replace("* [ ]  Close", ".  To do — Close"));
        const canvas = preview(page);
        const panel = page.getByRole("form", {name: "Convert checklist", exact: true});
        const keep = panel.getByLabel("Keep completion status as text", {exact: true});
        const choose = async (item, kind) => {
            await canvas.getByText(item, {exact: true}).click();
            await page.getByTitle(kind, {exact: true}).click();
            await panel.waitFor();
            assert(await keep.isChecked());
            assert.match(await panel.innerText(), /1 of 2/);
        };
        await open(page, "convert-nested-checklist", original, title);
        await choose("Plain", "Numbered list");
        await page.keyboard.press("Escape");
        await panel.waitFor({state: "hidden"});
        assertSaved("cancel without changing any completion status", original, await save(page));
        await choose("Plain", "Numbered list");
        await panel.getByRole("button", {name: "Convert to steps", exact: true}).click();
        await panel.waitFor({state: "hidden"});
        const saved = await save(page);
        assertSaved("convert only the parent list and retain task status as text", numbered, saved);
        await canvas.locator(".olist.review .ulist.checklist").waitFor();
        assert.equal(await canvas.locator(".olist.review li > p strong").textContent(), "dial");
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("return every original checkbox and the interactive option", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        assertSaved("redo checklist conversion", saved, await save(page));
        await open(page, "reopen-checklist-steps", saved, title);
        await canvas.locator(".olist.review .ulist.checklist").waitFor();
        if (publishedPages) {
            const text = (await publishedPages(page)).join("\n");
            assert.match(text, /Done\s*—\s*Inspect the dial\.[\s\S]*Nested[\s\S]*Plain[\s\S]*To do\s*—\s*Close the valve\./);
        }
        const simple = bytes("* [x] First\n* Second\n* [ ] Last\n");
        await open(page, "convert-simple-checklist", simple, title);
        await choose("Second", "Bulleted list");
        await keep.uncheck();
        await panel.getByText(/removes the checkboxes and completion status/).waitFor();
        await panel.getByRole("button", {name: "Convert to bullets", exact: true}).click();
        await panel.waitFor({state: "hidden"});
        assertSaved("remove status only by explicit choice", bytes("* First\n* Second\n* Last\n"), await save(page));
        assert.equal(await canvas.locator("ul > li").count(), 3);
        assert.equal(await canvas.locator(".checklist").count(), 0);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("restore discarded status in one Undo", simple, await save(page));
        assert.equal(await page.locator("textarea.source").isVisible(), false);
    }

    async function convertWrappedList(page) {
        const heading = "Instrument checks";
        const body = "We'll start\n* Inspect the *dial* +\n  and record the result.\n* Last\n\nAfter the list.\n";
        const format = s => documentBytes(heading, "", s, "crlf");
        const original = format("* " + body);
        const numbered = format(". " + body.replaceAll("\n* ", "\n. "));
        await open(page, "change-list-type", original, heading);
        const canvas = preview(page);
        await canvas.getByText("Last", {exact: true}).click();
        await page.getByTitle("Numbered list", {exact: true}).click();
        await canvas.locator("ol > li").nth(2).waitFor();
        const saved = await save(page);
        assertSaved("convert all siblings and retain wrapped text", numbered, saved);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo list conversion", original, await save(page));
        await open(page, "reopen-converted-list", saved, heading);
        await canvas.locator("ol > li").nth(1).locator("strong").click();
        await page.getByTitle("Bulleted list", {exact: true}).click();
        assertSaved("convert to bullets", original, await save(page));
        await canvas.getByText("Last", {exact: true}).click();
        await page.getByTitle("Bulleted list", {exact: true}).click();
        assertSaved("toggle off the bullets", format(body.replaceAll("\n* ", "\n\n")), await save(page));
        assert.equal(await canvas.locator(".paragraph p").count(), 4);
        if (publishedPages) assert.match((await publishedPages(page)).join("\n"), /Inspect the dial\s+and record the result\./);
    }

    async function splitWrappedItem(page, ordered) {
        const heading = ordered ? "Ordered item with hard breaks" : "Wrapped list items";
        const body = ordered
            ? "[start=3]\n3. Inspect *the gauge* +\n  then check split point +\n  and record the result.\n.. Existing child\n4. Existing sibling\n\nLater.\n"
            : "* We'll inspect *the gauge*\n  then check split point\n  and record the result.\n** Existing child\n* Existing sibling\n\nLater.\n";
        const original = documentBytes(heading, "", body, "crlf");
        const split = ordered
            ? "[start=3]\n3. Inspect *the gauge* +\n  then check split\n.. Existing child\n4. point +\n  and record the result.\n5. Existing sibling\n\nLater.\n"
            : "* We'll inspect *the gauge*\n  then check split\n** Existing child\n* point\n  and record the result.\n* Existing sibling\n\nLater.\n";
        const expected = documentBytes(heading, "", split, "crlf");
        await open(page, "split-wrapped-list", original, heading);
        const canvas = preview(page);
        const list = canvas.locator(ordered ? ".olist > ol" : ".ulist > ul").first();
        const items = list.locator(":scope > li > p");
        assert(await selectText(items.first(), "split", false));
        await page.keyboard.press("Enter");
        await items.nth(1).getByText("point", { exact: false }).waitFor();
        assert(await items.nth(1).evaluate((item) => item.ownerDocument.activeElement === item), "the caret should move into the new sibling");
        const edited = await save(page);
        assertSaved("one split across a wrapped item", expected, edited);
        const verify = async () => {
            assert.equal(await items.count(), 3);
            assert.equal(await items.first().locator("strong").textContent(), "the gauge");
            assert.match((await items.nth(1).innerText()).replace(/\s+/g, " "), /^point and record the result\.$/);
            if (ordered) {
                assert.equal(await list.getAttribute("start"), "3");
                assert.equal(await items.nth(1).locator("br").count(), 1);
            }
            await list.locator(":scope > li").first().getByText("Existing child", { exact: true }).waitFor();
            await canvas.getByText("Later.", { exact: true }).waitFor();
        };
        await verify();
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the entire wrapped split", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        assertSaved("redo the wrapped split", expected, await save(page));
        await open(page, "reopen-split-wrapped-list", edited, heading);
        await verify();
    }

    async function editMixedNumbering(page) {
        const heading = "Numbering in a mixed list";
        const top = { style: "arabic", marker: "decimal", item: "Review the installation", start: 7, changedStart: 11 };
        const nested = [
            { style: "decimal", marker: "decimal-leading-zero", item: "Record the depth", start: 4 },
            { style: "loweralpha", marker: "lower-alpha", item: "Inspect the fastener", start: 3 },
            { style: "upperalpha", marker: "upper-alpha", item: "Remove the cover", start: 5 },
            { style: "lowerroman", marker: "lower-roman", item: "Read the gauge", start: 6 },
            { style: "upperroman", marker: "upper-roman", item: "Check the valve", start: 8 },
            { style: "lowergreek", marker: "lower-greek", item: "Record the results", start: 9 },
        ];
        const body = [
            `[start=${top.start},role=reference]`,
            `. ${top.item}`,
            "* Preserve this bullet",
            "* Keep the warning",
            ...nested.flatMap(({item, start}) => [
                `. Section for ${item.toLowerCase()}`,
                `[start=${start}]`,
                `.. ${item}`,
                `.. Finish ${item.toLowerCase()}`,
            ]),
            "",
            "Keep this paragraph.",
            "",
        ].join("\n");
        const original = documentBytes(heading, "", body, "crlf");
        await open(page, "mixed-list-numbering", original, heading);
        const canvas = preview(page);
        const form = page.getByRole("form", { name: "List properties", exact: true });
        const style = form.getByLabel("Marker style", { exact: true });
        const start = form.getByLabel("Start at", { exact: true });
        const reverse = form.getByLabel("Count down", { exact: true });
        const selections = [top, ...nested];
        const verify = async ({item, marker, start, changedStart}) => {
            const label = canvas.getByText(item, { exact: true });
            const list = label.locator("xpath=ancestor::ol[1]");
            const actual = await list.evaluate((element) => ({
                marker: element.ownerDocument.defaultView.getComputedStyle(element).listStyleType,
                start: element.start,
                reversed: element.reversed,
            }));
            assert.deepEqual(actual, { marker, start: changedStart ?? start, reversed: true }, item);
        };

        let beforeLast;
        for (const [index, choice] of selections.entries()) {
            if (index === selections.length - 1) beforeLast = await save(page);
            await canvas.getByText(choice.item, { exact: true }).click();
            await page.getByRole("button", { name: "List properties", exact: true }).click();
            await form.waitFor();
            assert.equal(await start.inputValue(), String(choice.start));
            await style.selectOption(choice.style);
            if (choice.changedStart) await start.fill(String(choice.changedStart));
            await reverse.check();
            await form.getByRole("button", { name: "Apply list properties", exact: true }).click();
            await form.waitFor({ state: "hidden" });
            await verify(choice);
        }
        const styled = await save(page);
        const withoutAttributes = (source) => source.toString().split("\r\n")
            .filter((line) => !line.startsWith("[")).join("\r\n");
        assert.equal(withoutAttributes(styled), withoutAttributes(original));
        assert.match(styled.toString(), /role=reference/);
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo only the last numbering change", beforeLast, await save(page));
        const finalList = canvas.getByText(nested.at(-1).item, { exact: true }).locator("xpath=ancestor::ol[1]");
        assert.equal(await finalList.getAttribute("reversed"), null);
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        assertSaved("redo the last numbering change", styled, await save(page));

        await open(page, "reopen-mixed-list-numbering", styled, heading);
        for (const choice of selections) await verify(choice);
        await canvas.locator("ol li ul li").getByText("Preserve this bullet", { exact: true }).waitFor();
        await canvas.getByText("Keep this paragraph.", { exact: true }).waitFor();
    }

    async function editFiguresAfterMetadata(page) {
        const heading = "Instrument setup";
        const picture = "image::data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAGCAIAAABxZ0isAAAAEUlEQVR4nGMQ852EFTEMpAQAX2kt8fDq9f8AAAAASUVORK5CYII=";
        const body = [
            ".Earlier caption", "", ".The scale", picture + "[Scale,8,6]", "",
            ".Prepare the dial", "", "[start=7]", ". Set the dial.", "+", picture + "[Dial,8,6]",
            "+", "[NOTE]", "Leave this setting.", "",
            ". Start the reading. +", "[IMPORTANT] ", "Check the gauge. ", "+", "Try again. ",
            "..Use the scale.", "+", picture + "[Gauge,8,6]", "", ". Finish.", "",
        ].join("\n");
        const doc = text => documentBytes(heading, "", text, "crlf");
        const canvas = preview(page);
        const items = canvas.locator(".olist ol[start='7'] > li");
        await open(page, "separated-list-metadata", doc(body), heading);
        const verify = async () => {
            await canvas.locator(".imageblock .title").filter({hasText: "The scale"}).waitFor();
            assert.equal(await items.count(), 3);
            await items.first().locator(":scope > .admonitionblock.note").getByText("Leave this setting.").waitFor();
            await items.nth(1).locator(":scope > .admonitionblock.important").getByText("Check the gauge.").waitFor();
            await items.nth(1).locator(":scope > .paragraph").getByText("Try again.").waitFor();
            assert.doesNotMatch(await canvas.locator("#content").innerText(), /image::|Earlier caption/);
        };
        await verify();
        const form = page.getByRole("form", {name: "Edit image", exact: true});
        let current = body;
        for (const [owner, label] of [[canvas, "Scale"], [items.first(), "Dial"], [items.nth(1), "Gauge"]]) {
            await owner.getByRole("img", {name: label, exact: true}).hover();
            await canvas.getByRole("button", {name: "Edit image", exact: true}).click();
            const field = form.getByLabel("Description", {exact: true});
            assert.equal(await field.inputValue(), label);
            await field.fill(label + " detail");
            await form.getByRole("button", {name: "Apply image changes", exact: true}).click();
            current = current.replace("[" + label + ",", "[" + label + " detail,");
            assertSaved("edit only " + label + " and preserve all metadata and continuations", doc(current), await save(page));
        }
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo only the final image edit", doc(current.replace("[Gauge detail,", "[Gauge,")), await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        const saved = await save(page);
        assertSaved("redo the final image edit", doc(current), saved);
        await open(page, "reopen-separated-list-metadata", saved, heading);
        await verify();
        await items.nth(1).getByRole("img", {name: "Gauge detail", exact: true}).waitFor();
        if (publishedPages) {
            const printed = (await publishedPages(page)).join("\n");
            assert.match(printed, /The scale[\s\S]*Set the dial\.[\s\S]*Check the gauge\.[\s\S]*Try again\.[\s\S]*Finish\./);
            assert.doesNotMatch(printed, /image::|Earlier caption/);
        }
    }

    async function attachChildList(page) {
        const title = "Preflight checks";
        const canvas = preview(page);
        const form = page.getByRole("form", {name: "Insert block", exact: true});
        for (const [type, marker, child, tag] of [
            ["Checklist", "*", "** [ ]", "ul"],
            ["Numbered list", ".", "..", "ol"],
        ]) {
            const draft = parts => documentBytes(title, "", [
                marker + " Start", ...parts, marker + " Finish", "", "Outside.", "",
            ].join("\n"), "crlf");
            const original = draft([]);
            const list = ["+", ".Readings", child + " Left dial", child + " Right dial"];
            await open(page, "child-list-" + tag, original, title);
            await canvas.getByText("Start", {exact: true}).click();
            await page.getByRole("button", {name: "Insert in list item…", exact: true}).click();
            await form.getByLabel("Block type", {exact: true}).selectOption({label: type});
            await form.getByLabel("Title", {exact: true}).fill("Readings");
            await form.getByLabel("Items, one per line", {exact: true}).fill("Left dial\nRight dial");
            await form.getByRole("button", {name: "Insert", exact: true}).click();
            await form.waitFor({state: "hidden"});
            const saved = await save(page);
            assertSaved("attach " + type + " to its parent", draft(list), saved);
            const owner = canvas.locator(tag).first().locator(":scope > li").first();
            const nested = owner.locator(tag + " > li > p");
            await owner.getByText("Readings", {exact: true}).waitFor();
            assert.equal(await nested.count(), 2);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo " + type + " insertion", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo " + type + " insertion", saved, await save(page));
            await open(page, "reopen-child-list-" + tag, saved, title);
            if (publishedPages) {
                assert.match((await publishedPages(page)).join("\n"),
                    /Start[\s\S]*Readings[\s\S]*Left dial[\s\S]*Right dial[\s\S]*Finish[\s\S]*Outside\./);
            }
            const remove = async text => {
                assert(await selectText(nested.first(), text, false));
                await page.getByRole("button", {name: "Delete item", exact: true}).click();
            };
            await remove("Left dial");
            assertSaved("retain title and continuation until the last child", draft([list[0], list[1], list[3]]), await save(page));
            await remove("Right dial");
            assertSaved("remove the remaining title and connector only", original, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        }
    }

    async function attachToNestedTask(page) {
        const heading = "Inspection steps";
        const task = "* [ ] Review the display  ";
        const child = "** Check the scale";
        const neighbor = "* [ ] Keep this step";
        const tip = "+\n.Inspection advice\n[TIP]\n====\nUse the blue scale.\n====";
        const listing = "+\n.Test result\n----\nReading preserved\n----";
        const draft = rows => documentBytes(heading, "", [". Prepare the meter", ...rows,
            ". Finish the report", "", "Outside.", ""].join("\n"), "crlf");
        const original = draft([task, child, neighbor]);
        const withTip = draft([task, tip, child, neighbor]);
        const both = draft([task, tip, listing, child, neighbor]);
        await open(page, "nested-attachment-owner", original, heading);
        const canvas = preview(page);
        const owner = canvas.locator(".olist li > .ulist.checklist > ul > li").filter({hasText: "Review the display"});
        const label = owner.locator(":scope > p").first();
        const form = page.getByRole("form", {name: "Insert block", exact: true});
        const attach = async (kind, title, field, content) => {
            await label.click();
            await page.getByRole("button", {name: "Insert in list item…", exact: true}).click();
            await form.getByLabel("Block type", {exact: true}).selectOption({label: kind});
            await form.getByLabel("Title", {exact: true}).fill(title);
            await form.getByLabel(field, {exact: true}).fill(content);
            await form.getByRole("button", {name: "Insert", exact: true}).click();
            await form.waitFor({state: "hidden"});
        };
        const verify = async () => {
            await owner.locator(":scope > .admonitionblock.tip").getByText("Use the blue scale.", {exact: true}).waitFor();
            await owner.locator(":scope > .listingblock").getByText("Reading preserved", {exact: true}).waitFor();
            await owner.locator(":scope > .ulist").getByText("Check the scale", {exact: true}).waitFor();
        };
        await attach("Tip", "Inspection advice", "Text", "Use the blue scale.");
        assertSaved("the tip belongs to the task, before its deeper list", withTip, await save(page));
        await attach("Listing", "Test result", "Code or text", "Reading preserved");
        await verify();
        assertSaved("both blocks belong to the same nested task", both, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo only the second attachment", withTip, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await label.click();
        await page.getByRole("button", {name: "Move item down", exact: true}).click();
        const moved = await save(page);
        assertSaved("the task, both attachments and its child move together", draft([neighbor, task, tip, listing, child]), moved);
        await open(page, "reopen-nested-attachment-owner", moved, heading);
        await verify();
        assertSaved("reopen the moved task without rewriting its neighbors", moved, await save(page));
        if (publishedPages) {
            const printed = (await publishedPages(page)).join("\n");
            assert.match(printed, /Keep this step[\s\S]*Review the display[\s\S]*Use the blue scale\.[\s\S]*Reading preserved[\s\S]*Check the scale[\s\S]*Finish the report/);
        }
    }

    async function editNestedTask(page) {
        const heading = "Nested task attachments";
        const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIW2P4z8DwHwAFgAI/ScLttAAAAABJRU5ErkJggg==";
        const picture = `+\n.Meter map\nimage::data:image/png;base64,${png}[Process map]`;
        const table = "+\n.Expected readings\n[cols=2*]\n|===\n| Result | Detail\n|===";
        const task = `* [ ] Review the meter\n${picture}\n${table}`;
        const adjacent = "* [x] Preserve neighbor";
        const document = (rows) => documentBytes(heading, "", `. Assemble the meter\n${rows}\n. Following parent\n\nOutside.\n`, "crlf");
        const original = document(`${task}\n${adjacent}`);
        await open(page, "task-with-attachments", original, heading);
        const canvas = preview(page);
        const checklist = canvas.locator(".olist li > .ulist.checklist > ul");
        const review = checklist.getByText("Review the meter");
        const owner = checklist.locator(":scope > li").filter({ hasText: "Review the meter" });
        assert(await selectText(review, "Review", true), "a task with attachments must remain editable");
        await page.keyboard.insertText("Inspect");
        assertSaved("edit the task label and preserve its checkbox and attachments", document(`${task.replace("Review", "Inspect")}\n${adjacent}`), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the task label edit", original, await save(page));

        await review.click();
        await page.getByTitle("Mark this task done", { exact: true }).click();
        const completedTask = task.replace("* [ ]", "* [x]");
        assertSaved("complete a nested task without changing its attachments", document(`${completedTask}\n${adjacent}`), await save(page));

        await review.click();
        await page.getByRole("button", { name: "Move item down", exact: true }).click();
        const moved = document(`${adjacent}\n${completedTask}`);
        assertSaved("move a task with both attachments", moved, await save(page));
        await owner.getByRole("img", { name: "Process map", exact: true }).waitFor();
        await owner.locator("table").getByText("Detail", { exact: true }).waitFor();

        await owner.getByRole("img", { name: "Process map", exact: true }).click();
        await page.getByRole("button", { name: "Remove", exact: true }).click();
        const withoutImage = document(`${adjacent}\n${completedTask.replace(`${picture}\n`, "")}`);
        assertSaved("delete only the continued image and its connector", withoutImage, await save(page));
        await owner.locator("table").getByText("Detail", { exact: true }).waitFor();
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the image removal", moved, await save(page));

        await owner.locator("table").getByText("Detail", { exact: true }).click();
        await page.getByRole("button", { name: "Delete table", exact: true }).click();
        const withoutTable = document(`${adjacent}\n${completedTask.replace(`\n${table}`, "")}`);
        assertSaved("delete only the continued table and its connector", withoutTable, await save(page));
        await owner.getByRole("img", { name: "Process map", exact: true }).waitFor();
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the table removal", moved, await save(page));

        await review.click();
        await page.getByRole("button", { name: "Delete item", exact: true }).click();
        assertSaved("delete a whole task subtree", document(adjacent), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo deleting a nested task subtree", moved, await save(page));
        await open(page, "reopen-task-with-attachments", moved, heading);
        await owner.getByRole("img", { name: "Process map", exact: true }).waitFor();
        await owner.locator("table").getByText("Detail", { exact: true }).waitFor();
        await checklist.getByText("Preserve neighbor").waitFor();
        await canvas.getByText("Following parent", { exact: true }).waitFor();
        if (publishedPages) {
            const published = (await publishedPages(page)).join("\n");
            assert.match(published, /Preserve neighbor[\s\S]*Review the meter[\s\S]*Meter map[\s\S]*Expected readings[\s\S]*Result\s+Detail/);
        }
    }

    async function clickInteractiveChecklist(page) {
        const heading = "Interactive checklist";
        const body = ". Inspect this equipment\n[%interactive]\n* [ ] Review the *meter* in link:guide.html[the guide]\n+\n.Checklist evidence\n----\nReadings preserved\n----\n* [*] Confirm the wiring\n* [x] Record the values\n* Keep this note\n. Follow another step\n\nOutside.\n";
        const document = (text) => documentBytes(heading, "", text, "crlf");
        await open(page, "interactive-checklist", document(body), heading);
        const canvas = preview(page);
        const items = canvas.locator(".olist li > .ulist.checklist > ul > li");
        const review = items.filter({ hasText: "Review the meter" });
        const checkbox = (text) => items.filter({ hasText: text }).getByRole("checkbox");
        const meter = checkbox("Review the meter");
        const wiring = checkbox("Confirm the wiring");
        const values = checkbox("Record the values");
        assert.equal(await meter.isChecked(), false);
        assert.equal(await wiring.isChecked(), true);
        assert.equal(await values.isChecked(), true);
        await meter.click();
        const completed = body.replace("* [ ] Review", "* [x] Review");
        assertSaved("clicking a continued task writes only its checkbox", document(completed), await save(page));
        assert.equal(await meter.isChecked(), true);
        assert.equal(await review.locator("strong").textContent(), "meter");
        assert.equal(await meter.getAttribute("aria-label"), "Review the meter in the guide");
        assert.equal(await review.getByRole("link", { name: "the guide" }).getAttribute("href"), "guide.html");
        await review.getByText("Readings preserved", { exact: true }).waitFor();

        await wiring.click();
        const unchecked = completed.replace("* [*] Confirm", "* [ ] Confirm");
        assertSaved("uncheck a task imported with the asterisk spelling", document(unchecked), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the pointer toggle and restore the original spelling", document(completed), await save(page));
        assert.equal(await wiring.isChecked(), true);

        await values.click();
        const result = completed.replace("* [x] Record", "* [ ] Record");
        const saved = await save(page);
        assertSaved("uncheck a task imported with the x spelling", document(result), saved);
        await open(page, "reopen-interactive-checklist", saved, heading);
        assert.equal(await meter.isChecked(), true);
        assert.equal(await wiring.isChecked(), true);
        assert.equal(await values.isChecked(), false);
        assert.equal(await items.filter({ hasText: "Keep this note" }).getByRole("checkbox").count(), 0);
        await review.getByText("Readings preserved", { exact: true }).waitFor();

        await values.focus();
        await page.keyboard.press("Space");
        assert(await values.evaluate((element) => element.ownerDocument.activeElement === element));
        assertSaved("toggle the checkbox with Space after reopening", document(completed), await save(page));
        assert.equal(await values.isChecked(), true);
    }

    async function authorInteractiveChecklist(page) {
        const heading = "Author a checklist";
        const canvas = preview(page);
        await page.getByRole("button", { name: "New document", exact: true }).click();
        const settings = page.getByRole("form", { name: "Document settings", exact: true });
        await settings.getByRole("textbox", { name: "Title", exact: true }).fill(heading);
        await settings.getByRole("button", { name: "Create document", exact: true }).click();
        await canvas.getByRole("heading", { name: heading, exact: true }).waitFor();
        await page.keyboard.insertText("Confirm the wiring");
        await page.getByTitle("Bulleted list", { exact: true }).click();
        await page.keyboard.press("End");
        await page.keyboard.press("Enter");
        await page.keyboard.insertText("Keep this note");
        const task = canvas.locator(".ulist > ul > li").filter({ hasText: "Confirm the wiring" });
        await task.locator("p").click();
        await page.getByRole("button", { name: "Task", exact: true }).click();
        const staticList = await save(page);
        assert.match(staticList.toString(), /\* \[ \] Confirm the wiring\n\* Keep this note/);
        assert.equal(await task.getByRole("checkbox").count(), 0);

        const form = page.getByRole("form", { name: "List properties", exact: true });
        const interactive = form.getByLabel("Clickable checkboxes", { exact: true });
        const editList = async () => {
            await task.locator("p").click();
            await page.getByRole("button", { name: "List properties", exact: true }).click();
            await form.waitFor();
        };
        const apply = () => form.getByRole("button", { name: "Apply list properties", exact: true }).click();
        await editList();
        await interactive.check();
        await apply();
        const interactiveList = Buffer.from(staticList.toString().replace("* [ ] Confirm", "[%interactive]\n* [ ] Confirm"));
        const saved = await save(page);
        assertSaved("publish the new checklist with clickable checkboxes", interactiveList, saved);
        assert.equal(await task.getByRole("checkbox").isChecked(), false);

        await open(page, "reopen-authored-interactive-checklist", saved, heading);
        await editList();
        assert.equal(await interactive.isChecked(), true);
        await interactive.uncheck();
        await apply();
        assertSaved("turn off interactive checkboxes without changing tasks", staticList, await save(page));
        assert.equal(await task.getByRole("checkbox").count(), 0);
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the list option change", interactiveList, await save(page));
        assert.equal(await task.getByRole("checkbox").isChecked(), false);
    }
}
