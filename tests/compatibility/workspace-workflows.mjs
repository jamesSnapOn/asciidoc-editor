// Run against the standalone editor in a fresh browser context:
// node tests/compatibility/workspace-workflows.mjs --url=http://127.0.0.1:8084/
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { chooseCommand, downloadDraft, openCommandMenu, openFromStart, watchSource } from "./editor-workflow.mjs";

const url = new URL(process.argv.slice(2).find(arg => arg.startsWith("--url="))?.slice(6)
    ?? "http://127.0.0.1:8081/");
const projectUrl = process.argv.find(arg => arg.startsWith("--project-url="))?.slice(14);
const modulePath = process.env.PLAYWRIGHT_MODULE;
const { chromium } = await import(modulePath ? pathToFileURL(resolve(modulePath)).href : "playwright");
const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? "chrome" });
const button = (parent, name) => parent.getByRole("button", { name, exact: true });
const canvas = page => page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");
const paragraph = page => canvas(page).locator(".paragraph p").first();

try {
    const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    page.setDefaultTimeout(8000);
    const violations = await watchSource(page);
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    await page.goto(url.href, { waitUntil: "domcontentloaded" });
    // The editor's own sample document, opened from the start screen.
    const sample = await readFile(new URL("../../assets/sample.adoc", import.meta.url));
    await openFromStart(page, { name: "sample.adoc", text: sample });
    await canvas(page).getByRole("heading", { name: "AsciiDoc Editor", exact: true }).waitFor();
    assert.equal(await button(page, "Rich text").getAttribute("aria-pressed"), "true");
    assert.equal(await button(page, "Source").getAttribute("aria-pressed"), "false");
    assert.equal(await page.locator("textarea.source").isVisible(), false);
    // A mouse-opened menu must also close before the canvas receives focus.
    await openCommandMenu(page, "document");
    await page.keyboard.press("Escape");
    await page.locator(".workspace-bar details[open]").waitFor({ state: "detached" });
    await exerciseDock(page);
    for (const [width, height] of [[1440, 900], [1280, 800], [1024, 768], [900, 760]]) {
        await page.setViewportSize({ width, height });
        await checkLayout(page);
        await checkPanel(page);
        console.log(`Workspace fits at ${width} × ${height} and opening settings preserves the page position`);
    }
    await exerciseMenus(page);
    await exercisePanels(page);
    await formatSelection(page);
    await exerciseRollover(page);
    if (projectUrl) await exercisePublication(page);
    await exerciseOutline(page);
    await exerciseBorders(browser);
    await exerciseEmbedded(page);
    assert.deepEqual(violations, [], "Source was used during a visual workflow");
    assert.deepEqual(errors, [], "uncaught errors in the workspace");
    console.log("Side panel, outline navigation, menus, keyboard controls, formatting and undo passed with Source hidden");
} finally {
    await browser.close();
}

async function exerciseDock(page) {
    const dock = page.locator(".selection-dock");
    const toggle = button(page, "Toggle side panel");
    const nav = dock.getByRole("navigation", { name: "Document outline" });
    const context = dock.locator(".toolbar.context");
    await dock.waitFor();
    assert.equal(await toggle.getAttribute("aria-expanded"), "true");
    await toggle.click();
    await dock.waitFor({ state: "hidden" });
    assert.equal(await toggle.getAttribute("aria-expanded"), "false");
    await toggle.click();
    await dock.waitFor();
    assert.equal(await toggle.getAttribute("aria-expanded"), "true");
    await nav.waitFor();
    await context.getByText("Select text or an object on the page to see its editing tools.").waitFor();
    await button(nav, "Getting started").click();
    const heading = canvas(page).getByRole("heading", { name: "Getting started", exact: true });
    await button(context, "Section properties").waitFor();
    assert(await heading.evaluate(el => el === el.ownerDocument.activeElement), "outline focuses its heading");
    assert(await nav.isVisible(), "Outline and Properties are shown together");
}

