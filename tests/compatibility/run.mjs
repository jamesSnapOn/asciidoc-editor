import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const args = process.argv.slice(2);
const strict = args.includes("--strict");
const cases = args.filter((arg) => arg.startsWith("--case=")).map((arg) => arg.slice(7));
const selected = ({ id }) => !cases.length || cases.includes(id);
const url = new URL(args.find((arg) => !arg.startsWith("--")) ?? "http://127.0.0.1:8080/");
const playwrightModule = process.env.PLAYWRIGHT_MODULE;
const { chromium } = await import(playwrightModule
    ? pathToFileURL(resolve(playwrightModule)).href
    : "playwright");
const fixtures = JSON.parse(await readFile(new URL("cases.json", import.meta.url), "utf8"));
const channel = process.env.BROWSER_CHANNEL ?? "chrome";
const browser = await chromium.launch({ channel });

const words = "Check the window";
const paragraph = `${words}.\n\nLeave this paragraph unchanged.\n`;
const authoring = [
    { id: "create-bold", title: "Bold (ctrl+B)", preview: "strong, b", body: paragraph.replace(words, `*${words}*`) },
    { id: "create-italic", title: "Italic (ctrl+I)", preview: "em, i", body: paragraph.replace(words, `_${words}_`) },
    { id: "create-monospace", title: "Monospace (ctrl+E)", preview: "code", body: paragraph.replace(words, `\`${words}\``) },
    { id: "create-section", title: "Heading (== in AsciiDoc)", preview: "h2", body: `== ${paragraph}` },
    { id: "create-bullet", title: "Bulleted list", preview: ".ulist li", body: `* ${paragraph}` },
    { id: "create-numbered-item", title: "Numbered list", preview: ".olist li", body: `. ${paragraph}` },
    {
        id: "create-paragraph-link",
        title: "Insert a link",
        linkTarget: "https://example.invalid/window",
        preview: '.paragraph a[href="https://example.invalid/window"]',
        body: paragraph.replace(words, `https://example.invalid/window[${words}]`),
    },
    {
        id: "create-contents-entry",
        sectionTarget: "#window-check",
        attributes: ":toc:\n",
        originalBody: "== Start\n\nExisting content.\n",
        preview: '#toc a[href="#window-check"]',
        body: `== Start\n\nExisting content.\n\n[[window-check]]\n== ${words}\n`,
    },
    {
        id: "create-section-without-contents",
        sectionTarget: "",
        absence: "#toc",
        preview: "h2#_check_the_window",
        body: `${paragraph}\n== ${words}\n`,
    },
    {
        id: "unwrap-compound-quote",
        title: "Quote block",
        originalBody: `[quote]\n____\n${paragraph}____\n`,
        preview: "#content > .paragraph p",
        body: paragraph,
    },
];

const canvasChecks = [
    { id: "canvas-fidelity", run: auditCanvas },
    { id: "keyboard-fragment-link", run: auditKeyboardLink },
];
const canvasHeading = "Compatibility canvas";
const canvasSource = documentBytes(canvasHeading, ":toc:\n", [
    "See link:#details[the details].",
    "",
    "[[details]]",
    "== Details",
    "",
    "Continue reading.",
    "",
].join("\n"));

try {
    const results = [];
    for (const fixture of fixtures.filter(selected)) results.push(await inFreshEditor((page) => auditEdit(page, fixture)));
    const authored = [];
    for (const fixture of authoring.filter(selected)) authored.push(await inFreshEditor((page) => auditAuthoring(page, fixture)));
    const canvas = [];
    for (const { id, run } of canvasChecks.filter(selected)) {
        try {
            await inFreshEditor(run);
            canvas.push({ id, outcome: "pass" });
        } catch (error) {
            canvas.push({ id, outcome: error.message.split("\n")[0] });
        }
    }
    assert(results.length || authored.length || canvas.length, "no matching fixtures");

    console.log(`${channel} ${browser.version()} at ${url.href}`);
    console.log("\nImport, preview, and edit fixtures");
    console.table(results);
    console.log("\nVisual toolbar, undo, and redo fixtures");
    console.table(authored);
    console.log("\nDocument canvas fixtures");
    console.table(canvas);

    if (strict && (
        results.some(({ preview, noOp, edit, reopened, error }) => error || preview !== "pass" || noOp !== "pass"
            || (edit !== "pass" && edit !== "unmeasured") || (edit === "pass" && reopened !== "pass"))
        || authored.some(({ outcome }) => outcome !== "pass")
        || canvas.some(({ outcome }) => outcome !== "pass")
    )) process.exitCode = 1;
} finally {
    await browser.close();
}

