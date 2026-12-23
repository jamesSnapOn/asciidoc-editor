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
    const outline = button(dock, "Outline");
    const properties = button(dock, "Properties");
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
    await properties.click();
    await context.waitFor();
    assert.equal(await properties.getAttribute("aria-pressed"), "true");
    assert.equal(await nav.isVisible(), false);
    await outline.click();
    await nav.waitFor();
    assert.equal(await outline.getAttribute("aria-pressed"), "true");
    assert.equal(await context.isVisible(), false);
    await button(nav, "Getting started").click();
    const heading = canvas(page).getByRole("heading", { name: "Getting started", exact: true });
    await context.waitFor();
    assert(await heading.evaluate(el => el === el.ownerDocument.activeElement), "outline focuses its heading");
    assert.equal(await properties.getAttribute("aria-pressed"), "true");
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
    const links = outline.locator("button[data-depth]");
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