// Outline lists every part of the document. Choosing one makes it the active
// part on the page and shows what can be changed about it.
async function exerciseOutline(page) {
    const text = `= Pump check

Read this first.

== Setup

* Open the valve
* Wait
+
Attached advice.

.Readings
|===
|Point |Value

|Inlet |4 bar
|===

image::missing.png[Floor plan]

[WARNING]
====
Hot surface.
====

=== Start

[source,sh]
----
start --now
----

[%collapsible]
.More
====
Folded text.
====

'''

Last words.
`;
    await page.locator('.asciidoc-editor:not([hidden]) input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
        name: "pump check.adoc", mimeType: "text/plain", buffer: Buffer.from(text),
    });
    const frame = canvas(page);
    await frame.getByRole("heading", { name: "Pump check", exact: true }).waitFor();
    const dock = page.locator(".asciidoc-editor:not([hidden]) .selection-dock");
    const nav = dock.getByRole("navigation", { name: "Document outline" });
    const context = dock.locator(".toolbar.context");
    const entries = () => nav.locator("[data-depth]").evaluateAll(items => items.map(item =>
        "  ".repeat(item.dataset.depth - 1) + (item.getAttribute("aria-label") ?? item.textContent)));
    await nav.getByRole("button", {name: "Pump check", exact: true}).waitFor();
    assert.deepEqual(await entries(), [
        "Pump check",
        "  Paragraph: Read this first.",
        "  Setup",
        "    Bulleted list: Open the valve",
        "      Paragraph: Attached advice.",
        "    Table: Readings",
        "    Image: Floor plan",
        "    Warning: Hot surface.",
        "      Paragraph: Hot surface.",
        "    Start",
        "      Code block: start --now",
        "      Collapsible block: More",
        "        Paragraph: Folded text.",
        "      Thematic break",
        "      Paragraph: Last words.",
    ]);
    const marked = () => nav.locator("[aria-current=true]").evaluateAll(items =>
        items.map(item => item.getAttribute("aria-label") ?? item.textContent));
    const expectMarked = async name => {
        for (const end = Date.now() + 5000; Date.now() < end; await page.waitForTimeout(50)) {
            if ((await marked()).join() === name) return;
        }
        assert.deepEqual(await marked(), [name]);
    };
    // The caret goes into the text of a container, so that text is current.
    for (const [entry, target, command, current = entry] of [
        ["Paragraph: Read this first.", ".paragraph p", "Paragraph properties"],
        ["Bulleted list: Open the valve", ".ulist p", "Insert item after"],
        ["Table: Readings", "table.tableblock th", "Insert row after"],
        ["Image: Floor plan", ".imageblock", "Edit image"],
        ["Warning: Hot surface.", ".admonitionblock .paragraph p", "Container style", "Paragraph: Hot surface."],
        ["Code block: start --now", ".listingblock pre", "Callouts"],
        ["Collapsible block: More", "details .paragraph p", "Container style", "Paragraph: Folded text."],
        ["Thematic break", "[data-edit-break]", "Organize block"],
        ["Start", "h3", "Section properties"],
    ]) {
        await button(nav, entry).click();
        await context.waitFor();
        const active = frame.locator(target).first();
        assert(await active.evaluate(node => node === node.ownerDocument.activeElement
            || node.ownerDocument.activeElement.matches("ul, ol") && node.ownerDocument.activeElement.contains(node)),
        `${entry} is active on the page`);
        assert(await active.evaluate(node => node.checkVisibility()), `${entry} is visible`);
        await context.getByText(command, { exact: true }).first().waitFor();
        await expectMarked(current);
        assert.deepEqual(await marked(), [current]);
    }
    // It works the other way too: the outline follows the caret and the text.
    const last = frame.getByText("Last words.", {exact: true});
    await nav.evaluate(tree => { tree.scrollTop = 0; });
    await last.click();
    await expectMarked("Paragraph: Last words.");
    // The outline scrolls to the current part in the next frame.
    await page.waitForFunction(() => {
        const tree = document.querySelector(".asciidoc-editor:not([hidden]) .section-tree");
        const [shown, entry] = [tree, tree.querySelector("[aria-current=true]")].map(node => node.getBoundingClientRect());
        return entry.top >= shown.top - 1 && entry.bottom <= shown.bottom + 1;
    });
    await last.press("End");
    await page.keyboard.type(" Done");
    await expectMarked("Paragraph: Last words. Done");
    const only = button(dock, "Headings only");
    await only.click();
    assert.equal(await only.getAttribute("aria-pressed"), "true");
    assert.deepEqual(await entries(), ["Pump check", "  Setup", "    Start"]);
    await expectMarked("Start");
    await only.click();
    await expectMarked("Paragraph: Last words. Done");
    assert.equal((await entries()).length, 15);
    await button(nav, "Start").click();
}

