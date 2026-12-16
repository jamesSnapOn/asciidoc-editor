import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";

export function tagWorkflows({open, preview, save, documentBytes, assertSaved, dragBetweenText, publishedPages}) {
    return [{
        id: "tag-and-rename-selected-content",
        async run(page) {
            const title = "Reusable service instructions";
            const body = "Read this first.\n\n.Preparation\n[#preparation]\nInspect the *housing* for damage.\n\nClean the spare gasket.\n\nStore tools separately.\n";
            const bytes = content => documentBytes(title, "", content, "crlf");
            const original = bytes(body);
            const tagged = bytes(body.replace(".Preparation", "// tag::service.v2[]\n.Preparation")
                .replace("Clean the spare gasket.\n", "Clean the spare gasket.\n// end::service.v2[]\n"));
            const renamed = Buffer.from(tagged.toString().replaceAll("service.v2", "maintenance"));
            const canvas = preview(page);
            const first = canvas.locator("#preparation p");
            const last = canvas.getByText("Clean the spare gasket.", {exact: true});
            const add = page.getByRole("form", {name: "Tag content", exact: true});
            const edit = page.getByRole("form", {name: "Edit reuse tag", exact: true});
            const name = form => form.getByLabel("Tag name", {exact: true});
            const openTag = async () => {
                await dragBetweenText(page, first.locator("strong"), 2, last, 8);
                await chooseCommand(page, "review", "Tag selected blocks…");
            };
            await open(page, "tag-selected-content", original, title);
            const initialOutput = publishedPages ? await publishedPages(page) : null;
            await openTag();
            await name(add).fill("draft");
            await page.keyboard.press("Escape");
            await add.waitFor({state: "hidden"});
            assertSaved("cancel the tags without changes", original, await save(page));

            await openTag();
            await name(add).fill("!*");
            await add.getByRole("button", {name: "Add reuse tag", exact: true}).click();
            await add.getByRole("alert").waitFor();
            await name(add).fill("service.v2");
            await add.getByRole("button", {name: "Add reuse tag", exact: true}).click();
            await add.waitFor({state: "hidden"});
            await first.locator("strong").waitFor();
            assert.equal(await canvas.getByText("service.v2", {exact: false}).count(), 0);
            assertSaved("tag the complete blocks including original metadata", tagged, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire reuse tag", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo both tag markers together", tagged, await save(page));

            await open(page, "reopen-tagged-content", tagged, title);
            await openTag();
            assert.equal(await name(edit).inputValue(), "service.v2");
            await name(edit).fill("maintenance");
            await edit.getByRole("button", {name: "Apply tag changes", exact: true}).click();
            await edit.waitFor({state: "hidden"});
            assertSaved("rename both original tag markers", renamed, await save(page));
            if (publishedPages) assert.deepEqual(await publishedPages(page), initialOutput);
            await openTag();
            await edit.getByRole("button", {name: "Remove reuse tag", exact: true}).click();
            await edit.waitFor({state: "hidden"});
            assertSaved("remove both markers while keeping all content", original, await save(page));
        },
    }, {
        id: "tag-the-focused-paragraph",
        async run(page) {
            const title = "Reusable note";
            const text = "Save the original badge.";
            const original = documentBytes(title, "", text, "crlf");
            const tagged = documentBytes(title, "", `// tag::badge[]\n${text}\n// end::badge[]`, "crlf");
            await open(page, "tag-one-paragraph", original, title);
            const canvas = preview(page);
            const context = page.getByRole("toolbar", {name: "This block", exact: true});
            const openTag = async () => {
                await canvas.getByText(text, {exact: true}).click();
                const menu = context.locator("details").filter({hasText: "Organize block"});
                if (await menu.getAttribute("open") === null) {
                    await menu.locator("summary").click();
                }
                await menu.getByRole("button", {name: "Reuse tag…", exact: true}).click();
            };
            await openTag();
            const add = page.getByRole("form", {name: "Tag content", exact: true});
            await add.getByLabel("Tag name", {exact: true}).fill("badge");
            await add.getByRole("button", {name: "Add reuse tag", exact: true}).click();
            await add.waitFor({state: "hidden"});
            assertSaved("tag a paragraph at EOF without a terminal newline", tagged, await save(page));
            await openTag();
            const edit = page.getByRole("form", {name: "Edit reuse tag", exact: true});
            await edit.getByRole("button", {name: "Remove reuse tag", exact: true}).click();
            await edit.waitFor({state: "hidden"});
            assertSaved("restore the exact original EOF", original, await save(page));
        },
    }, {
        id: "tag-a-section-and-its-subsections",
        async run(page) {
            const title = "Reusable service sections";
            const body = "[#setup]\n== Set up the pump\n\nCheck the housing.\n\n=== Adjustment\n\nTighten the retaining ring.\n\n== Inspection\n\nFinish the rest of the inspection.\n";
            const original = documentBytes(title, "", body, "crlf");
            const tagged = documentBytes(title, "", body.replace("[#setup]", "// tag::setup[]\n[#setup]")
                .replace("Tighten the retaining ring.\n", "Tighten the retaining ring.\n// end::setup[]\n"), "crlf");
            const canvas = preview(page);
            const heading = canvas.getByRole("heading", {name: "Set up the pump", exact: true});
            const openTag = async () => {
                await heading.click();
                await page.getByRole("button", {name: "Section reuse tag…", exact: true}).click();
            };
            await open(page, "tag-section", original, title);
            const before = publishedPages ? await publishedPages(page) : null;
            await openTag();
            const add = page.getByRole("form", {name: "Tag content", exact: true});
            await add.getByLabel("Tag name", {exact: true}).fill("setup");
            await add.getByRole("button", {name: "Add reuse tag", exact: true}).click();
            await add.waitFor({state: "hidden"});
            assertSaved("tag the heading and its subsection through the final child", tagged, await save(page));
            assert.equal(await heading.getAttribute("id"), "setup");
            await canvas.getByRole("heading", {name: "Adjustment", exact: true}).waitFor();
            await canvas.getByRole("heading", {name: "Inspection", exact: true}).waitFor();
            if (publishedPages) assert.deepEqual(await publishedPages(page), before);
            await openTag();
            const edit = page.getByRole("form", {name: "Edit reuse tag", exact: true});
            await edit.getByRole("button", {name: "Remove reuse tag", exact: true}).click();
            await edit.waitFor({state: "hidden"});
            assertSaved("remove the section tag without touching the actual heading or anchor", original, await save(page));
        },
    }];
}
