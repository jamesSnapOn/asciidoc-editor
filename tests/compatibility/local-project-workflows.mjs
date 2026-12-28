import { projectService, editorDist } from "./project-service.mjs";
// node tests/compatibility/local-project-workflows.mjs --url=http://127.0.0.1:8081/
// Compare the static build with the same editor served from a temporary project.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";
import { chooseCommand, guardProjectSource, openCommandMenu, openFromStart } from "./editor-workflow.mjs";

const staticUrl = new URL(process.argv.find(arg => arg.startsWith("--url="))?.slice(6)
    ?? "http://127.0.0.1:8081/");
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const button = (parent, name) => parent.getByRole("button", { name, exact: true });
const canvas = page => page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");
const browse = page => page.getByTitle("Open project document", { exact: true });
const main = "service guide.adoc";
const second = "topics/night shift.adoc";
const third = "shift checklist.adoc";
const original = "= Service guide\r\n:topic-dir: topics\r\n\r\nCheck the label.\r\n\r\ninclude::{topic-dir}/night shift.adoc[leveloffset=+1]\r\n\r\nInspections\r\n-----------\r\n\r\nKeep this wording.\r\n";
const topic = "= Night shift\n\nRead the log.\n\ninclude::../shift checklist.adoc[leveloffset=+1]\n"
    + "\nAdditional notes.\n".repeat(70);
const checklist = "= Shift checklist\n\nRecord the reading.\n";
const root = await mkdtemp(join(tmpdir(), "asciidoc-local-project-"));
let browser;
try {
    await mkdir(join(root, "topics"));
    await writeFile(join(root, main), original);
    await writeFile(join(root, second), topic);
    await writeFile(join(root, third), checklist);
    const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAgAAAAGCAIAAABxZ0isAAAAEUlEQVR4nGMQ852EFTEMpAQAX2kt8fDq9f8AAAAASUVORK5CYII=", "base64");
    await writeFile(join(root, "overview.png"), png);
    await writeFile(join(root, "topics", "detail.PNG"), png);
    browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? "chrome" });
    await checkStatic();
    await checkProject(false);
    await checkProject(true);
    await checkInertHtml();
    console.log("Static startup, nested include links, read-only browsing and editable project saves passed without PDF or Source.");
} finally {
    await browser?.close();
    await rm(root, { recursive: true, force: true });
}

async function openEditor(url, allowed, legacy) {
    const context = await browser.newContext({ serviceWorkers: "block" });
    context.setDefaultTimeout(8000);
    await guardProjectSource(context);
    const errors = [];
    context.on("page", page => page.on("pageerror", error => errors.push(error.message)));
    await context.route(/^https?:\/\//, route => {
        const request = route.request();
        const target = new URL(request.url());
        if (target.origin !== url.origin) return route.abort();
        const operation = request.method() + " " + target.pathname;
        if (target.pathname.startsWith("/api/") && !allowed.includes(operation)) {
            errors.push("Unexpected request " + operation);
            return route.abort();
        }
        return route.continue();
    });
    const page = await context.newPage();
    if (legacy) {
        await page.addInitScript(({ key, value }) => localStorage.setItem(key, value), legacy);
    }
    await page.goto(url.href);
    return { context, page, errors };
}

async function checkStatic() {
    const { context, page, errors } = await openEditor(staticUrl, []);
    // The static build starts on the start screen; the main document opens
    // there on its own, without its project.
    await openFromStart(page, { name: main, text: original });
    await checkPage(page, "Service guide", false);
    assert.equal(await browse(page).count(), 0);
    const link = canvas(page).locator("a[data-edit-include]");
    await link.click();
    const folderDialog = page.getByRole("dialog", { name: "Open project" });
    await button(folderDialog, "Choose folder…").waitFor();
    await page.keyboard.press("Escape");
    await folderDialog.waitFor({ state: "detached" });
    const toggle = button(page, "Show included references");
    assert(await toggle.isDisabled());
    const hint = "Open this file from its project so the editor can find the included files.";
    assert.equal(await toggle.getAttribute("aria-description"), hint);
    const message = page.getByRole("status").getByText(hint, {exact: true});
    await message.waitFor();
    const [red, green, blue] = await message.evaluate(node => getComputedStyle(node).color.match(/\d+/g).map(Number));
    assert(red > green && red > blue, "The footer explanation should be red");
    assert.equal(await page.getByRole("status").getByText("No warnings").count(), 0);
    await button(await openCommandMenu(page, "preferences"), "Svenska").click();
    await page.keyboard.press("Escape");
    assert(await button(page, "Visa filreferenser").isDisabled());
    await page.getByRole("status").getByText("Öppna filen från projektet så att redigeraren kan hitta de inkluderade filerna.").waitFor();
    assert.equal(await link.evaluate(node => node.ownerDocument.URL), "about:srcdoc");
    assert.equal(context.pages().length, 1);
    assert.deepEqual(errors, []);
    await context.close();
}