// Vertical scrolling is intentional in the dock. Toolbar controls, including
// their labels, must fit in their row and stay reachable without scrolling.
async function assertFits(area, description) {
    await area.waitFor();
    const failures = await area.evaluate(container => {
        const bounds = container.getBoundingClientRect();
        const problems = [];
        const dock = container.closest(".selection-dock");
        if (bounds.left < -1 || bounds.right > innerWidth + 1 || container.scrollWidth > container.clientWidth + 1) {
            problems.push(`horizontal overflow in ${container.className} (${container.scrollWidth}/${container.clientWidth})`);
        }
        if (!dock && (bounds.top < -1 || bounds.bottom > innerHeight + 1)) problems.push("row outside viewport");
        const controls = container.querySelectorAll("button, summary, label[role=button]");
        for (const control of controls) {
            const box = control.getBoundingClientRect();
            // Chromium can measure descendants of a closed details element.
            if (!box.width || !box.height || !control.checkVisibility()) continue;
            const label = control.title || control.innerText.trim() || control.getAttribute("aria-label");
            if (box.left < bounds.left - 1 || box.right > bounds.right + 1 ||
                (!dock && (box.top < bounds.top - 1 || box.bottom > bounds.bottom + 1))) {
                problems.push(`${label} exceeds bounds`);
            }
            if (control.scrollWidth > control.clientWidth + 1 || control.scrollHeight > control.clientHeight + 1) {
                problems.push(`${label} clipped (${control.scrollWidth} × ${control.scrollHeight} in ${control.clientWidth} × ${control.clientHeight})`);
            }
            if (!dock && !control.matches(":disabled") &&
                !control.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2))) {
                problems.push(`${label} obscured`);
            }
        }
        return problems;
    });
    assert.deepEqual(failures, [], description);
}

async function checkLayout(page) {
    const width = page.viewportSize().width;
    const frame = canvas(page);
    const context = page.locator(".toolbar.context");
    for (const [target, command] of [
        [frame.locator(".ulist li p").first(), "Insert item after"],
        [frame.locator("table.tableblock td").first(), "Table properties"],
    ]) {
        await target.click();
        await button(context, command).waitFor();
        await assertFits(context, `${width}px / properties for ${command}`);
        for (const row of ["file-row", "command-row"]) {
            await assertFits(page.locator(`.workspace-bar .${row}`), `${width}px / ${row}`);
        }
    }
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), "workspace should fit the viewport");
}

async function checkPanel(page) {
    const text = paragraph(page);
    await text.click();
    const before = await text.boundingBox();
    await chooseCommand(page, "document", "Document settings");
    const settings = page.getByRole("form", { name: "Document settings", exact: true });
    const title = settings.getByRole("textbox", { name: "Title", exact: true });
    await title.waitFor();
    assert(await settings.evaluate(form => form.scrollWidth <= form.clientWidth + 1), "settings fit their panel");
    assert.equal(await title.inputValue(), "AsciiDoc Editor");
    assert.deepEqual(await text.boundingBox(), before, "opening properties must not move or reflow the document");
    await title.press("Escape");
    await settings.waitFor({ state: "hidden" });
    assert.deepEqual(await text.boundingBox(), before, "canceling properties must leave the document in place");
}

