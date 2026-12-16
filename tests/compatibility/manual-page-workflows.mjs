import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";

export function manualPageWorkflows({ open, preview, save, assertSaved, publishedPages }) {
    return [{
        id: "author-and-reopen-a-manual-page",
        async run(page) {
            const canvas = preview(page);
            const form = page.getByRole("form", { name: "Document settings", exact: true });
            const template = form.getByRole("combobox", { name: "Template", exact: true });
            const field = (name) => form.getByRole("textbox", { name, exact: true });
            const button = (name) => form.getByRole("button", { name, exact: true });
            const settings = () => chooseCommand(page, "document", "Document settings");
            const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);

            await sourceHidden();
            await page.getByRole("button", { name: "New document", exact: true }).click();
            assert.equal(await template.getByRole("option", { name: "Manual page", exact: true }).count(), 1);
            await template.selectOption({ label: "Manual page" });
            await field("Command name").fill("gauge-check");
            await field("Volume").fill("123");
            await field("Purpose").fill("Check a pressure gauge.");
            await button("Create document").click();
            assert.match(await form.getByRole("alert").textContent(), /volume/i);
            await field("Volume").fill("3p");
            await button("Create document").click();
            await form.waitFor({ state: "hidden" });
            await canvas.getByRole("heading", { level: 1, name: "gauge-check(3p)", exact: true }).waitFor();
            await canvas.getByRole("heading", { level: 2, name: "NAME", exact: true }).waitFor();
            await canvas.getByText("gauge-check - Check a pressure gauge.", { exact: true }).waitFor();
            await sourceHidden();
            const initial = Buffer.from("= gauge-check(3p)\n:doctype: manpage\n\n== NAME\n\ngauge-check - Check a pressure gauge.\n");
            assertSaved("new-manual-page", initial, await save(page, "gauge-check.adoc"));

            await chooseCommand(page, "insert", "Add section");
            const section = page.locator("form.link-panel");
            await section.getByLabel("Text", { exact: true }).fill("Description");
            await section.getByRole("button", { name: "Add section", exact: true }).click();
            const description = canvas.getByRole("heading", { name: "Description", exact: true });
            await description.press("End");
            await page.keyboard.press("Enter");
            await page.keyboard.insertText("Inspect the needle before each shift.");
            await canvas.getByText("Inspect the needle before each shift.", { exact: true }).waitFor();
            const before = await save(page);
            assert.match(before.toString(), /== Description\n\nInspect the needle before each shift\./);

            const imported = Buffer.from(before.toString().replaceAll("\n", "\r\n"));
            await open(page, "manual-page-reopened", imported, "gauge-check(3p)");
            await settings();
            assert.equal(await template.locator("option:checked").textContent(), "Manual page");
            assert.equal(await field("Command name").inputValue(), "gauge-check");
            assert.equal(await field("Volume").inputValue(), "3p");
            assert.equal(await field("Purpose").inputValue(), "Check a pressure gauge.");
            await field("Command name").fill("valve-check");
            await field("Volume").fill("8");
            await field("Purpose").fill("Check a pressure valve.");
            await button("Apply settings").click();
            await form.waitFor({ state: "hidden" });
            const expected = Buffer.from(imported.toString()
                .replace("gauge-check(3p)", "valve-check(8)")
                .replace("gauge-check - Check a pressure gauge.", "valve-check - Check a pressure valve."));
            assertSaved("edited-manual-page", expected, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo-manual-page-metadata", imported, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("redo-manual-page-metadata", expected, await save(page));
            await open(page, "edited-manual-page-reopened", expected, "valve-check(8)");
            await settings();
            assert.equal(await field("Command name").inputValue(), "valve-check");
            assert.equal(await field("Volume").inputValue(), "8");
            assert.equal(await field("Purpose").inputValue(), "Check a pressure valve.");
            await button("Cancel").click();
            await sourceHidden();
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /valve-check\(8\)/i);
                assert.match(text, /valve-check - Check a pressure valve\./);
                assert.match(text, /Inspect the needle before each shift\./);
            }
        },
    }];
}