async function checkPage(page, title, editable) {
    await canvas(page).getByRole("heading", { name: title, exact: true }).waitFor();
    assert.equal(new URL(page.url()).searchParams.has("pdf-preview"), false);
    assert.equal(await page.locator("textarea.source:visible").count() > 0, false);
    assert.equal(await button(page, "PDF preview").count(), 0);
    assert.equal(await button(page, "Save to project").count(), editable ? 1 : 0);
}

async function checkProject(editable) {
    const server = spawn(projectService, [
        "--project-root", root, "--document", main, "--no-pdf",
        "--dist", editorDist, "--port", "0",
        ...(editable ? [] : ["--read-only"]),
    ]);
    let diagnostic = "";
    server.stderr.on("data", chunk => { diagnostic = (diagnostic + chunk).slice(-2000); });
    const stopped = once(server, "exit");
    try {
        const lines = createInterface({ input: server.stdout });
        const [banner] = await Promise.race([once(lines, "line", { signal: AbortSignal.timeout(15000) }), stopped]);
        const address = banner?.match?.(/http:\/\/127\.0\.0\.1:\d+\/$/)?.[0];
        assert(address, "Local project did not start at the bare URL. " + diagnostic);
        const allowed = ["GET /api/project", "GET /api/project-files"];
        if (editable) allowed.push("PUT /api/project-file");
        const { context, page, errors } = await openEditor(new URL(address), allowed);
        await checkPage(page, "Service guide", editable);
        assert.equal(page.url(), address);
        // One open file already has a tab, so opening another moves nothing.
        await page.getByRole("tab", { name: main, selected: true }).waitFor();
        assert.equal(await button(page, "Close " + main).count(), 0);
        assert.equal(await page.locator(".file-name:visible").count(), 0);
        const layout = () => page.locator(".asciidoc-editor:not([hidden])").evaluate(host =>
            [".workspace-bar", ".modes", ".preview"].map(part => host.querySelector(part).getBoundingClientRect().y));
        const single = await layout();
        await checkChooser(page);
        if (!editable) {
            const checkReferences = async (label, visible) => {
                const toggle = button(page, label);
                assert.equal(await toggle.getAttribute("aria-pressed"), String(visible));
                assert.equal(await toggle.evaluate(node => node.classList.contains("active")), visible);
            };
            await checkReferences("Show included references", false);
            await button(await openCommandMenu(page, "preferences"), "Svenska").click();
            await page.keyboard.press("Escape");
            await button(page, "Visa filreferenser").click();
            await canvas(page).locator("a[data-edit-include]").waitFor();
            await checkReferences("Visa filreferenser", true);
            await button(page, "Visa filreferenser").click();
            await canvas(page).getByText("Read the log.", { exact: true }).waitFor();
            await checkReferences("Visa filreferenser", false);
            await button(await openCommandMenu(page, "preferences"), "English").click();
            await page.keyboard.press("Escape");
        }
        const night = await followInclude(page, editable, main, second, "Night shift");
        const list = await followInclude(night, editable, second, "../" + third, "Shift checklist");
        await canvas(list).getByText("Record the reading.", { exact: true }).waitFor();
        assert.equal(context.pages().length, 1);
        assert.equal(await page.locator(".document-tabs [role=tab]").count(), 3);
        assert.deepEqual(await layout(), single);
        await button(page, "Close " + third).click();
        await button(page, "Close night shift.adoc").click();
        await canvas(page).locator("a[data-edit-include]").waitFor();
        if (editable) await checkReferenceTools(page);

        // The underlined section would normally trigger a legacy heading check.
        await chooseCommand(page, "document", "Document settings");
        const settings = page.getByRole("form", { name: "Document settings", exact: true });
        await settings.waitFor();
        assert.equal(await settings.getByRole("button", { name: /^Convert (title|headings)/ }).count(), 0);
        await button(settings, "Cancel").click();

        if (editable) {
            await saveEdit(page);
            await typeDuringSave(page);
        } else {
            await browse(page).click();
            const chooser = page.getByRole("group", { name: "Project file chooser", exact: true });
            await button(chooser, "Open topics").click();
            await button(chooser, "Choose night shift.adoc").click();
            await checkPage(page, "Night shift", false);
            await canvas(page).getByText("Read the log.", { exact: true }).waitFor();
            assert.equal(context.pages().length, 1);
            assert.equal(page.url(), address);
            await checkMigration(page, address, allowed);
            assert.equal(await readFile(join(root, main), "utf8"), original);
        }
        assert.equal(await readFile(join(root, second), "utf8"), topic);
        assert.equal(await readFile(join(root, third), "utf8"), checklist);
        assert.deepEqual(errors, []);
        await context.close();
    } finally {
        server.kill();
        await stopped;
    }
}

