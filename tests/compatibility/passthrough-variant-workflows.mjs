import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";

export function passthroughVariantWorkflows({open, preview, save, assertSaved, documentBytes, selectText, publishedPages}) {
    const formFor = page => page.getByRole("form", {name: "Edit inline element", exact: true});
    const literalField = form => form.getByLabel("Literal text", {exact: true});
    const handling = form => form.getByLabel("Text handling", {exact: true});
    const token = '[aria-label="Literal text"][data-edit-inline-macro]';
    const startEditing = async (target, canvas) => {
        await target.hover();
        await canvas.getByRole("button", {name: "Edit inline element", exact: true}).click();
    };
    return [{
        id: "edit-imported-inline-passthrough-variants",
        async run(page) {
            const title = "Literal working notes";
            const entries = [
                ["One", "+*single* < & >+", "*single* < & >", "word", "+*single changed* < & >+"],
                ["Two", "++*double* < & >++", "*double* < & >", "within-word", "++*double changed* < & >++"],
                ["Three", "+++plain &lt; &amp; &gt;+++", "plain < & >", "raw-text", "+++plain changed &lt; &amp; &gt;+++"],
                ["Four", "pass:specialchars[*escaped* < & >]", "*escaped* < & >", "escape", "pass:specialchars[*escaped changed* < & >]"],
                ["Five", "pass:specialchars,replacements[Mark (C) ...]", "Mark (C) ...", "typography", "pass:specialchars,replacements[Mark changed (C) ...]"],
            ];
            const body = entries.map(([label, source]) => `${label} ${source} follows.\n\n`).join("") +
                "Keep pass:[<strong>raw formatting</strong>] opaque.\n";
            const bytes = value => documentBytes(title, "", value, "crlf");
            const canvas = preview(page);
            await open(page, "imported-inline-passthroughs", bytes(body), title);
            let current = body;
            for (const [label, raw, entered, mode, updated] of entries) {
                const paragraph = canvas.locator(".paragraph p").filter({hasText: new RegExp(`^${label} `)});
                const literal = paragraph.locator(token);
                assert.equal(await paragraph.getAttribute("contenteditable"), "true");
                await startEditing(literal, canvas);
                const form = formFor(page);
                assert.equal(await literalField(form).inputValue(), entered);
                assert.equal(await handling(form).inputValue(), mode);
                const changed = label === "Five" ? "Mark changed (C) ..." : entered.replace(/(single|double|plain|escaped)/, "$1 changed");
                await literalField(form).fill(changed);
                if (label === "One") {
                    await literalField(form).press("Escape");
                    assertSaved("cancel changes to the constrained passthrough", bytes(current), await save(page));
                    await startEditing(literal, canvas);
                    await literalField(form).fill(changed);
                }
                await form.getByRole("button", {name: "Apply inline changes", exact: true}).click();
                const previous = current;
                current = current.replace(raw, updated);
                assertSaved(`edit ${label.toLowerCase()} without changing its authored form`, bytes(current), await save(page));
                if (label === "Five") {
                    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
                    assertSaved("undo the last passthrough edit only", bytes(previous), await save(page));
                }
            }
            await open(page, "reopen-inline-passthroughs", bytes(current), title);
            assert.equal(await canvas.locator(token).count(), entries.length);
            const opaque = canvas.locator(".paragraph p").filter({hasText: "raw formatting"});
            assert.equal(await opaque.locator("strong").textContent(), "raw formatting");
            assert.equal(await opaque.locator(token).count(), 0);
            assertSaved("reopen all authored passthrough forms without rewriting the opaque content", bytes(current), await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /One \*single changed\* < & > follows\./);
                assert.match(printed, /Two \*double changed\* < & > follows\./);
                assert.match(printed, /Three plain changed < & > follows\./);
                assert.match(printed, /Four \*escaped changed\* < & > follows\./);
                assert.match(printed, /Five Mark changed © … follows\./);
                assert.match(printed, /Keep raw formatting opaque\./);
            }
        },
    }, {
        id: "author-inline-passthrough-substitutions",
        async run(page) {
            const title = "Literal authoring";
            const source = "Read placeholder after calibration.\n\nCompare idlecode values.\n";
            const bytes = value => documentBytes(title, "", value, "crlf");
            const canvas = preview(page);
            const form = page.getByRole("form", {name: "Insert inline element", exact: true});
            const selectForm = async (paragraph, text, mode) => {
                assert(await selectText(paragraph, text, true));
                await chooseCommand(page, "insert", "Insert inline element…");
                await form.getByLabel("Element type", {exact: true}).selectOption({label: "Literal text"});
                await handling(form).selectOption(mode);
            };
            await open(page, "author-inline-passthrough", bytes(source), title);
            await selectForm(canvas.locator(".paragraph p").first(), "placeholder", "typography");
            await literalField(form).fill("Report (C) ... < & > *verbatim*");
            await form.getByRole("button", {name: "Insert", exact: true}).click();
            const first = source.replace("placeholder", "pass:c,r[Report (C) ... < & > *verbatim*]");
            assertSaved("author typographic processing from the visual form", bytes(first), await save(page));
            const paragraph = canvas.locator(".paragraph p").last();
            await selectForm(paragraph, "idle", "word");
            await form.getByRole("button", {name: "Insert", exact: true}).click();
            await form.getByRole("alert").waitFor();
            assertSaved("reject a standalone passthrough inside a word", bytes(first), await save(page));
            await form.getByRole("button", {name: "Cancel", exact: true}).click();
            await selectForm(paragraph, "idle", "within-word");
            await form.getByRole("button", {name: "Insert", exact: true}).click();
            const edited = first.replace("idlecode", "++idle++code");
            assertSaved("insert a literal run inside the word without inserting spaces", bytes(edited), await save(page));
            await open(page, "reopen-authored-passthrough", bytes(edited), title);
            assert.match(await canvas.locator(token).first().textContent(), /Report © …\u200b < & > \*verbatim\*/);
            assert.equal(await canvas.locator(token).last().textContent(), "idle");
            assertSaved("preserve the authored forms after reopen", bytes(edited), await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Read Report © … < & > \*verbatim\* after calibration\./);
                assert.match(printed, /Compare idlecode values\./);
            }
        },
    }];
}