async function exerciseMenus(page) {
    const bar = page.locator(".workspace-bar");
    const opened = bar.locator("details.command-menu[open]");
    const expectOpen = async (...groups) => {
        assert.deepEqual(await opened.evaluateAll(nodes => nodes.map(n => n.dataset.commandMenu)), groups);
    };
    await paragraph(page).click();
    for (const group of ["style", "text", "insert", "document", "review"]) {
        const menu = await openCommandMenu(page, group);
        await expectOpen(group);
        await assertFits(menu.locator(".command-list"), `open ${group} menu`);
    }
    await page.keyboard.press("Escape");
    await expectOpen();
    await openCommandMenu(page, "insert");
    await page.locator(".asciidoc-editor > .status").click();
    await expectOpen();
    await openCommandMenu(page, "review");
    await paragraph(page).click();
    await expectOpen();
    await page.keyboard.press("Alt+F10");
    assert.equal(await bar.locator(".command-row :focus").count(), 1, "Alt+F10 reaches the toolbar from the canvas");
    const menu = bar.locator('[data-command-menu="insert"]');
    const trigger = menu.locator("summary");
    await trigger.focus();
    await page.keyboard.press("ArrowDown");
    await expectOpen("insert");
    const enabled = menu.locator("button:enabled");
    const last = await enabled.count() - 1;
    assert(last > 1, "Insert offers multiple actions");
    const focused = async index => assert(await enabled.nth(index).evaluate(el => el === document.activeElement),
        `Insert should focus enabled command ${index + 1}`);
    await focused(0);
    for (const [key, index] of [["ArrowDown", 1], ["End", last], ["ArrowDown", 0], ["ArrowUp", last], ["Home", 0]]) {
        await page.keyboard.press(key);
        await focused(index);
    }
    await page.keyboard.press("Escape");
    await expectOpen();
    assert(await trigger.evaluate(el => el === document.activeElement), "Escape returns focus to the menu trigger");
    await page.keyboard.press("ArrowUp");
    await focused(last);
    await page.keyboard.press("Tab");
    await expectOpen();
    assert.equal(await bar.locator('[data-command-menu="document"] summary:focus').count(), 1);

}

async function exercisePanels(page) {
    await page.setViewportSize({ width: 1100, height: 640 });
    const text = paragraph(page);
    for (const [group, command] of [
        ["insert", "Insert block…"], ["insert", "Insert inline element…"],
        ["insert", "Insert equation…"], ["insert", "Add section"],
        ["document", "Document attributes"], ["document", "PDF publishing layout…"],
        ["review", "Review comments…"], ["toolbar", "Insert an image"],
        ["toolbar", "Insert a link"], ["toolbar", "Find and replace…"],
        ["list", "List properties"], ["table", "Table properties"], ["table", "Cell properties"]
    ]) {
        const target = group === "list" ? canvas(page).locator(".ulist li p").first()
            : group === "table" ? canvas(page).locator("table.tableblock td").first() : text;
        await target.click();
        const before = await target.boundingBox();
        if (group === "toolbar") await page.getByTitle(command, { exact: true }).click();
        else if (group === "list" || group === "table") await button(page.locator(".toolbar.context"), command).click();
        else await chooseCommand(page, group, command);
        const panel = page.locator(".panel:visible");
        await panel.waitFor();
        assert(await panel.evaluate(form => form.scrollWidth <= form.clientWidth + 1), command + " should fit the side panel");
        assert.deepEqual(await target.boundingBox(), before, command + " should leave the page in place");
        const paper = await page.locator(".preview iframe").boundingBox();
        assert(paper.x + paper.width <= (await panel.boundingBox()).x, command + " overlaps the paper");
        await page.keyboard.press("Escape");
        await panel.waitFor({ state: "hidden" }).catch(() => assert.fail("Escape did not close " + command));
    }
    console.log("13 property panels fit and close with Escape without reflowing the page");
}

