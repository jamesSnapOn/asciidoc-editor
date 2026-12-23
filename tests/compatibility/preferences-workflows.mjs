// Run against the standalone editor, optionally with --project-url=http://127.0.0.1:8081/
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { chooseCommand, openFromStart, watchSource } from "./editor-workflow.mjs";

const arg = name => process.argv.find(item => item.startsWith(name + "="))?.slice(name.length + 1);
const url = arg("--url") ?? "http://127.0.0.1:8081/";
const modulePath = process.env.PLAYWRIGHT_MODULE;
const { chromium } = await import(modulePath ? pathToFileURL(resolve(modulePath)).href : "playwright");
const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? "chrome" });
const button = (parent, name) => parent.getByRole("button", { name, exact: true });
const white = "rgb(255, 255, 255)";
const background = el => el.evaluate(node => getComputedStyle(node).backgroundColor);
// A short document with a list, opened from the start screen.
const sourceText = "= Preferences check\n\nA paragraph to keep.\n\n* First item\n* Second item\n";
const listed = {id: "a1b2c3d4e5f60718", name: "Kept project", source: {kind: "browser", handle: "a1b2c3d4e5f60718"},
    lastOpened: "2026-12-01T00:00:00Z", document: null, trusted: true};

try {
    const page = await browser.newPage({ viewport: {width: 1360, height: 860}, colorScheme: "dark" });
    page.setDefaultTimeout(7500);
    const violations = await watchSource(page);
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    // A new document opens in a tab of its own: work in the one on show.
    const active = page.locator(".asciidoc-editor:not([hidden])");
    const canvas = page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");
    const content = canvas.locator("#content[data-editor-rendered]");
    const menu = active.locator("details.preferences");
    const bar = active.locator(".workspace-bar");
    const stored = () => page.evaluate(() => JSON.parse(localStorage.getItem("ade_settings")));
    const exportDraft = async name => {
        const [file] = await Promise.all([page.waitForEvent("download"), button(page, name).click()]);
        return readFile(await file.path(), "utf8");
    };
    async function checkAlignment() {
        const groups = await menu.locator("fieldset").evaluateAll(fields => fields.map(field => {
            const label = field.querySelector("legend").getBoundingClientRect();
            const row = field.querySelector(".preference-options").getBoundingClientRect();
            const buttons = Array.from(field.querySelectorAll("button"), b => b.getBoundingClientRect());
            return {
                left: row.left, right: row.right,
                labelOffset: label.left - row.left, gap: row.top - label.bottom,
                top: buttons[0].top - row.top, bottom: row.bottom - buttons[0].bottom,
                aligned: buttons.every(b => b.top === buttons[0].top && b.bottom === buttons[0].bottom
                    && Math.abs(b.width - buttons[0].width) < 1),
            };
        }));
        assert.equal(groups.length, 2);
        for (const group of groups) {
            assert.equal(group.labelOffset, 0, "label and options share a left edge");
            assert(group.gap >= 4, "label clears the shaded row");
            assert.equal(group.top, group.bottom, "buttons are vertically centered");
            assert(group.aligned, "options are evenly sized in each row");
        }
        assert.deepEqual(groups[0], groups[1], "both preference groups use the same edges and spacing");
    }
    async function openPreferences() {
        await menu.locator("summary").click();
        await menu.locator("fieldset").first().waitFor();
        await checkAlignment();
        assert(await menu.locator("button").evaluateAll(buttons => buttons.length === 5 && buttons.every(b => {
            const box = b.getBoundingClientRect();
            const parent = b.closest(".command-list").getBoundingClientRect();
            return box.left >= Math.max(0, parent.left) && box.right <= Math.min(innerWidth, parent.right)
                && box.bottom <= Math.min(innerHeight, parent.bottom) && b.scrollWidth <= b.clientWidth + 1;
        })), "all language and appearance choices fit the menu");
    }
    const choose = async name => {
        const choice = button(menu, name);
        await choice.click();
        assert.equal(await choice.getAttribute("aria-pressed"), "true");
        await checkAlignment();
    };
    async function closePreferences() {
        await page.keyboard.press("Escape");
        await menu.locator("fieldset").first().waitFor({state: "hidden"});
    }
    // Old cookies with unknown values migrate as the defaults.
    await page.context().addCookies([
        {url, name: "ade_language", value: "invalid"},
        {url, name: "ade_theme", value: "invalid"},
    ]);
    await page.goto(url);
    await openFromStart(page, {name: "preferences.adoc", text: sourceText});
    await content.waitFor();
    await button(page, "Rich text").waitFor();
    const migrated = await stored();
    assert.deepEqual([migrated.language, migrated.appearance, migrated.projects], ["en", "auto", []]);
    // A choice made in the editor keeps the start screen's project list.
    await page.evaluate(listed => {
        const settings = JSON.parse(localStorage.getItem("ade_settings"));
        localStorage.setItem("ade_settings", JSON.stringify({...settings, projects: [listed]}));
    }, listed);
    const dark = await background(bar);
    assert.notEqual(dark, white);
    assert.equal(await background(canvas.locator("body")), white);
    await page.emulateMedia({colorScheme:"light"});
    const light = await background(bar);
    assert.notEqual(light, dark);
    const original = await exportDraft("Save .adoc");
    await openPreferences();
    assert.equal(await button(menu, "System").getAttribute("aria-pressed"), "true");
    await choose("Svenska");
    await choose("Mörkt");
    await closePreferences();
    assert.equal(await background(bar), dark);
    assert.equal(await background(canvas.locator("body")), white);
    assert.equal(await page.locator("html").getAttribute("lang"), "sv");
    assert.equal(await exportDraft("Spara .adoc"), original);
    const saved = await stored();
    assert.deepEqual([saved.language, saved.appearance, saved.projects], ["sv", "dark", [listed]]);
    // Cookies are no longer a preference store: the old ones stay as they were.
    const cookies = Object.fromEntries((await page.context().cookies(url)).map(c => [c.name, c.value]));
    assert.deepEqual([cookies.ade_language, cookies.ade_theme], ["invalid", "invalid"]);
    await page.reload();
    // The start screen comes back in Swedish; the document opens again from it.
    await openFromStart(page, {name: "preferences.adoc", text: sourceText, label: "Öppna fil…"});
    await content.waitFor();
    assert.equal(await background(bar), dark);
    await button(page, "Formaterad text").waitFor();
    await canvas.locator(".ulist li p").first().click();
    await button(page, "Infoga post efter").waitFor();
    await button(bar, "Infoga bild").click();
    const image = page.getByLabel("Webbadress eller sökväg till bilden", {exact: true});
    await image.fill("images/Book.png");
    const darkField = await background(image);
    assert.notEqual(darkField, white);
    await openPreferences();
    await choose("English");
    await choose("Light");
    await closePreferences();
    await page.emulateMedia({colorScheme:"dark"});
    assert.equal(await background(bar), light);
    const path = page.getByLabel("Image URL or path", {exact:true});
    assert.equal(await path.inputValue(), "images/Book.png");
    assert.notEqual(await background(path), darkField);
    await path.press("Escape");
    await path.waitFor({state: "hidden"});
    assert.equal(await exportDraft("Save .adoc"), original);
    await button(page, "New document").click();
    const form = active.locator(".document-panel");
    await form.getByLabel("Title", {exact: true}).fill("Book");
    await openPreferences();
    await choose("Svenska");
    await choose("System");
    await closePreferences();
    assert.equal(await background(bar), dark);
    assert.equal(await background(canvas.locator("body")), white);
    assert.equal(await form.getByLabel("Titel", {exact: true}).inputValue(), "Book");
    await form.getByRole("combobox", {name: "Mall", exact: true}).selectOption({label: "Artikel"});
    await button(form, "Skapa dokument").click();
    await canvas.getByRole("heading", {name: "Book", exact:true}).waitFor();
    await page.keyboard.insertText("Paragraph");
    await canvas.getByText("Paragraph", {exact:true}).waitFor();
    await chooseCommand(page, "insert", "Sidbrytning");
    const marker = content.locator('div[style="page-break-after: always;"]');
    await marker.waitFor();
    assert.equal(await marker.evaluate(el => getComputedStyle(el, "::before").content), '"Sidbrytning"');
    const written = await exportDraft("Spara .adoc");
    assert.match(written, /^= Book\r?\n/);
    assert.match(written, /Paragraph/);
    assert.match(written, /<<</);
    await openPreferences();
    await choose("English");
    await closePreferences();
    assert.equal(await exportDraft("Save .adoc"), written);
    assert.equal(await marker.evaluate(el => getComputedStyle(el, "::before").content), '"Page break"');
    if (arg("--project-url")) {
        await page.goto(arg("--project-url"));
        await content.waitFor();
        await openPreferences();
        await choose("Svenska");
        await closePreferences();
        await button(page, "Öppna projektdokument").waitFor();
        await button(page, "Förhandsvisa PDF").waitFor();
        for (const width of [1600, 1440, 1360, 1280, 1180, 1080, 940, 800]) {
            await page.setViewportSize({width, height: 720});
            assert(await page.locator(".file-row").evaluate(row => row.scrollWidth <= row.clientWidth + 1),
                "file toolbar fits at " + width);
            await openPreferences();
            await closePreferences();
        }
    }
    assert.deepEqual(violations, []);
    assert.deepEqual(errors, []);
    console.log("Language, appearance, preference storage and document preservation passed with Source hidden.");
} finally {
    await browser.close();
}
