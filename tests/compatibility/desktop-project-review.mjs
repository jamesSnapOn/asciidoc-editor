// Maintainers-only: exercises one document from the private sample project
// through the desktop host's loopback URL. It expects that project's exact
// paths and text, so it fails with any other project.
// node tests/compatibility/desktop-project-review.mjs --url=http://127.0.0.1:8081/
// Set PDFTOTEXT to the Poppler executable for additional checks of the published text.
import assert from "node:assert/strict";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { chooseCommand, guardProjectSource } from "./editor-workflow.mjs";
import { extractPdfText } from "./pdf-text.mjs";

const disposable = process.env.DISPOSABLE_DESKTOP_SESSION;
const start = new URL(disposable ?? process.argv.find(arg => arg.startsWith("--url="))?.slice(6)
    ?? "http://127.0.0.1:8081/");
if (disposable) assert(start.pathname.startsWith("/_start/"));
assert(start.protocol === "http:" && start.hostname === "127.0.0.1", "Expected a local desktop host");
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? "chrome" });
const button = (parent, name) => parent.getByRole("button", { name, exact: true });
const canvas = page => page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");
const manual = "Documents/TEAA0547Y56A1_IM_Flush_Frame_en-GB.asc";
const about = "topics/About-This-Document_TR_DO_IM.adoc";
const nested = "Abbreviations.adoc";
const title = /DriveOver Flush Frame.*Installation Manual/;

try {
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    // Playwright's built-in blocker reads navigator.serviceWorker in every
    // frame. Chrome denies that getter inside the sandboxed PDF viewer.
    await context.addInitScript(() => {
        if (typeof ServiceWorkerContainer !== "undefined") {
            ServiceWorkerContainer.prototype.register = async () => {
                throw new Error("Service worker registration is disabled in this test");
            };
        }
    });
    context.setDefaultTimeout(45000);
    await guardProjectSource(context);
    const errors = [];
    context.on("page", page => page.on("pageerror", error => {
        const description = String(error.stack || error.message).replace(/\/_start\/[^\s]+/g, "/_start/[redacted]");
        console.error(error.name, description.slice(0, 1000));
        errors.push(error.name);
    }));
    context.on("response", response => {
        const path = new URL(response.url()).pathname;
        if (response.status() >= 400 && path.startsWith("/_ade-project/")) {
            errors.push(`HTTP ${response.status()} for ${path}`);
        }
    });
    await context.route(/^https?:\/\//, route => {
        const request = route.request();
        const url = new URL(request.url());
        // Only the disposable ZIP test can write a single, named topic.
        const testSave = disposable && request.method() === "PUT" && url.pathname === "/api/project-file"
            && request.postDataJSON().document === "topics/" + nested;
        if (url.origin !== start.origin || (!testSave && !["GET", "HEAD", "POST"].includes(request.method()))
            || (!disposable && url.pathname === "/api/writer-template")) {
            errors.push("Unexpected resource or write");
            return route.abort();
        }
        return route.continue();
    });
    const page = await context.newPage();
    // The launcher can supply a one-time URL. Don't echo it in diagnostics.
    const opened = await page.goto(start.href, { waitUntil: "domcontentloaded" }).catch(() => null);
    assert(opened?.ok(), "The desktop host could not open the project");
    const location = new URL(page.url());
    assert.equal(location.origin, start.origin);
    assert(location.pathname === "/" && !location.search, "Expected the project editor after startup");
    await richText(page, title);
    if (disposable) {
        assert((await page.title()).endsWith(" — AsciiDoc Editor"));
        await button(page, "Show included references").waitFor();
    }
    await assembled(page);
    const images = await checkManual(page);
    console.log(`Flush Frame opened with nested topics and ${images} decoded images.`);
    if (disposable) await checkOtherManuals(context, images);

    await button(page, "Show included references").click();
    const topic = await follow(page, manual, "../" + about, /About This Document/);
    if (await button(topic, "Show included references").getAttribute("aria-pressed") === "false") {
        await button(topic, "Show included references").click();
    }
    const abbreviations = await follow(topic, about, nested, /Abbreviations/);
    if (disposable) {
        await canvas(abbreviations).getByText(/In this manual the following abbreviations/).first().click();
        await abbreviations.keyboard.press(process.platform === "darwin" ? "Meta+ArrowRight" : "End");
        await abbreviations.keyboard.insertText(" Review confirmed.");
        await canvas(abbreviations).getByText(/may occur\. Review confirmed\./).first().waitFor();
        const [save] = await Promise.all([
            abbreviations.waitForResponse(r => r.url().endsWith("/api/project-file") && r.request().method() === "PUT"),
            button(abbreviations, "Save to project").click(),
        ]);
        assert.equal(save.status(), 200);
        await abbreviations.getByRole("status").getByText("No unsaved changes", { exact: true }).waitFor();
    }
    await button(page, "Close " + nested).click();
    await button(page, "Close " + about.split("/").pop()).click();
    await page.bringToFront();
    if (disposable) {
        await page.reload();
        await canvas(page).getByText(/may occur\. Review confirmed\./).first().waitFor();
    }
    await assembled(page);

    await page.getByTitle("Open project document", { exact: true }).click();
    const chooser = page.getByRole("group", { name: "Project file chooser", exact: true });
    await button(chooser, "Open topics").click();
    await button(chooser, "Choose " + nested).click();
    const chosen = page;
    await richText(chosen, /Abbreviations/);
    await canvas(chosen).getByText(/In this manual the following abbreviations/).first().waitFor();
    await button(page, "Close " + nested).click();
    await page.bringToFront();
    await richText(page, title);
    console.log("Include links and the project chooser opened the expected topics and preserved the manual.");

    await checkPublisher(page);
    await richText(page, title);
    await checkManual(page);
    if (disposable) await checkTemplateCopy(page);
    assert.deepEqual(errors, [], "No page errors, remote resources or unexpected writes expected");
    console.log("Returned to the assembled manual with Source hidden.");
} finally {
    await browser.close();
}