// Plain clicks should open the target's own editor, leaving the parent's
// preview in place. Read-only projects start with the includes expanded.
async function followInclude(parent, editable, owner, target, title) {
    const url = new URL(parent.url());
    if (!editable) await button(parent, "Show included references").click();
    const link = canvas(parent).locator("a[data-edit-include]");
    const destination = new URL(await link.evaluate(node => node.href));
    assert.equal(destination.origin, url.origin);
    assert.equal(destination.pathname, "/");
    assert.equal(destination.searchParams.get("from"), owner);
    assert.equal(destination.searchParams.get("include"), target);
    await link.press("Alt+Enter");
    const form = parent.getByRole("form", { name: "Edit include", exact: true });
    const open = form.getByRole("link", { name: "Open included file", exact: true });
    await open.waitFor();
    assert.equal(new URL(await open.getAttribute("href"), url).searchParams.get("include"), target);
    assert.equal(await button(form, "Choose project file").count(), editable ? 1 : 0);
    await parent.keyboard.press("Escape");
    await form.waitFor({ state: "hidden" });
    if (owner === main) await link.click();
    else await link.press("Enter");
    await checkPage(parent, title, editable);
    assert.equal(parent.url(), url.href);
    assert.equal(parent.context().pages().length, 1);
    return parent;
}

async function checkChooser(page) {
    const trigger = browse(page);
    await trigger.click();
    const chooser = page.getByRole("group", {name: "Project file chooser"});
    const filter = chooser.getByRole("searchbox");
    await button(chooser, "Open topics").waitFor();
    const box = await chooser.boundingBox(), anchor = await trigger.boundingBox();
    assert(box.y >= anchor.y + anchor.height && Math.abs(box.x - anchor.x) < 20);
    for (const name of ["Up one folder", "Close file chooser", "Open topics", "Choose " + main]) {
        await button(chooser, name).locator("svg.editor-icon").first().waitFor();
    }
    await button(chooser, "Images").click();
    const detail = button(chooser, "Preview detail.PNG");
    await detail.locator(".thumbnail img").evaluate(img => img.decode());
    assert.equal(await chooser.locator(".image-tile").count(), 2);
    assert.equal(await detail.locator("small").textContent(), "topics");
    await filter.fill("*.png");
    await button(chooser, "List view").click();
    await chooser.locator(".image-tile").first().waitFor({state: "detached"});
    assert.equal(await filter.inputValue(), "*.png");
    await button(chooser, "Thumbnails").click();
    await detail.locator(".thumbnail img").evaluate(img => img.decode());
    await button(chooser, "Images").click();
    await button(chooser, "Preview detail.PNG").waitFor();
    assert.equal(await chooser.getByRole("listitem").count(), 2);
    await chooser.getByText("2 matches", {exact: true}).waitFor();
    await filter.fill("topics/DETAI?.pNg");
    await button(chooser, "Preview overview.png").waitFor({state: "hidden"});
    await filter.press("Enter");
    await chooser.locator(".file-preview img").evaluate(img => img.decode());
    assert.equal(await filter.isVisible(), false);
    await button(chooser, "Back to files").click();
    assert.equal(await filter.inputValue(), "topics/DETAI?.pNg");
    await page.waitForFunction(() => document.activeElement.matches(".project-popup input[type=search]"));
    await page.keyboard.press("Escape");
    await chooser.waitFor({state: "hidden"});
    assert(await trigger.evaluate(b => b === document.activeElement));
}

