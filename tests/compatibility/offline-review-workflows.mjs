// node tests/compatibility/offline-review-workflows.mjs --file="target/review/AsciiDoc Editor.html"
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { chooseCommand, downloadDraft, watchSource } from "./editor-workflow.mjs";

const file = process.argv.slice(2).find(arg => arg.startsWith("--file="))?.slice(7)
    ?? "target/review/AsciiDoc Editor.html";
const url = pathToFileURL(resolve(file)).href;
const modulePath = process.env.PLAYWRIGHT_MODULE;
const { chromium } = await import(modulePath ? pathToFileURL(resolve(modulePath)).href : "playwright");
const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? "chrome" });
const button = (parent, name) => parent.getByRole("button", { name, exact: true });
const title = "Offline workshop guide";
const paragraph = "Check the label before starting.";

try {
    const saved = await review(async (page, canvas) => {
        const bullet = canvas.getByText("Notebook", { exact: true });
        await bullet.click();
        await page.keyboard.press("End");
        await page.keyboard.insertText(" and pen");
        await canvas.getByText("Notebook and pen", { exact: true }).waitFor();
        // Wait for the debounced draft write before simulating a restart.
        const draftSaved = () => page.evaluate(async () => {
            const db = await new Promise((resolve, reject) => {
                const request = indexedDB.open("asciidoc-editor-drafts");
                request.onsuccess = () => resolve(request.result);
                request.onerror = () => reject(request.error);
            });
            try {
                return await new Promise((resolve, reject) => {
                    const request = db.transaction("documents").objectStore("documents").get("asciidoc-editor.review");
                    request.onsuccess = () => resolve(request.result?.includes("Notebook and pen"));
                    request.onerror = () => reject(request.error);
                });
            } finally { db.close(); }
        });
        const deadline = Date.now() + 10000;
        while (!(await draftSaved())) {
            assert(Date.now() < deadline, "No autosaved practice draft");
            await new Promise(resolve => setTimeout(resolve, 150));
        }
        await page.reload();
        await page.waitForFunction(() => document.title === "AsciiDoc Editor - Writer Review");
        assert.deepEqual(await canvas.locator("li").allTextContents().then(items => items.map(s => s.trim())),
            ["Site plan", "Notebook and pen", "Camera"]);
        await canvas.getByText("Notebook and pen", { exact: true }).waitFor();
        await button(page, "New document").click();
        const settings = page.getByRole("form", { name: "Document settings", exact: true });
        await settings.getByRole("combobox", { name: "Template", exact: true }).selectOption({ label: "Book" });
        await settings.getByRole("textbox", { name: "Title", exact: true }).fill(title);
        await button(settings, "Create document").click();
        await canvas.getByRole("heading", { name: title, level: 1, exact: true }).waitFor();
        await page.keyboard.insertText(paragraph);
        await canvas.getByText(paragraph, { exact: true }).waitFor();
        await chooseCommand(page, "insert", { title: "Insert a page break after the current block" });
        const download = await downloadDraft(page);
        const name = download.suggestedFilename();
        assert.equal(name, title + ".adoc");
        const buffer = await readFile(await download.path());
        const text = buffer.toString("utf8").replaceAll("\r\n", "\n");
        assert(text.startsWith("= " + title + "\n:doctype: book\n\n"));
        assert(text.includes(paragraph + "\n\n<<<"));
        return { name, mimeType: "text/plain", buffer };
    });

    // A fresh profile cannot satisfy the reopen check with an autosaved draft.
    await review(async (page, canvas) => {
        const [picker] = await Promise.all([page.waitForEvent("filechooser"), button(page, "Open").click()]);
        await picker.setFiles(saved);
        await canvas.getByRole("heading", { name: title, level: 1, exact: true }).waitFor();
        await canvas.getByText(paragraph, { exact: true }).waitFor();
        const reopened = await downloadDraft(page);
        assert.deepEqual(await readFile(await reopened.path()), saved.buffer);
    });
    console.log("Offline launch, list editing, draft recovery, Book template, typing, page break, download and reopen passed with Source hidden.");
} finally {
    await browser.close();
}

async function review(action) {
    const page = await browser.newPage({ offline: true, viewport: { width: 1440, height: 900 } });
    page.setDefaultTimeout(15000);
    const violations = await watchSource(page);
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    page.on("console", message => {
        if (message.type() === "error") errors.push(message.text().slice(0, 200));
    });
    page.on("request", request => {
        const target = request.url();
        if (/^https?:/.test(target) || (target.startsWith("file:") && target !== url)) {
            errors.push("Unexpected external resource " + target);
        }
    });
    try {
        await page.goto(url);
        await page.waitForFunction(() => document.title === "AsciiDoc Editor - Writer Review");
        await page.frameLocator(".preview > iframe").getByRole("heading", { name: "Field guide", exact: true }).waitFor();
        await button(page, "Rich text").waitFor();
        assert.equal(await button(page, "Rich text").getAttribute("aria-pressed"), "true");
        const result = await action(page, page.frameLocator(".preview > iframe"));
        assert.equal(await page.locator("textarea.source").isVisible(), false);
        assert.deepEqual(violations, [], "Source was shown or used");
        assert.deepEqual(errors, [], "The review file must work on its own");
        return result;
    } finally {
        await page.context().close();
    }
}