async function inFreshEditor(run) {
    const context = await browser.newContext({ acceptDownloads: true, serviceWorkers: "block" });
    try {
        // Keep the fixture run independent of remote assets and previous autosaves.
        await context.route(/^https?:\/\//, (route) => {
            if (new URL(route.request().url()).origin === url.origin) return route.continue();
            return route.abort();
        });
        const page = await context.newPage();
        page.setDefaultTimeout(4000);
        await page.goto(url.href);
        await page.getByRole("button", { name: "Rich text", exact: true }).click();
        return await run(page);
    } finally {
        await context.close();
    }
}

async function open(page, id, bytes, heading) {
    await page.locator('input[accept=".adoc,.asciidoc,.txt"]').setInputFiles({
        name: `${id}.adoc`,
        mimeType: "text/plain",
        buffer: bytes,
    });
    await preview(page).getByRole("heading", { level: 1, name: heading, exact: true }).waitFor();
}

function preview(page) {
    return page.frameLocator(".preview > iframe");
}

async function save(page) {
    const [download] = await Promise.all([
        page.waitForEvent("download"),
        page.getByRole("button", { name: "Save .adoc", exact: true }).click(),
    ]);
    const chunks = [];
    for await (const chunk of await download.createReadStream()) chunks.push(chunk);
    return Buffer.concat(chunks);
}

function documentBytes(heading, attributes, body, lineEnding) {
    let document = `= ${heading}\n${attributes ?? ""}\n${body}`;
    if (lineEnding === "crlf") document = document.replaceAll("\n", "\r\n");
    return Buffer.from(document);
}

async function selectText(target, text, selectAll) {
    return target.evaluate((element, { text, selectAll }) => {
        const document = element.ownerDocument;
        const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
        while (walker.nextNode()) {
            const node = walker.currentNode;
            const index = node.data.indexOf(text);
            const host = node.parentElement.closest("[contenteditable]");
            if (index === -1 || !host?.isContentEditable) continue;

            host.focus();
            if (document.activeElement !== host) return false;
            const range = document.createRange();
            range.setStart(node, selectAll ? index : index + text.length);
            range.setEnd(node, index + text.length);
            const selection = document.getSelection();
            selection.removeAllRanges();
            selection.addRange(range);
            return true;
        }
        return false;
    }, { text, selectAll });
}

async function auditEdit(page, fixture) {
    const {
        id, attributes, source, selector, text, editedSource, editedAttributes, lineEnding,
        action, linkTarget, editedTarget, editedSelector = selector, proseBeforeLinkEdit,
    } = fixture;
    const heading = `Compatibility ${id}`;
    const input = documentBytes(heading, attributes, source, lineEnding);
    const result = { id, preview: "unmeasured", noOp: "unmeasured", edit: "unmeasured", reopened: "unmeasured" };
    try {
        await open(page, id, input, heading);
        result.noOp = (await save(page)).equals(input) ? "pass" : "bytes differ";
        const target = preview(page).locator(selector).filter({ hasText: text }).first();
        if (!await target.isVisible()) {
            result.preview = "missing target";
            return result;
        }
        result.preview = "pass";
        if (editedSource === undefined) return result;

        if (action === "edit-link") {
            if (proseBeforeLinkEdit) {
                const prose = preview(page).locator(".paragraph p").filter({ hasText: proseBeforeLinkEdit });
                assert(await selectText(prose, proseBeforeLinkEdit, false), "no editable prose run");
                await page.keyboard.insertText(" revised");
            }
            const form = await openLinkEditor(page, text, linkTarget);
            const destination = form.getByLabel("Link to", { exact: true });
            const label = form.getByLabel("Text", { exact: true });
            assert.equal(await destination.inputValue(), linkTarget);
            assert.equal(await label.inputValue(), text);
            if (editedTarget !== undefined) await destination.fill(editedTarget);
            await label.fill(`${text} revised`);
            await form.getByRole("button", { name: "Save link", exact: true }).click();
        } else {
            if (!await selectText(target, text, false)) {
                result.edit = "no editable text run";
                return result;
            }
            await page.keyboard.insertText(" revised");
        }
        // A text field may commit on blur. Let that finish before downloading.
        await page.getByRole("button", { name: "Save .adoc", exact: true }).focus();
        const saved = await save(page);
        const expected = documentBytes(heading, editedAttributes ?? attributes, editedSource, lineEnding);
        if (!saved.equals(expected)) {
            result.edit = saved.equals(input) ? "no change saved" : "unexpected source change";
            if (!saved.equals(input)) showDifference(id, expected, saved);
            return result;
        }
        result.edit = "pass";

        // Switch documents first so the assertion cannot match the still-edited DOM.
        await open(page, "reset", Buffer.from("= Compatibility reset\n"), "Compatibility reset");
        await open(page, `${id}-saved`, saved, heading);
        const reopened = preview(page).locator(editedSelector).filter({ hasText: `${text} revised` }).first();
        result.reopened = await reopened.isVisible() ? "pass" : "missing edited target";
        if (result.reopened === "pass" && editedTarget?.startsWith("#")) {
            await reopened.click();
            assert.equal(await reopened.evaluate((link) => link.ownerDocument.location.hash), editedTarget);
            assert.equal(await preview(page).locator("iframe").count(), 0);
        }
    } catch (error) {
        result.error = error.message.split("\n")[0];
        if (result.preview === "unmeasured") result.preview = "failed to open";
    }
    return result;
}

