import assert from "node:assert/strict";

export function commentWorkflows({open, preview, save, documentBytes, assertSaved, publishedPages}) {
    return [{
        id: "place-review-notes-before-a-block-and-after-a-list-label",
        async run(page) {
            const title = "Calibration notes";
            const body = "Intro.\n\n[#check]\n.Readings\nUse the dial.\n\n* Start\n** Check the dial.\n+\nRecord the result.\n** Store the reading.\n* End\n";
            const bytes = content => documentBytes(title, "", content, "crlf");
            const original = bytes(body);
            const canvas = preview(page);
            const form = page.getByRole("form", {name: "Review comments", exact: true});
            const review = () => page.getByRole("button", {name: "Review comments…", exact: true}).click();
            const text = form.getByLabel("Comment text", {exact: true});
            const saveNote = async () => {
                await form.getByRole("button", {name: "Save comment", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            await open(page, "additional-note-positions", original, title);
            const baseline = publishedPages ? await publishedPages(page) : null;
            await canvas.getByText("Use the dial.", {exact: true}).click();
            await review();
            await form.getByLabel("Place before this block", {exact: true}).check();
            await text.fill("Verify the illustration.");
            await saveNote();
            const first = body.replace("[#check]", "// Verify the illustration.\n[#check]");
            assertSaved("comment above both block attributes and title", bytes(first), await save(page));
            const selected = canvas.getByText("Check the dial.", {exact: true});
            const attached = canvas.getByText("Record the result.", {exact: true});
            await selected.click();
            const geometry = [await selected.boundingBox(), await attached.boundingBox()];
            await review();
            await form.getByText("After this list item’s text", {exact: true}).waitFor();
            assert.deepEqual([await selected.boundingBox(), await attached.boundingBox()], geometry);
            await form.getByLabel("Comment style", {exact: true}).selectOption("block");
            await text.fill("Confirm the unit.\nOnly for reviewers.");
            await saveNote();
            const second = first.replace("** Check the dial.\n", "** Check the dial.\n+\n////\nConfirm the unit.\nOnly for reviewers.\n////\n");
            const saved = await save(page);
            assertSaved("keep the nested note separate from the existing attachment", bytes(second), saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the second note", bytes(first), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("restore the block note", saved, await save(page));
            await open(page, "reopen-additional-note-positions", saved, title);
            if (publishedPages) assert.deepEqual(await publishedPages(page), baseline);
            await review();
            await form.getByRole("button", {name: "Confirm the unit.", exact: true}).click();
            await text.fill("Discard.");
            await text.press("Escape");
            assertSaved("escape keeps both notes", saved, await save(page));
            for (const [label, expected] of [["Confirm the unit.", bytes(first)], ["Verify the illustration.", original]]) {
                await review();
                await form.getByRole("button", {name: label, exact: true}).click();
                await form.getByRole("button", {name: "Delete comment", exact: true}).click();
                assertSaved("delete only the selected note", expected, await save(page));
            }
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "review-line-and-block-comments",
        async run(page) {
            const heading = "Equipment review notes";
            const body = [
                "First visible paragraph.", "", "//  Original single comment", "",
                "/////", "Original block comment", "// This text belongs to the block", "/////", "",
                "[comment]", "--", "An open comment stays hidden.", "--", "",
                "[comment]", "A paragraph comment stays hidden.", "",
                "[source,text]", "----", "// Example code stays visible", "----", "",
                "// tag::example[]", "Second visible paragraph.", "// end::example[]", "",
            ].join("\n");
            const original = documentBytes(heading, "", body, "crlf");
            const sourceHidden = () => page.locator("textarea.source").isVisible();
            await open(page, "review-comments", original, heading);
            const canvas = preview(page);
            const first = canvas.getByText("First visible paragraph.", {exact: true});
            const second = canvas.getByText("Second visible paragraph.", {exact: true});
            const review = () => page.getByRole("button", {name: "Review comments…", exact: true}).click();
            const form = page.getByRole("form", {name: "Review comments", exact: true});
            const text = form.getByLabel("Comment text", {exact: true});
            const saveComment = () => form.getByRole("button", {name: "Save comment", exact: true}).click();
            const choose = summary => form.getByRole("button", {name: new RegExp(summary)}).click();

            await first.click();
            const before = await first.boundingBox();
            await review();
            assert.deepEqual(await first.boundingBox(), before, "Review must leave the page in place");
            assert.equal(await form.getByRole("button", {name: /Example code|tag::|end::/}).count(), 0);
            assert.equal(await form.getByRole("button", {name: /An open comment/}).count(), 1);
            assert.equal(await form.getByRole("button", {name: /A paragraph comment/}).count(), 1);
            await choose("Original single comment");
            await text.fill("Confirm the clearance.");
            await saveComment();
            let expected = body.replace("Original single comment", "Confirm the clearance.");
            assertSaved("edit line comment in place", documentBytes(heading, "", expected, "crlf"), await save(page));

            await review();
            await choose("Original block comment");
            assert.equal(await text.inputValue(), "Original block comment\n// This text belongs to the block");
            await text.fill("Check clearances.\n\nReview the illustration.");
            await saveComment();
            expected = expected.replace("Original block comment\n// This text belongs to the block", "Check clearances.\n\nReview the illustration.");
            assertSaved("edit block and preserve the original fence", documentBytes(heading, "", expected, "crlf"), await save(page));

            await review();
            await choose("An open comment stays hidden");
            await text.fill("Open review note.\nSecond line.");
            await saveComment();
            expected = expected.replace("An open comment stays hidden.", "Open review note.\nSecond line.");
            assertSaved("preserve the styled open comment", documentBytes(heading, "", expected, "crlf"), await save(page));

            await review();
            await choose("A paragraph comment stays hidden");
            await text.fill("Paragraph note updated.\nKeep this note private.");
            await saveComment();
            expected = expected.replace("A paragraph comment stays hidden.", "Paragraph note updated.\nKeep this note private.");
            assertSaved("preserve the styled paragraph comment", documentBytes(heading, "", expected, "crlf"), await save(page));

            await second.click();
            await review();
            await form.getByLabel("Comment style", {exact: true}).selectOption("line");
            await text.fill("The writer can leave a private note.");
            await saveComment();
            expected = expected.replace("// end::example[]\n", "// The writer can leave a private note.\n// end::example[]\n");
            const withNote = documentBytes(heading, "", expected, "crlf");
            assertSaved("add line comment after the selected paragraph", withNote, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire comment insertion", documentBytes(heading, "", expected.replace("// The writer can leave a private note.\n", ""), "crlf"), await save(page));

            await open(page, "reopen-review-comments", withNote, heading);
            await review();
            await choose("The writer can leave a private note");
            await text.fill("These changes will be discarded.");
            await text.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape leaves the saved comment intact", withNote, await save(page));

            await review();
            await choose("Check clearances");
            await form.getByRole("button", {name: "Delete comment", exact: true}).click();
            expected = expected.replace("/////\nCheck clearances.\n\nReview the illustration.\n/////\n", "");
            assertSaved("remove exactly one comment range", documentBytes(heading, "", expected, "crlf"), await save(page));

            await first.click();
            await review();
            await form.getByLabel("Comment style", {exact: true}).selectOption("block");
            await text.fill("Another writer note.\n\nA second line of planning.");
            await saveComment();
            const saved = await save(page);
            assert.match(saved.toString(), /\r\n\/{4}\r\nAnother writer note\.\r\n\r\nA second line of planning\.\r\n\/{4}\r\n/);
            assert.equal(await canvas.getByText("Another writer note.").count(), 0);
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /First visible paragraph\./);
                assert.match(printed, /Example code stays visible/);
                assert.doesNotMatch(printed, /writer note|private note|Confirm the clearance|Paragraph note updated|Open review note/);
            }
            assert.equal(await sourceHidden(), false);
        },
    }, {
        id: "review-comments-inside-a-compound-list-attachment",
        async run(page) {
            const heading = "Equipment procedure review";
            const body = [
                "* Verify instrument readiness.", "+", ".Calibration checklist", "====",
                "Confirm the first setting.", "", "Confirm the second setting.", "====",
                "+", "Record the completed checks.", "* Return the instrument.", "",
            ].join("\n");
            const bytes = text => documentBytes(heading, "", text, "crlf");
            const canvas = preview(page);
            const first = canvas.getByText("Confirm the first setting.", {exact: true});
            const attached = canvas.getByText("Record the completed checks.", {exact: true});
            const review = () => page.getByRole("button", {name: "Review comments…", exact: true}).click();
            const form = page.getByRole("form", {name: "Review comments", exact: true});
            const text = form.getByLabel("Comment text", {exact: true});
            const submit = () => form.getByRole("button", {name: "Save comment", exact: true}).click();
            const checkOwner = async () => {
                const list = canvas.locator("div.ulist li").filter({hasText: "Verify instrument readiness."});
                await list.getByText("Confirm the second setting.", {exact: true}).waitFor();
                await list.getByText("Record the completed checks.", {exact: true}).waitFor();
            };

            await open(page, "review-nested-compound-comments", bytes(body), heading);
            const publishedOriginal = publishedPages ? await publishedPages(page) : null;
            await first.click();
            const geometry = [await first.boundingBox(), await attached.boundingBox()];
            await review();
            await form.getByText("After the paragraph inside the block", {exact: true}).waitFor();
            assert.deepEqual([await first.boundingBox(), await attached.boundingBox()], geometry);
            await text.fill("Confirm the draft value.");
            await submit();
            await form.waitFor({state: "hidden"});
            let expected = body.replace("Confirm the first setting.\n", "Confirm the first setting.\n// Confirm the draft value.\n");
            assertSaved("add a line comment inside both the list item and compound block", bytes(expected), await save(page));
            await checkOwner();
            if (publishedPages) assert.deepEqual(await publishedPages(page), publishedOriginal);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the nested line note", bytes(body), await save(page));

            await first.click();
            await review();
            await form.getByLabel("Comment style", {exact: true}).selectOption("block");
            await text.fill("Review the draft values.\n\nCheck the procedure owner.");
            await submit();
            await form.waitFor({state: "hidden"});
            expected = body.replace("Confirm the first setting.\n", "Confirm the first setting.\n\n////\nReview the draft values.\n\nCheck the procedure owner.\n////\n");
            assertSaved("add a delimited comment without moving either attachment", bytes(expected), await save(page));
            await checkOwner();
            await open(page, "reopen-nested-compound-comment", bytes(expected), heading);
            await checkOwner();
            await review();
            await form.getByRole("button", {name: "Review the draft values.", exact: true}).click();
            await text.fill("Discard this attempt.");
            await text.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("escape only cancels the draft change", bytes(expected), await save(page));
            await review();
            await form.getByRole("button", {name: "Review the draft values.", exact: true}).click();
            await text.fill("Recheck with the next draft.\nKeep this discussion private.");
            await submit();
            expected = expected.replace("Review the draft values.\n\nCheck the procedure owner.", "Recheck with the next draft.\nKeep this discussion private.");
            assertSaved("edit a reopened nested note in place", bytes(expected), await save(page));
            await checkOwner();
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (publishedPages) {
                const pages = await publishedPages(page);
                assert.deepEqual(pages, publishedOriginal);
                const printed = pages.join("\n");
                assert.match(printed, /Verify instrument readiness\.[\s\S]*Confirm the first setting\.[\s\S]*Confirm the second setting\.[\s\S]*Record the completed checks\.[\s\S]*Return the instrument\./);
                assert.doesNotMatch(printed, /draft values|procedure owner|Discard this attempt|next draft|discussion private/);
            }
        },
    }, {
        id: "review-comments-between-nested-list-attachments",
        async run(page) {
            const heading = "Attached review notes";
            const body = [
                "* Inspect the instrument.", "** Test the display.", "+", "Read the first attachment.",
                "+", "Read the second attachment.", "** Check the reset switch.", "* Put the instrument away.", "",
            ].join("\n");
            const bytes = text => documentBytes(heading, "", text, "crlf");
            const withNote = note => body.replace("Read the first attachment.\n", `Read the first attachment.\n${note}`);
            const canvas = preview(page);
            const first = canvas.getByText("Read the first attachment.", {exact: true});
            const second = canvas.getByText("Read the second attachment.", {exact: true});
            const review = () => page.getByRole("button", {name: "Review comments…", exact: true}).click();
            const form = page.getByRole("form", {name: "Review comments", exact: true});
            const text = form.getByLabel("Comment text", {exact: true});
            const submit = async () => {
                await form.getByRole("button", {name: "Save comment", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const checkOwners = async () => {
                const nestedItem = canvas.locator("div.ulist li > div.ulist > ul > li")
                    .filter({hasText: "Test the display."});
                await nestedItem.getByText("Read the first attachment.", {exact: true}).waitFor();
                await nestedItem.getByText("Read the second attachment.", {exact: true}).waitFor();
                assert.equal(await nestedItem.getByText("Check the reset switch.", {exact: true}).count(), 0);
            };

            await open(page, "review-between-nested-attachments", bytes(body), heading);
            const originalPages = publishedPages ? await publishedPages(page) : null;
            await first.click();
            const geometry = [await first.boundingBox(), await second.boundingBox()];
            await review();
            await form.getByText("Between this list attachment and the next", {exact: true}).waitFor();
            assert.deepEqual([await first.boundingBox(), await second.boundingBox()], geometry);
            await text.fill("Check the draft value.");
            await submit();
            assertSaved("insert a line note without an extra continuation", bytes(withNote("// Check the draft value.\n")), await save(page));
            await checkOwners();
            if (publishedPages) assert.deepEqual(await publishedPages(page), originalPages);
            await undo();
            assertSaved("restore both original attachments on Undo", bytes(body), await save(page));

            await first.click();
            await review();
            await form.getByLabel("Comment style", {exact: true}).selectOption("block");
            await text.fill("This draft line is hidden.\n\nKeep this discussion private.");
            await submit();
            const originalNote = "+\n////\nThis draft line is hidden.\n\nKeep this discussion private.\n////\n";
            assertSaved("generate one continuation for the delimited note", bytes(withNote(originalNote)), await save(page));
            await open(page, "reopen-between-nested-attachments", bytes(withNote(originalNote)), heading);
            await checkOwners();
            await review();
            await form.getByRole("button", {name: "This draft line is hidden.", exact: true}).click();
            await text.fill("Discard this change.");
            await text.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel the note edit after reopening", bytes(withNote(originalNote)), await save(page));

            await review();
            await form.getByRole("button", {name: "This draft line is hidden.", exact: true}).click();
            await text.fill("Keep this updated review private.\nVerify the preferred value.");
            await submit();
            const editedNote = "+\n////\nKeep this updated review private.\nVerify the preferred value.\n////\n";
            assertSaved("edit the delimited note without moving either connector", bytes(withNote(editedNote)), await save(page));
            await checkOwners();
            if (publishedPages) assert.deepEqual(await publishedPages(page), originalPages);

            await review();
            await form.getByRole("button", {name: "Keep this updated review private.", exact: true}).click();
            await form.getByRole("button", {name: "Delete comment", exact: true}).click();
            await form.waitFor({state: "hidden"});
            assertSaved("delete the note and only its continuation", bytes(body), await save(page));
            await checkOwners();
            await undo();
            assertSaved("undo the entire note deletion", bytes(withNote(editedNote)), await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "preserve-include-markers-in-comments",
        async run(page) {
            const heading = "Tagged draft notes";
            const body = "// tag::chapter[] description\n\nVisible paragraph.\n\n////\n<!-- end::chapter[] -->\n////\n\n// An ordinary draft note\n";
            const original = documentBytes(heading, "", body, "crlf");
            await open(page, "preserve-comment-include-markers", original, heading);
            await page.getByRole("button", {name: "Review comments…", exact: true}).click();
            const form = page.getByRole("form", {name: "Review comments", exact: true});
            const choices = form.getByRole("group", {name: "Existing comments", exact: true});
            const notes = choices.getByRole("button");
            assert.deepEqual(await notes.allTextContents(), ["An ordinary draft note"]);
            await form.getByLabel("Comment text", {exact: true}).fill("Using tag::unexpected[] changes include filtering.");
            await form.getByRole("button", {name: "Save comment", exact: true}).click();
            assert.match(await form.getByRole("alert").textContent(), /include boundary/);
            await form.getByRole("button", {name: "Cancel", exact: true}).click();
            assertSaved("the tagged source stays intact", original, await save(page));
        },
    }];
}