async function formatSelection(page) {
    const text = paragraph(page);
    const phrase = "A Rust";
    await text.click({ position: { x: 4, y: 10 } });
    await page.keyboard.press("Home");
    for (const character of phrase) await page.keyboard.press("Shift+ArrowRight");
    const selected = () => text.evaluate(el => el.ownerDocument.getSelection().toString());
    assert.equal(await selected(), phrase);
    await openCommandMenu(page, "text");
    assert.equal(await selected(), phrase, "opening a menu keeps selected text");
    await page.keyboard.press("Escape");
    await page.locator(".workspace-bar details[open]").waitFor({ state: "detached" });
    assert.equal(await selected(), phrase, "canceling a menu keeps selected text");
    await chooseCommand(page, "text", "Highlight");
    await text.locator("mark").waitFor();
    assert.equal(await text.locator("mark").textContent(), phrase);
    const saved = await downloadDraft(page);
    const chunks = [];
    for await (const chunk of await saved.createReadStream()) chunks.push(chunk);
    assert.match(Buffer.concat(chunks).toString(), /##A Rust## \+ WebAssembly/);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    await text.locator("mark").waitFor({ state: "detached" });
    assert.match(await text.textContent(), /^A Rust \+ WebAssembly/);
}

// Locator.click() can teleport to the pencil and miss an intervening hover
// on the enclosing paragraph. Walk across the gap with a real mouse instead.
async function exerciseRollover(page) {
    const source = "= Rollover\n\nimage:missing-detail.png[Side view]\n\nSee https://example.com[Details]\n";
    await page.locator('.asciidoc-editor:not([hidden]) input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
        name: "rollover.adoc", mimeType: "text/plain", buffer: Buffer.from(source),
    });
    const frame = canvas(page);
    const image = frame.locator('[data-edit-inline-macro] img[alt="Side view"]');
    const link = frame.getByRole("link", {name: "Details", exact: true});
    const overlay = frame.locator("#ade-preview-action");
    async function approach(target, label, side) {
        await target.hover();
        await button(frame, label).waitFor();
        const box = await target.boundingBox();
        const pencil = await overlay.boundingBox();
        const edge = side === "right" ? box.x + box.width : box.x;
        const near = side === "right" ? pencil.x : pencil.x + pencil.width;
        assert(side === "right" ? near > edge : near < edge, "expected the pencil on the " + side);
        const y = pencil.y + pencil.height / 2;
        await page.mouse.move((edge + near) / 2, y, {steps: 12});
        await page.waitForTimeout(300); // longer than normal overlay dismissal
        assert.equal(await overlay.getAttribute("aria-label"), label, "crossing the gap changed the action");
        assert.deepEqual(await overlay.boundingBox(), pencil);
        return {x: pencil.x + pencil.width / 2, y};
    }

    // Continue into the same paragraph without entering the button.
    const gap = await approach(image, "Edit inline element", "right");
    await page.mouse.move(gap.x + 60, gap.y);
    await button(frame, "Delete block").waitFor();

    const edit = await approach(image, "Edit inline element", "right");
    await page.mouse.move(edit.x, edit.y, {steps: 12});
    await page.mouse.click(edit.x, edit.y);
    const field = page.getByLabel("Image path or URL", {exact: true});
    assert.equal(await field.inputValue(), "missing-detail.png");
    await field.press("Escape");
    await field.waitFor({state: "hidden"});

    // Simulate a template with the link against the right edge of the page.
    await link.evaluate(a => {
        const p = a.closest("p");
        p.style.textAlign = "right";
        p.style.width = (a.ownerDocument.documentElement.clientWidth - p.getBoundingClientRect().left - 10) + "px";
    });
    const other = await approach(link, "Edit link", "left");
    await page.mouse.move(other.x, other.y, {steps: 12});
    await page.mouse.click(other.x, other.y);
    const label = page.getByPlaceholder("What the link says");
    assert.equal(await label.inputValue(), "Details");
    await label.press("Escape");
    await label.waitFor({state: "hidden"});
    const download = await downloadDraft(page);
    const chunks = [];
    for await (const chunk of await download.createReadStream()) chunks.push(chunk);
    assert.equal(Buffer.concat(chunks).toString(), source);
    console.log("Both pencil placements survive slow pointer travel and Escape preserves the draft");
}