async function richText(page, heading) {
    await canvas(page).getByRole("heading", { name: heading }).first().waitFor();
    assert.equal(await button(page, "Rich text").getAttribute("aria-pressed"), "true");
    assert.equal(await page.locator("textarea.source:visible").count() > 0, false);
}

async function assembled(page) {
    const expand = page.getByRole("button", {name: "Show included references", pressed: true});
    if (await expand.isVisible()) await expand.click();
    await canvas(page).getByRole("heading", { name: /Abbreviations/ }).first().waitFor();
}

async function checkOtherManuals(context, firstCount) {
    const manuals = JSON.parse(process.env.REVIEW_MANUALS);
    const other = await context.newPage();
    let total = firstCount;
    for (const name of manuals) {
        if (manual.endsWith("/" + name)) continue;
        const url = new URL("/", start);
        url.searchParams.set("from", manual);
        url.searchParams.set("include", name);
        await other.goto(url.href, {waitUntil: "domcontentloaded"});
        const frame = canvas(other);
        await frame.locator("#content[data-editor-rendered]").waitFor({state: "attached"});
        assert.equal(await other.title(), name + " — AsciiDoc Editor");
        assert.equal(await frame.locator("a[data-edit-include]").count(), 0, name);
        assert.equal(await frame.getByText(/:admonition:|:_media:|:common:|:topics:/).count(), 0, name);
        assert((await frame.locator("h2, h3").count()) > 0, name);
        const count = await checkImages(frame);
        assert(count > 0, name);
        total += count;
        console.log(`Checked ${name} with ${count} images.`);
    }
    await other.close();
    console.log(`Checked ${manuals.length} manuals and ${total} image placements.`);
}

async function checkManual(page) {
    const frame = canvas(page);
    await frame.getByText(/TREADREADER™ DriveOver Flush Frame EAA0547Y56A/).first().waitFor();
    await frame.getByText(/In this manual the following abbreviations/).first().waitFor();
    if (disposable) {
        assert.equal(await frame.getByText(/:admonition:|:_media:|:common:|:topics:/).count(), 0);
    }
    // The last illustration belongs to an include inside the closing include.
    for (const file of ["TR_QR_Code.png", "1_frame_parts.svg", "EmptyPage.svg"]) {
        await frame.locator(`img[src$="${file}"]`).first().waitFor({ state: "attached" });
    }
    return checkImages(frame);
}

async function checkImages(frame) {
    const images = await frame.locator("img").evaluateAll(elements => Promise.all(elements.map(async image => {
        try {
            let timer;
            try {
                await Promise.race([
                    image.decode(),
                    new Promise((_, reject) => {
                        timer = setTimeout(() => reject(new Error("Image load timed out")), 30000);
                    }),
                ]);
            } finally {
                clearTimeout(timer);
            }
            if (image.naturalWidth && image.naturalHeight) return null;
        } catch { /* Report the broken illustration by name. */ }
        return image.alt || "unnamed illustration";
    })));
    assert.deepEqual(images.filter(Boolean), [], "Every illustration must load");
    return images.length;
}

