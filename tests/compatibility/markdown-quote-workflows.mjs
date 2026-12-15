import assert from "node:assert/strict";

export function markdownQuoteWorkflows({open, preview, save, assertSaved, documentBytes, selectText, publishedPages}) {
    return [{
        id: "edit-markdown-blockquote-paragraphs",
        async run(page) {
            const title = "Equipment observations";
            const body = "Keep these opening notes.\n\n> Read the *gauge* and note its value.\n> Continue normally.\n>\n> > Keep _these_ nested instructions.\n>\n> * Record the time.\n> * Save the reading.\n>\n> -- Workshop crew, Shift record\n\nKeep this closing note.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const original = bytes(body);
            await open(page, "markdown-quote-body", original, title);
            const canvas = preview(page);
            const quote = canvas.locator(".quoteblock").first();
            const paragraph = quote.locator(":scope > blockquote > .paragraph p");
            const nested = quote.locator(".quoteblock blockquote .paragraph p");
            await paragraph.locator("strong").getByText("gauge", {exact: true}).waitFor();
            await nested.locator("em").getByText("these", {exact: true}).waitFor();
            assert.equal(await quote.locator(".ulist li").count(), 2);
            assert.equal(await paragraph.getAttribute("contenteditable"), "true");
            assert(await selectText(paragraph, "normally", true));
            await page.keyboard.insertText("safely");
            const edited = bytes(body.replace("normally", "safely"));
            assertSaved("edit the Markdown quote without rewriting its prefixes, nested quote, list or credit", edited, await save(page));
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Read the gauge and note its value\. Continue safely\./);
                assert.match(text, /Keep these nested instructions\.[\s\S]*Record the time\.[\s\S]*Save the reading\.[\s\S]*Workshop crew, Shift record[\s\S]*Keep this closing note\./);
            }
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the Markdown quote edit", original, await save(page));
            await open(page, "markdown-quote-body-reopened", edited, title);
            assert.equal(await paragraph.getAttribute("contenteditable"), "true");
            await nested.locator("em").getByText("these", {exact: true}).waitFor();
            assertSaved("reopen the edited Markdown quotation exactly", edited, await save(page));
        },
    }, {
        id: "insert-and-join-lines-inside-a-markdown-blockquote",
        async run(page) {
            const title = "Quote line breaks";
            const body = "Read the introduction.\n\n> Read the *gauge*, and record the time.\nContinue normally.\n>\n> -- Shift crew, Workshop notes\n\nKeep this closing note.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const original = bytes(body);
            const split = bytes(body.replace("gauge*, and", "gauge*,  +\n> and"));
            const canvas = preview(page);
            const paragraph = canvas.locator(".quoteblock > blockquote > .paragraph p");
            await open(page, "markdown-quote-line-break", original, title);
            assert(await selectText(paragraph, ", ", false));
            await page.keyboard.press("Shift+Enter");
            assert.equal(await paragraph.locator("br").count(), 1);
            assertSaved("add one line with an explicit quote prefix and retain the lazy continuation", split, await save(page));
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Read the gauge,[ \t]*\r?\n[ \t]*and record the time\./);
                assert.match(text, /Continue normally\.[\s\S]*Shift crew, Workshop notes[\s\S]*Keep this closing note\./);
            }
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the quoted line break", original, await save(page));

            await open(page, "markdown-quote-line-break-reopened", split, title);
            assert.equal(await paragraph.getAttribute("contenteditable"), "true");
            assert.equal(await paragraph.locator("br").count(), 1);
            assert(await selectText(paragraph, "and record the time.", true));
            await page.keyboard.press("ArrowLeft");
            await page.keyboard.press("Backspace");
            assert.equal(await paragraph.locator("br").count(), 0);
            assertSaved("remove only the selected line break and its prefix", original, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the quoted line join", split, await save(page));

            assert(await selectText(paragraph, ", ", false));
            await page.keyboard.press("Delete");
            assert.equal(await paragraph.locator("br").count(), 0);
            assertSaved("join the same lines with Delete from before the break", original, await save(page));
        },
    }, {
        id: "keep-editing-neighboring-prose-after-a-markdown-quote-split",
        async run(page) {
            const title = "Quote paragraph offsets";
            const body = "> Read the gauge. Proceed safely.\n>\n> Keep the second quote paragraph.\n\nKeep this closing note.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            await open(page, "markdown-quote-line-neighbors", bytes(body), title);
            const paragraphs = preview(page).locator(".quoteblock > blockquote > .paragraph p");
            assert(await selectText(paragraphs.first(), "Read the gauge. ", false));
            await page.keyboard.press("Enter");
            assert.equal(await paragraphs.first().locator("br").count(), 1);
            assert(await selectText(paragraphs.nth(1), "second", true));
            await page.keyboard.insertText("following");
            const expected = bytes(body.replace("gauge. Proceed", "gauge.  +\n> Proceed").replace("the second", "the following"));
            assertSaved("edit the following quote paragraph after the earlier range grows", expected, await save(page));
        },
    }, {
        id: "keep-generated-markdown-quote-positions-read-only",
        async run(page) {
            const title = "Generated source locations";
            const body = "Duplicate phrase.\n\nifdef::show-quote[> > A nested note.]\n>\n>\n> Duplicate phrase.\n\nKeep this closing note.\n";
            const bytes = text => documentBytes(title, ":show-quote:\n", text, "crlf");
            await open(page, "generated-markdown-quote-source-offsets", bytes(body), title);
            const canvas = preview(page);
            const outside = canvas.locator("#content > .paragraph p").getByText("Duplicate phrase.", {exact: true});
            const quote = canvas.locator(".quoteblock").first();
            const quoted = quote.locator(":scope > blockquote > .paragraph p");
            await quoted.getByText("Duplicate phrase.", {exact: true}).waitFor();
            assert.equal(await quote.getAttribute("data-source-line"), null);
            assert.equal(await quote.locator("blockquote [data-source-line]").count(), 0);
            assert.equal(await quoted.getAttribute("contenteditable"), null);
            assert.equal(await outside.getAttribute("contenteditable"), "true");
            assert(await selectText(outside, "Duplicate", true));
            await page.keyboard.insertText("Revised");
            assertSaved("edit adjacent prose without writing through generated quote coordinates", bytes(body.replace("Duplicate", "Revised")), await save(page));
        },
    }, {
        id: "keep-relative-markdown-quote-locations-out-of-the-document",
        async run(page) {
            const title = "Separate source locations";
            const body = "Duplicate phrase.\n\n[.excerpt]\n> > A first nested note.\n>\n> Duplicate phrase.\n\nKeep this closing note.\n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const canvas = preview(page);
            await open(page, "markdown-quote-source-offsets", bytes(body), title);
            const outside = canvas.locator("#content > .paragraph p").getByText("Duplicate phrase.", {exact: true});
            const quote = canvas.locator(".quoteblock.excerpt");
            const quoted = quote.locator(":scope > blockquote > .paragraph p");
            assert.equal(await outside.getAttribute("contenteditable"), "true");
            assert.equal(await quoted.getAttribute("contenteditable"), "true");
            assert.equal(await quote.locator("blockquote [data-source-line]").count(), 0);
            const nested = quote.locator(".quoteblock blockquote p");
            assert.equal(await nested.getAttribute("contenteditable"), null);
            assert(await selectText(quoted, "Duplicate", true));
            await page.keyboard.insertText("Revised");
            await quoted.getByText("Revised phrase.", {exact: true}).waitFor();
            await outside.waitFor();
            assertSaved("route a quote edit only to its physical source line", bytes(body.replace("> Duplicate", "> Revised")), await save(page));
        },
    }];
}