// A project can contain headings that do not have a writable line in the
// root document. Verify navigation against what the writer actually sees.
async function exercisePublication(page) {
    await page.goto(projectUrl);
    const frame = canvas(page);
    const headings = frame.locator("#content :is(h1,h2,h3,h4,h5,h6)");
    await headings.nth(1).waitFor();
    const outline = page.getByRole("navigation", { name: "Document outline" });
    await outline.locator("[data-depth]").nth(1).waitFor();
    const names = await headings.evaluateAll(items => items.map(h => h.textContent.trim()).filter(Boolean));
    const links = outline.locator("button[data-heading]");
    assert.deepEqual(await links.allTextContents(), names);
    const index = await headings.evaluateAll(items => items.findLastIndex(h =>
        h.textContent.trim() && !h.hasAttribute("data-edit-line") && h.getBoundingClientRect().top > innerHeight));
    assert(index > 0, "use a publication with a non-local heading below the fold");
    await links.nth(index).click();
    assert(await headings.nth(index).evaluate(h => {
        const bounds = h.getBoundingClientRect();
        return bounds.top >= -1 && bounds.top < innerHeight;
    }), "the selected included heading is visible");
    for (const width of [1440, 1100, 1024]) {
        await page.setViewportSize({ width, height: 640 });
        for (const row of ["file-row", "command-row"]) {
            await assertFits(page.locator(`.workspace-bar .${row}`), `publishing / ${width}px / ${row}`);
        }
    }
    await button(page, "New document").click();
    const form = page.getByRole("form", { name: "Document settings", exact: true });
    await form.waitFor();
    assert(await form.evaluate(f => f.scrollWidth <= f.clientWidth + 1), "project templates fit their panel");
    await form.getByLabel("Title", {exact: true}).press("Escape");
    await form.waitFor({state: "hidden"});
    console.log(`Matched ${names.length} publication headings and navigated to an included section`);
}

// Mount the public API in a narrow host, independent of the desktop shell.
// The page is fulfilled locally so the application never navigates a real site.
// Both borders of the side panel can be dragged, or moved with the keyboard.
// Their places are kept with the user's other settings.
async function exerciseBorders(browser) {
    const page = await browser.newPage({viewport: {width: 2200, height: 1300}});
    page.setDefaultTimeout(7500);
    const load = async () => {
        await page.goto(url.href);
        await openFromStart(page, {name: "borders.adoc", text: "= Borders\n\nKeep the caret here.\n"});
        await paragraphOf(page).waitFor();
    };
    const shown = page.locator(".asciidoc-editor:not([hidden])");
    const paragraphOf = page => page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe").getByText("Keep the caret here.");
    const dock = shown.locator(".selection-dock"), outline = dock.locator(".dock-outline");
    const side = page.getByRole("separator", {name: "Resize side panel", exact: true});
    const split = page.getByRole("separator", {name: "Resize Outline and Properties", exact: true});
    const sizes = async () => ({width: (await dock.boundingBox()).width, outline: (await outline.boundingBox()).height});
    const near = (actual, expected, message) => assert(Math.abs(actual - expected) <= 2, `${message}: ${actual}, expected ${expected}`);
    const stored = () => page.evaluate(() => JSON.parse(localStorage.getItem("ade_settings")).sidePanel);
    const drag = async (handle, x, y) => {
        const box = await handle.boundingBox();
        const from = [box.x + box.width / 2, box.y + box.height / 2];
        await page.mouse.move(...from);
        await page.mouse.down();
        await page.mouse.move(from[0] + x / 2, from[1] + y / 2);
        await page.mouse.move(from[0] + x, from[1] + y);
        await page.mouse.up();
        // The size is saved in the frame after the one that applies it.
        await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
    };
    await load();
    await paragraphOf(page).click();
    const before = await sizes();
    assert.equal(await stored(), undefined);
    // Over the document, whose frame would otherwise take the pointer.
    await drag(side, -260, 0);
    await drag(split, 0, 170);
    const wide = await sizes();
    near(wide.width, before.width + 260, "the panel is wider");
    near(wide.outline, before.outline + 170, "Outline is taller");
    assert(await paragraphOf(page).evaluate(node => node.ownerDocument.activeElement.contains(node)), "dragging keeps the caret");
    await button(dock.locator(".toolbar.context"), "Paragraph properties").waitFor();
    near((await stored()).width, wide.width, "the width is saved");

    // A document in another tab has the same panel.
    const chooser = shown.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]');
    await chooser.setInputFiles({name: "second.adoc", mimeType: "text/plain", buffer: Buffer.from("= Second\n\nKeep the caret here.\n")});
    await page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe").getByRole("heading", {name: "Second"}).waitFor();
    assert.deepEqual(await sizes(), wide, "opening another document leaves the borders in place");
    await load();
    near((await sizes()).width, wide.width, "the width is remembered");
    near((await sizes()).outline, wide.outline, "the division is remembered");

    // Neither section, nor the document, can be dragged away.
    await drag(split, 0, 2000);
    const properties = await dock.locator(".dock-properties").boundingBox();
    assert(properties.height >= 130, `Properties keeps ${properties.height}px`);
    await drag(split, 0, -2000);
    assert((await sizes()).outline >= 100);
    await drag(side, -3000, 0);
    near((await sizes()).width, 2200 * .6, "the document keeps two fifths of the window");
    near((await stored()).width, 2200 * .6, "the saved width is the one on screen");
    await drag(side, 3000, 0);
    near((await sizes()).width, 310, "the narrowest panel");

    await split.focus();
    const low = (await sizes()).outline;
    await page.keyboard.press("ArrowDown");
    await page.waitForFunction(low => document.querySelector(".asciidoc-editor:not([hidden]) .dock-outline").getBoundingClientRect().height > low + 20, low);
    await side.focus();
    await page.keyboard.press("ArrowLeft");
    await page.waitForFunction(() => document.querySelector(".asciidoc-editor:not([hidden]) .selection-dock").getBoundingClientRect().width > 330);
    await side.dblclick();
    await split.dblclick();
    await page.waitForFunction(() => Object.keys(JSON.parse(localStorage.getItem("ade_settings")).sidePanel).length === 0);
    assert.deepEqual(await sizes(), before, "double-click restores both borders");
    await page.close();
}

