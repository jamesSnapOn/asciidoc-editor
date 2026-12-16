import assert from "node:assert/strict";

export function quotedParagraphWorkflows({open, preview, save, assertSaved, documentBytes, selectText, publishedPages}) {
    return [{
        id: "edit-quoted-paragraph-body-and-credit",
        async run(page) {
            const heading = "Equipment observations";
            const body = 'Keep the introduction.\n\n"The *gauge* stayed steady,\nand the cycle ended normally.  "  \n--  Ada Vale ,   Workshop notes, volume 2\n\nKeep this closing note.\n';
            const bytes = text => documentBytes(heading, "", text, "crlf");
            const original = bytes(body);
            const canvas = preview(page);
            const quotation = canvas.locator(".quoteblock > blockquote");
            await open(page, "quoted-paragraph", original, heading);
            await quotation.locator("strong").getByText("gauge", {exact: true}).waitFor();
            assert.equal(await quotation.getAttribute("contenteditable"), "true");
            assert(await selectText(quotation, "normally", true));
            await page.keyboard.insertText("safely");
            const edited = body.replace("normally", "safely");
            assertSaved("edit the quote body without changing its inline marks or credit line", bytes(edited), await save(page));

            await quotation.click();
            await page.getByRole("button", {name: "Block properties", exact: true}).click();
            const properties = page.getByRole("form", {name: "Block properties", exact: true});
            assert.equal(await properties.getByLabel("Attribution", {exact: true}).inputValue(), "Ada Vale");
            assert.equal(await properties.getByLabel("Citation", {exact: true}).inputValue(), "Workshop notes, volume 2");
            await properties.getByLabel("Attribution", {exact: true}).fill("Maya Vale");
            await properties.getByRole("button", {name: "Apply block properties", exact: true}).click();
            await properties.waitFor({state: "hidden"});
            const changed = bytes(edited.replace("Ada Vale", "Maya Vale"));
            assertSaved("revise the credit while retaining the original shorthand and citation", changed, await save(page));
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /The gauge stayed steady,\s+and the cycle ended safely\./);
                assert.match(text, /Maya Vale[\s\S]*Workshop notes, volume 2[\s\S]*Keep this closing note\./);
            }
            await quotation.click();
            await page.getByRole("button", {name: "Block properties", exact: true}).click();
            await properties.getByLabel("Citation", {exact: true}).fill("Workshop notes, volume 3");
            await properties.getByRole("button", {name: "Apply block properties", exact: true}).click();
            await properties.waitFor({state: "hidden"});
            assertSaved("edit the citation independently", Buffer.from(changed.toString().replace("volume 2", "volume 3")), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the citation edit", changed, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the credit edit", bytes(edited), await save(page));
            await open(page, "quoted-paragraph-reopened", changed, heading);
            assert.equal(await quotation.getAttribute("contenteditable"), "true");
            await canvas.locator(".quoteblock cite").getByText("Workshop notes, volume 2", {exact: true}).waitFor();
            assertSaved("reopen the edited quoted paragraph", changed, await save(page));
        },
    }];
}
