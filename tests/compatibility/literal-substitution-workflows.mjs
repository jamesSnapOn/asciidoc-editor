import assert from "node:assert/strict";

export function literalSubstitutionWorkflows({open, preview, save, assertSaved, documentBytes, selectText, publishedPages}) {
    return [{
        id: "edit-around-literal-substitutions",
        async run(page) {
            const title = "Literal work instructions";
            const header = ":equipment-family: High-Rise Gasket\n";
            const original = 'Keep the introduction.\n\n[subs="verbatim,quotes,attributes,macros"]\n....\n' +
                'Fit {equipment-family} dry < 12 mm.\n' +
                'Read https://example.invalid/instructions[cycle guide] after shutdown.\n' +
                'Note *approved* parts.\n....\n\nKeep this last paragraph.\n';
            const bytes = body => documentBytes(title, header, body, "crlf");
            const canvas = preview(page);
            const literal = canvas.locator(".literalblock pre");

            await open(page, "literal-substitutions", bytes(original), title);
            assert.match(await literal.innerText(), /Fit High-Rise Gasket dry < 12 mm\./);
            assert.equal(await literal.getByRole("link", {name: "cycle guide", exact: true}).getAttribute("href"), "https://example.invalid/instructions");
            assert.equal(await literal.locator("strong").innerText(), "approved");
            assert.equal(await literal.getAttribute("contenteditable"), "true", await literal.evaluate(element => element.outerHTML));
            assert(await selectText(literal, "dry", true));
            await page.keyboard.insertText("with oil");
            const first = original.replace(" dry <", " with oil <");
            assertSaved("edit surrounding text without expanding the attribute", bytes(first), await save(page));
            await open(page, "literal-substitutions-reopened", bytes(first), title);

            assert(await selectText(literal, "after shutdown", true));
            await page.keyboard.insertText("before testing");
            const second = first.replace("after shutdown", "before testing");
            assertSaved("edit after a rendered link without rewriting it or formatting", bytes(second), await save(page));
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Fit High-Rise Gasket with oil < 12 mm\./);
                assert.match(text, /Read cycle guide before testing\./);
                assert.match(text, /Note approved parts\./);
                assert.match(text, /Keep this last paragraph\./);
            }
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the edit around rendered markup", bytes(first), await save(page));
            await open(page, "literal-substitutions-restored", bytes(first), title);
            assert.match(await literal.innerText(), /Fit High-Rise Gasket with oil < 12 mm\./);
            assert.equal(await literal.locator("strong").innerText(), "approved");
            assertSaved("reopen the substituted block without changing exact source", bytes(first), await save(page));
        },
    }];
}