async function follow(parent, owner, target, heading) {
    const link = canvas(parent).locator("a[data-edit-include]").filter({ hasText: target });
    const destination = new URL(await link.evaluate(node => node.href));
    const count = parent.context().pages().length;
    await link.click();
    await richText(parent, heading);
    assert.equal(parent.context().pages().length, count);
    assert.equal(destination.origin, start.origin);
    assert.equal(destination.searchParams.get("from"), owner);
    assert.equal(destination.searchParams.get("include"), target);
    return parent;
}

async function checkPublisher(page) {
    await chooseCommand(page, "document", "Document settings");
    const settings = page.getByRole("form", { name: "Document settings", exact: true });
    const template = settings.getByRole("combobox", { name: "Template", exact: true });
    const selected = template.locator("option:checked");
    assert.equal(await selected.textContent(), "Treadreader");
    assert.equal(await selected.evaluate(option => option.disabled), false);
    if (disposable) {
        const unavailable = await template.locator("option:disabled").allTextContents();
        assert.deepEqual(unavailable, [], "Every template in the review package should be usable");
    }
    await button(settings, "Cancel").click();
    await proof(page, "treadreader-theme.yml");
}

async function checkTemplateCopy(page) {
    await chooseCommand(page, "document", "Document settings");
    const form = page.getByRole("form", {name: "Document settings", exact: true});
    await button(form, "Customize template…").click();
    const copy = form.getByRole("group", {name: "Save a template copy"});
    await copy.getByLabel("New template name").fill("Proof layout");
    await copy.getByLabel("Begin numbering at").selectOption("body");
    const [saved] = await Promise.all([
        page.waitForResponse(r => r.url().endsWith("/api/writer-template")),
        button(copy, "Save template copy").click(),
    ]);
    assert.equal(saved.status(), 201);
    const template = await saved.json();
    assert(!template.diagnostic, template.diagnostic);
    await button(form, "Apply settings").click();
    await form.waitFor({state: "hidden"});
    await proof(page, template.theme);
    await richText(page, title);
}

async function proof(page, expectedTheme) {
    const [pdf] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
            && response.request().method() === "POST", { timeout: 180000 }),
        button(page, "PDF preview").click(),
    ]);
    assert(pdf.ok(), `PDF preview failed with HTTP ${pdf.status()}`);
    assert.match(pdf.headers()["content-type"], /^application\/pdf\b/);
    const bytes = await pdf.body();
    assert.equal(bytes.subarray(0, 5).toString(), "%PDF-");
    assert(bytes.subarray(-128).includes("%%EOF"), "The published PDF is incomplete");
    const pane = page.getByRole("region", { name: "PDF preview", exact: true });
    await pane.locator('iframe[title="Rendered PDF"]').waitFor();
    const profile = await pane.locator(".pdf-profile").first().innerText();
    assert(profile.includes(manual) && profile.includes(expectedTheme), "Expected the selected PDF theme");
    assert.equal(await pane.getByText("Publishing warnings", { exact: true }).count(), 0);
    if (process.env.PDFTOTEXT) {
        const text = extractPdfText(bytes);
        assert.match(text, /DriveOver Flush Frame\s+Installation Manual/);
        assert.match(text, /TEAA0547Y56A1/);
        assert.match(text, /Automatic License Plate Recognition/);
        if (disposable) assert.match(text, /Review\s+confirmed\./);
        assert(text.split("\f").length > 4, "Expected a multi-page publication");
        console.log("PDF text checked across", text.split("\f").filter(page => page.trim()).length, "non-empty pages.");
    }
    console.log(`${expectedTheme} published ${bytes.length} PDF bytes without warnings.`);
    if (disposable) {
        const filename = manual.split("/").pop();
        const preview = page.getByRole("tab", {name: "PDF preview · " + filename, exact: true});
        const draft = page.getByRole("tab", {name: filename, exact: true});
        assert.equal(await preview.getAttribute("aria-selected"), "true");
        const src = await pane.locator(".pdf-document").getAttribute("src");
        const [download] = await Promise.all([
            page.waitForEvent("download"),
            pane.getByRole("link", {name: "Download PDF"}).click(),
        ]);
        assert.equal(download.suggestedFilename(), filename.replace(/\.asc$/, ".pdf"));
        await draft.click();
        await pane.waitFor({state: "hidden"});
        await preview.click();
        assert.equal(await pane.locator(".pdf-document").getAttribute("src"), src);
        assert.equal(page.context().pages().length, 1);
        await button(pane, "Back to editor").click();
        assert.equal(await draft.getAttribute("aria-selected"), "true");
        await button(page, "Close PDF preview · " + filename).click();
        await preview.waitFor({state: "detached"});
        return;
    }
    await button(pane, "Back to editor").click();
    await pane.waitFor({ state: "hidden" });
}