async function checkReferenceTools(page) {
    const frame = canvas(page);
    const link = frame.locator("a[data-edit-include]");
    await link.hover();
    for (const name of ["Open included file", "Edit include", "Remove reference"]) {
        const action = button(frame, name);
        await action.locator('svg.editor-icon[aria-hidden="true"] path').waitFor();
        assert.equal(await action.innerText(), "");
    }
    await button(frame, "Edit include").click();
    const form = page.getByRole("form", { name: "Edit include" });
    await form.getByRole("link", {name: "Open included file"}).click();
    await checkPage(page, "Night shift", true);
    await canvas(page).getByText("Read the log.").click();
    await page.keyboard.press(process.platform === "darwin" ? "Meta+ArrowRight" : "End");
    await page.keyboard.insertText(" Pending.");
    const scroll = await canvas(page).locator("body").evaluate(body => {
        const view = body.ownerDocument.defaultView;
        view.scrollTo(0, 500);
        return view.scrollY;
    });
    assert(scroll > 0);
    await page.getByRole("tab", {name:main}).click();
    await page.keyboard.press("Escape");
    await link.hover();
    await button(frame, "Open included file").click();
    await canvas(page).getByText("Read the log. Pending.").waitFor();
    assert.equal(await canvas(page).locator("body").evaluate(body => body.ownerDocument.defaultView.scrollY), scroll);
    assert.equal(await page.locator(".document-tabs [role=tab]").count(), 2);
    page.once("dialog", dialog => dialog.dismiss());
    await button(page, "Close night shift.adoc").click();
    await canvas(page).getByText("Read the log. Pending.").waitFor();
    await button(page, "Undo (ctrl+Z)").click();
    await canvas(page).getByText("Read the log.", {exact:true}).waitFor();
    await button(page, "Close night shift.adoc").click();
    page.once("dialog", dialog => dialog.dismiss());
    await link.press("Alt+Shift+Enter");
    await link.hover();
    page.once("dialog", dialog => dialog.accept());
    await button(frame, "Remove reference").click();
    await link.waitFor({state:"detached"});
    const [download] = await Promise.all([
        page.waitForEvent("download"), button(page,"Download a copy").click()
    ]);
    const removed = await readFile(await download.path(),"utf8");
    assert.equal(removed,original.replace("include::{topic-dir}/night shift.adoc[leveloffset=+1]\r\n\r\n",""));
    await button(page, "Undo (ctrl+Z)").click();
    await link.waitFor();
    assert.equal(await readFile(join(root, second), "utf8"), topic);
}

async function saveEdit(page) {
    const save = button(page, "Save to project");
    assert(await save.isDisabled());
    await canvas(page).getByText("Check the label.", { exact: true }).click();
    await page.keyboard.press(process.platform === "darwin" ? "Meta+ArrowRight" : "End");
    await page.keyboard.insertText(" Record the serial number.");
    const revised = "Check the label. Record the serial number.";
    await canvas(page).getByText(revised, { exact: true }).waitFor();
    const [response] = await Promise.all([
        page.waitForResponse(r => r.url().endsWith("/api/project-file") && r.request().method() === "PUT"),
        save.click(),
    ]);
    assert.equal(response.status(), 200);
    assert.equal(response.request().postDataJSON().document, main);
    await page.getByRole("status").getByText("No unsaved changes", { exact: true }).waitFor();
    assert.equal(await readFile(join(root, main), "utf8"), original.replace("Check the label.", revised));
    await page.reload();
    await canvas(page).getByText(revised, { exact: true }).waitFor();
    assert(await save.isDisabled());
}