async function auditAuthoring(page, fixture) {
    const {
        id, title, preview: selector, body, originalBody = paragraph, attributes,
        sectionTarget, linkTarget, absence,
    } = fixture;
    const heading = `Compatibility ${id}`;
    const original = documentBytes(heading, attributes, originalBody);
    const expected = documentBytes(heading, attributes, body);
    let step = "open";
    try {
        await page.clock.install();
        await open(page, id, original, heading);
        step = "apply command";
        if (sectionTarget !== undefined) {
            await page.getByRole("button", { name: "Add section", exact: true }).click();
            const form = page.locator("form");
            await form.getByLabel("Link to", { exact: true }).fill(sectionTarget);
            await form.getByLabel("Text", { exact: true }).fill(words);
            await form.getByRole("button", { name: "Add section", exact: true }).click();
        } else {
            const target = preview(page).locator(".paragraph p").filter({ hasText: words }).first();
            assert(await selectText(target, words, true), "no editable text run");
            await page.getByTitle(title, { exact: true }).click();
            if (linkTarget) {
                assert.equal(await page.getByLabel("Text", { exact: true }).inputValue(), words);
                await page.getByLabel("Link to", { exact: true }).fill(linkTarget);
                await page.getByRole("button", { name: "Insert link", exact: true }).click();
            }
        }
        assertSaved(id, expected, await save(page));
        await preview(page).locator(selector).filter({ hasText: words }).first().waitFor();
        if (absence) assert.equal(await preview(page).locator(absence).count(), 0);

        // Toolbar commands can render immediately. History records the settled edit.
        await page.clock.runFor(200);
        step = "undo";
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved(`${id}-undo`, original, await save(page));

        step = "redo";
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        assertSaved(`${id}-redo`, expected, await save(page));
        return { id, outcome: "pass" };
    } catch (error) {
        return { id, outcome: `${step}: ${error.message.split("\n")[0]}` };
    }
}

async function openLinkEditor(page, text, href) {
    await page.getByRole("button", { name: "Edit link", exact: true }).click();
    const form = page.locator("form");
    await form.getByRole("combobox", { name: "Link in document", exact: true })
        .selectOption({ label: `${text} (${href})` });
    return form;
}

