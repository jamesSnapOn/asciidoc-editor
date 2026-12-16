import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";

export function authorWorkflows({ open, preview, save, assertSaved }) {
    return [{
        id: "author-and-reorder-document-byline",
        async run(page) {
            const title = "Valve controls guide";
            const frame = preview(page);
            const form = page.getByRole("form", { name: "Document settings", exact: true });
            const field = (label) => form.getByRole("textbox", { name: label, exact: true });
            const button = (label) => form.getByRole("button", { name: label, exact: true });
            const settings = () => chooseCommand(page, "document", "Document settings");
            await page.getByRole("button", { name: "New document", exact: true }).click();
            await field("Title").fill(title);
            await form.getByRole("combobox", { name: "Template", exact: true }).selectOption({ label: "Book" });
            await field("Author").fill("Ada Lovelace");
            await field("Email or website").fill("ada@example.org");
            await button("Add author").click();
            await field("Author 2").fill("Grace Hopper");
            await field("Email or website 2").fill("https://example.org/grace");
            await button("Move author 2 up").click();
            assert.equal(await field("Author").inputValue(), "Grace Hopper");
            assert.equal(await field("Email or website 2").inputValue(), "ada@example.org");
            await button("Create document").click();
            await form.waitFor({ state: "hidden" });
            await frame.getByRole("heading", { level: 1, name: title, exact: true }).waitFor();
            await page.keyboard.insertText("Keep these controls dry.");
            await frame.getByText("Keep these controls dry.", { exact: true }).waitFor();

            const saved = await save(page);
            assert.match(saved.toString(), /^= Valve controls guide\nGrace Hopper <https:\/\/example\.org\/grace>; Ada Lovelace <ada@example\.org>\n:doctype: book\n\n/);
            await open(page, "reopened-authors", saved, title);
            await settings();
            assert.equal(await field("Author").inputValue(), "Grace Hopper");
            assert.equal(await field("Email or website").inputValue(), "https://example.org/grace");
            assert.equal(await field("Author 2").inputValue(), "Ada Lovelace");
            assert.equal(await field("Email or website 2").inputValue(), "ada@example.org");
            await button("Remove author 1").click();
            assert.equal(await field("Author").inputValue(), "Ada Lovelace");
            await button("Apply settings").click();
            await form.waitFor({ state: "hidden" });
            const expected = Buffer.from(saved.toString().replace("Grace Hopper <https://example.org/grace>; ", ""));
            assertSaved("one-author-removed", expected, await save(page));

            await settings();
            await button("Remove author 1").click();
            await button("Apply settings").click();
            await form.waitFor({ state: "hidden" });
            const withoutAuthors = Buffer.from(expected.toString().replace("Ada Lovelace <ada@example.org>\n", ""));
            assertSaved("all-authors-removed", withoutAuthors, await save(page));
            await frame.getByText("Keep these controls dry.", { exact: true }).waitFor();
        },
    }, {
        id: "see-authors-and-revision-in-the-canvas",
        async run(page) {
            const title = "Controls handbook";
            const original = Buffer.from(
                "= Controls handbook\r\n" +
                "Lina O'Brien <lina@example.org>; Marc Doe <marc@example.org>\r\n" +
                "v2.1, 2026-03-04: Field update\r\n" +
                ":toc:\r\n\r\n== Overview\r\n\r\nKeep this paragraph.\r\n",
            );
            const frame = preview(page);
            const details = frame.locator(".document-details");
            const openSettings = () => chooseCommand(page, "document", "Document settings");
            const form = page.getByRole("form", { name: "Document settings", exact: true });

            await open(page, "authored-byline-and-revision", original, title);
            await details.getByText("Lina O’Brien", { exact: true }).waitFor();
            await details.getByText("Marc Doe", { exact: true }).waitFor();
            await details.getByText("version 2.1,", { exact: true }).waitFor();
            await details.getByText("2026-03-04", { exact: true }).waitFor();
            await details.getByText("Field update", { exact: true }).waitFor();
            assert.deepEqual(await details.getByRole("link").evaluateAll(links => links.map(link => link.getAttribute("href"))),
                ["mailto:lina@example.org", "mailto:marc@example.org"]);
            await openSettings();
            await form.getByRole("button", { name: "Move author 2 up", exact: true }).click();
            await form.getByText("Revision information", { exact: true }).click();
            await form.getByLabel("Revision number", { exact: true }).fill("2.2");
            await form.getByRole("button", { name: "Apply settings", exact: true }).click();
            await details.getByText("version 2.2,", { exact: true }).waitFor();
            assert.deepEqual(await details.locator(".author").allTextContents(), ["Marc Doe", "Lina O’Brien"]);
            const expected = Buffer.from(original.toString().replace(
                "Lina O'Brien <lina@example.org>; Marc Doe <marc@example.org>",
                "Marc Doe <marc@example.org>; Lina O'Brien <lina@example.org>",
            ).replace("v2.1,", "v2.2,"));
            const changed = await save(page);
            assertSaved("only the order and revision change", expected, changed);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the metadata edit", original, await save(page));
            await open(page, "reopen-visible-metadata", changed, title);
            await details.getByText("version 2.2,", { exact: true }).waitFor();
            assert.deepEqual(await details.locator(".author").allTextContents(), ["Marc Doe", "Lina O’Brien"]);
            assert.equal(await frame.locator("#toc").count(), 1);
        },
    }, {
        id: "open-document-details-from-the-canvas",
        async run(page) {
            const title = "Controls handbook";
            const original = Buffer.from("= Controls handbook\r\nLina Mayer <lina@example.org>\r\n\r\nKeep this paragraph.\r\n");
            const frame = preview(page);
            const details = frame.getByRole("group", { name: "Document details", exact: true });
            const action = frame.getByRole("button", { name: "Edit document details", exact: true });
            const form = page.getByRole("form", { name: "Document settings", exact: true });
            await open(page, "edit-details-directly", original, title);
            const before = await details.boundingBox();
            await details.getByText("Lina Mayer", { exact: true }).hover();
            await action.waitFor();
            assert.deepEqual(await details.boundingBox(), before);
            await action.click();
            assert.equal(await form.getByLabel("Author", { exact: true }).inputValue(), "Lina Mayer");
            assert.equal(await form.getByLabel("Email or website", { exact: true }).inputValue(), "lina@example.org");
            await form.getByRole("button", { name: "Cancel", exact: true }).click();
            await details.press("Alt+Enter");
            assert.equal(await form.getByLabel("Author", { exact: true }).inputValue(), "Lina Mayer");
            await form.getByRole("button", { name: "Cancel", exact: true }).click();
            assertSaved("opening document metadata leaves its source alone", original, await save(page));
        },
    }];
}