async function exerciseEmbedded(page) {
    const moduleUrl = await page.locator('link[rel=modulepreload][href*="asciidoc-editor"]').getAttribute("href");
    const wasmUrl = await page.locator('link[rel=preload][href$=".wasm"]').getAttribute("href");
    const fixture = new URL("/workspace-test-host", url).href;
    await page.route(fixture, route => route.fulfill({
        contentType: "text/html",
        body: '<!doctype html><main id="mount" style="position:fixed;inset:0 auto auto 0;z-index:99;width:535px;height:525px"></main>'
    }));
    await page.goto(fixture);
    await page.evaluate(async ({moduleUrl, wasmUrl}) => {
        const { default: init, mount } = await import(moduleUrl);
        await init({module_or_path: wasmUrl});
        window.testMount = mount;
    }, {moduleUrl, wasmUrl});
    const host = page.locator("#mount");
    for (const [ids, group] of [[["rule"], "insert"], [["documentSettings"], "document"], [["headings"], "style"], [[], null]]) {
        await page.evaluate(show => {
            window.editor?.destroy();
            window.editor = window.testMount("#mount", {toolbar: {show}, value: "= Workshop\n\nBody."});
        }, ids);
        await host.frameLocator(".preview iframe").locator("h1").waitFor();
        if (group) {
            const menu = await openCommandMenu(host, group);
            const popup = await menu.locator(".command-list").boundingBox();
            const parent = await host.boundingBox();
            assert(popup.x >= parent.x && popup.x + popup.width <= parent.x + parent.width
                && popup.y + popup.height <= parent.y + parent.height, group + " menu fits its host");
            await page.keyboard.press("Escape");
            await menu.locator(".command-list").waitFor({state: "hidden"});
        } else {
            assert.equal(await host.locator(".workspace-bar").count(), 0);
            const dock = host.locator(".selection-dock");
            assert(!(await dock.isVisible()));
            await button(host, "Toggle side panel").click();
            await dock.waitFor();
            await button(host, "Toggle side panel").click();
            await dock.waitFor({state: "hidden"});
        }
    }
    await page.evaluate(() => {
        window.editor.setValue("= Temporary draft\n\nFinal edit.");
    });
    await host.frameLocator(".preview iframe").getByText("Final edit.", {exact: true}).waitFor();
    await page.evaluate(() => window.editor.destroy());
    // Unmount while the initial render is pending and let its debounce elapse.
    await page.evaluate(() => {
        const editor = window.testMount("#mount", {toolbar: {show: []}, value: "= Temporary"});
        requestAnimationFrame(() => editor.destroy());
    });
    await page.waitForTimeout(300);
    assert.equal(await host.locator("iframe").count(), 0);
    console.log("Embedded menu placement, panel toggling and cleanup passed");
}