// A save stores the text it was started with. What the writer types meanwhile
// stays unsaved until the next one, in the document and in an included file.
async function typeDuringSave(page) {
    let held;
    await page.route("**/api/project-file", async route => {
        await held;
        await route.fallback();
    });
    const type = async (before, suffix) => {
        await canvas(page).getByText(before, { exact: true }).click();
        await page.keyboard.press(process.platform === "darwin" ? "Meta+ArrowRight" : "End");
        await page.keyboard.insertText(suffix);
        await canvas(page).getByText(before + suffix, { exact: true }).waitFor();
    };
    const status = text => page.getByRole("status").getByText(text, { exact: true }).waitFor();
    await button(page, "Show included references").click();
    await canvas(page).getByText("Read the log.", { exact: true }).waitFor();
    for (const [file, text, save, saving, partly, saved] of [
        [main, "Check the label. Record the serial number.", "Save to project", "Saving to project…", null, "No unsaved changes"],
        [second, "Read the log.", "Save included edits", "Saving included edits…",
            "Saved the submitted edits. Newer included edits are still pending.", "Included edits saved."],
    ]) {
        const before = await readFile(join(root, file), "utf8");
        await type(text, " First.");
        let release;
        held = new Promise(resolve => { release = resolve; });
        await button(page, save).click();
        assert(await button(page, saving).isDisabled());
        await type(text + " First.", " Second.");
        release();
        await button(page, save).waitFor();
        if (partly) await status(partly);
        assert.equal(await readFile(join(root, file), "utf8"), before.replace(text, text + " First."));
        await canvas(page).getByText(text + " First. Second.", { exact: true }).waitFor();
        assert(await button(page, save).isEnabled());
        await button(page, save).click();
        await status(saved);
        assert.equal(await readFile(join(root, file), "utf8"), before.replace(text, text + " First. Second."));
    }
    await page.unroute("**/api/project-file");
    await writeFile(join(root, second), topic);
}

// Raw HTML shows on the canvas but never runs: a script there could use the
// editor's own access to change project files.
async function checkInertHtml() {
    const name = "raw html.adoc";
    await writeFile(join(root, name), `= Raw HTML

Before.

++++
<p id="raw">Shown as written.</p>
<img src="missing.png" onerror="top.injected = 'image'">
<svg onload="top.injected = 'svg'"></svg>
<iframe srcdoc="<script>top.injected = 'frame'</script>"></iframe>
<iframe src="javascript:top.injected = 'frame address'"></iframe>
<object type="text/html" data="data:text/html,<script>top.injected = 'object'</script>"></object>
<a id="link" href="javascript:top.injected = 'link'">Link</a>
<a id="handler" onclick="top.injected = 'click'">Handler</a>
++++
`);
    const server = spawn(projectService, ["--project-root", root, "--document", name, "--no-pdf",
        "--dist", editorDist, "--port", "0"], { stdio: ["ignore", "pipe", "inherit"] });
    try {
        const [banner] = await once(createInterface({ input: server.stdout }), "line", { signal: AbortSignal.timeout(15000) });
        const url = new URL(banner.match(/http:\/\/127\.0\.0\.1:\d+\/$/)[0]);
        const context = await browser.newContext({ serviceWorkers: "block" });
        const page = await context.newPage();
        await page.goto(url.href);
        await canvas(page).locator("#raw").getByText("Shown as written.", { exact: true }).waitFor();
        for (const id of ["#link", "#handler"]) await canvas(page).locator(id).evaluate(node => node.click());
        await page.waitForTimeout(500);
        assert.equal(await page.evaluate(() => window.injected), undefined);
        await context.close();
    } finally {
        server.kill();
    }
}

// A draft from an old publishing profile must survive a local file import.
// Use a fresh browser context so the origin starts with only the old key.
async function checkMigration(originalPage, address, allowed) {
    const { id, draftId } = await originalPage.evaluate(() => fetch("/api/project").then(r => r.json()));
    assert(draftId && draftId !== id);
    const { page, context, errors } = await openEditor(new URL(address), allowed, {
        key: "asciidoc-editor.pdf-preview." + id, value: "= Recovered guide\n\nOld notes.\n",
    });
    try {
        await checkPage(page, "Recovered guide", false);
        await canvas(page).getByText("Old notes.", { exact: true }).click();
        await page.keyboard.press(process.platform === "darwin" ? "Meta+ArrowRight" : "End");
        await page.keyboard.insertText(" Rechecked.");
        await canvas(page).getByText("Old notes. Rechecked.", { exact: true }).waitFor();
        await page.getByText("Saving draft…", { exact: true }).waitFor({ state: "hidden" });
        await page.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
            name: "unrelated.adoc", mimeType: "text/plain", buffer: Buffer.from("= Unrelated\n\nPage.\n"),
        });
        await canvas(page).getByRole("heading", { name: "Unrelated" }).waitFor();
        assert.equal(await page.getByText("Saving draft…", { exact: true }).count(), 0);
        await page.reload();
        await canvas(page).getByText("Old notes. Rechecked.", { exact: true }).waitFor();
        assert.deepEqual(errors, []);
    } finally {
        await context.close();
    }
}