async function auditCanvas(page) {
    await page.locator(".asciidoc-editor").evaluate((editor) => {
        editor.style.setProperty("--ade-preview-heading-font", "monospace");
        editor.style.setProperty("--ade-preview-link", "#245c73");
    });
    await page.locator(".preview > iframe").evaluate((frame) => {
        frame.style.width = "720px";
        frame.style.height = "560px";
    });
    await open(page, "canvas-fidelity", canvasSource, canvasHeading);

    const content = preview(page).locator("#content");
    const controls = content.locator("button, select, input, [role=button]");
    assert.equal(await controls.count(), 0, "editor controls in rendered document");
    const before = await canvasSnapshot(content);
    assert.deepEqual(before.viewport, [720, 560], "iframe is not at the fixed layout-test size");
    assert.equal(before.toc.text.replace(/\s+/g, " ").trim(), "Table of Contents Details", "unexpected TOC text");
    assert.equal(before.paragraphLink.color, "rgb(36, 92, 115)", "link styling probe was not applied");
    assert.equal(before.heading.font, "monospace", "heading styling probe was not applied");

    const form = await openLinkEditor(page, "the details", "#details");
    assert.equal(await form.getByLabel("Link to", { exact: true }).inputValue(), "#details");
    assert.equal(await form.getByLabel("Text", { exact: true }).inputValue(), "the details");
    assert.deepEqual(await canvasSnapshot(content), before, "opening link form changed the canvas");
    assert.equal(await controls.count(), 0, "link form controls in rendered document");

    await form.getByRole("button", { name: "Close", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    assert.deepEqual(await canvasSnapshot(content), before, "closing link form changed the canvas");

    await page.getByRole("button", { name: "Add section", exact: true }).click();
    await form.getByLabel("Text", { exact: true }).waitFor();
    assert.deepEqual(await canvasSnapshot(content), before, "opening section form changed the canvas");
    await form.getByRole("button", { name: "Close", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    assert.deepEqual(await canvasSnapshot(content), before, "closing section form changed the canvas");
    assertSaved("canvas-fidelity", canvasSource, await save(page));
}

async function canvasSnapshot(content) {
    return content.evaluate((root) => {
        const view = root.ownerDocument.defaultView;
        const measure = (selector) => {
            const element = root.querySelector(selector);
            const { x, y, width, height } = element.getBoundingClientRect();
            const style = view.getComputedStyle(element);
            return {
                box: [x + view.scrollX, y + view.scrollY, width, height],
                text: element.innerText,
                font: style.fontFamily,
                color: style.color,
                lineHeight: style.lineHeight,
            };
        };
        return {
            viewport: [view.innerWidth, view.innerHeight],
            text: root.innerText,
            toc: measure("#toc"),
            tocLink: measure("#toc a[href='#details']"),
            paragraphLink: measure(".paragraph a[href='#details']"),
            heading: measure("h2#details"),
        };
    });
}

async function auditKeyboardLink(page) {
    await open(page, "keyboard-fragment-link", canvasSource, canvasHeading);
    const link = preview(page).locator(".paragraph a[href='#details']");
    assert(await link.evaluate((anchor) => anchor.parentElement.isContentEditable), "link is outside the editable paragraph");
    const focused = () => link.evaluate((anchor) => anchor.ownerDocument.activeElement === anchor);
    await preview(page).locator("#toc a[href='#details']").focus();
    for (let remainingTabs = 3; remainingTabs > 0 && !await focused(); remainingTabs -= 1) {
        await page.keyboard.press("Tab");
    }
    assert(await focused(), "Tab could not reach the paragraph link");
    await page.keyboard.press("Enter");
    assert.equal(await link.evaluate((anchor) => anchor.ownerDocument.location.hash), "#details", "Enter did not follow the link");
    assert.equal(await preview(page).locator("iframe").count(), 0);
    assertSaved("keyboard-fragment-link", canvasSource, await save(page));

    await link.evaluate((anchor) => { anchor.ownerDocument.location.hash = "content"; });
    await link.focus();
    assert(await focused(), "paragraph link could not be focused directly");
    await page.keyboard.press("Enter");
    assert.equal(await link.evaluate((anchor) => anchor.ownerDocument.location.hash), "#details", "Enter did not follow a directly focused link");
    assert(await link.evaluate((anchor) => anchor.isContentEditable), "link text stayed read-only after navigation");
    assertSaved("keyboard-fragment-link-direct-focus", canvasSource, await save(page));
}

function assertSaved(id, expected, saved) {
    if (saved.equals(expected)) return;
    showDifference(id, expected, saved);
    throw new Error("saved bytes differ");
}

function showDifference(id, expected, actual) {
    const wanted = expected.toString("utf8");
    const saved = actual.toString("utf8");
    let offset = 0;
    const length = Math.min(wanted.length, saved.length);
    while (offset < length && wanted[offset] === saved[offset]) offset += 1;
    const snippet = (value) => JSON.stringify(value.slice(Math.max(0, offset - 20), offset + 60));
    console.log(`${id} differs near character ${offset + 1}`);
    console.log(`  expected ${snippet(wanted)}`);
    console.log(`  saved    ${snippet(saved)}`);
}
