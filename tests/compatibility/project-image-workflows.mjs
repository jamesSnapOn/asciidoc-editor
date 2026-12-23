import { projectService, editorDist, publisherArgs, canPublish } from "./project-service.mjs";
import { pdfPython, skipped, passed } from "./pdf-text.mjs";
import { crc32, deflateSync } from "node:zlib";
import { chooseCommand, guardProjectSource } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {execFileSync, spawn} from "node:child_process";
import {once} from "node:events";
import {mkdtemp, mkdir, readFile, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {pathToFileURL} from "node:url";

const {chromium} = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const root = await mkdtemp(join(tmpdir(), "asciidoc-project-images-"));
const owner = "chapters/manual.adoc";
const readOnly = process.argv.includes("--read-only");
const directRoot = process.argv.includes("--direct-root");
const scoped = process.argv.includes("--scoped");
const inline = process.argv.includes("--inline");
const newDraft = process.argv.includes("--new-draft");
const settingsFolder = process.argv.includes("--settings-folder");
const before = [
    "= Workshop manual",
    ":project-art: ../art",
    ":imagesdir: {project-art}",
    "",
    ".Inspection face",
    "[#front-view]",
    "image::Panel close.png[Front view,64,pdfwidth=110pt]",
    "",
    ...(scoped ? [":imagesdir: ../more-art", ""] : []),
    "Inspect the connector.",
    "",
].join("\r\n");
const replaced = before.replace("Panel close.png[Front view", "Panel far.PNG[Front view");
const inserted = replaced + "\r\nimage::Panel close.png[Reference view]\r\n";
let server;
let browser;
try {
    await mkdir(join(root, "chapters"));
    await mkdir(join(root, "art"));
    await mkdir(join(root, "more-art"));
    await writeFile(join(root, owner), before);
    // Draw solid-colour PNG fixtures with Node, so setup needs no other tools.
    const chunk = (name, data) => {
        const body = Buffer.concat([Buffer.from(name, "latin1"), data]);
        const length = Buffer.alloc(4); length.writeUInt32BE(data.length);
        const crc = Buffer.alloc(4); crc.writeUInt32BE(crc32(body));
        return Buffer.concat([length, body, crc]);
    };
    for (const [folder, name, width, rgb] of [["art", "Panel close.png", 25, [240, 16, 48]],
                                              ["art", "Panel far.PNG", 43, [12, 180, 90]],
                                              ["more-art", "Panel close.png", 29, [21, 100, 243]]]) {
        const height = 13;
        const header = Buffer.alloc(13);
        header.writeUInt32BE(width, 0);
        header.writeUInt32BE(height, 4);
        header.set([8, 2, 0, 0, 0], 8);
        const row = Buffer.concat([Buffer.from([0]), Buffer.from(Array(width).fill(rgb).flat())]);
        await writeFile(join(root, folder, name), Buffer.concat([
            Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
            chunk("IHDR", header), chunk("IDAT", deflateSync(Buffer.concat(Array(height).fill(row)))), chunk("IEND", Buffer.alloc(0)),
        ]));
    }
    await writeFile(join(root, "art", "Retired description.txt"), "A non-image companion.\n");
    const args = [
        "--project-root", root, "--document", owner,
        "--dist", editorDist, "--port", "0",
        ...publisherArgs,
    ];
    if (readOnly) args.push("--read-only");
    server = spawn(projectService, args);
    const url = await serverUrl(server);
    if (!readOnly && !directRoot) {
        url.searchParams.set("from", owner);
        url.searchParams.set("include", "manual.adoc");
    }
    browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
    const page = await browser.newPage({viewport: {width: 1330, height: 900}});
    await guardProjectSource(page.context());
    page.setDefaultTimeout(15000);
    await page.route(/^https?:\/\//, route =>
        new URL(route.request().url()).origin === url.origin ? route.continue() : route.abort());
    await page.goto(url.href);
    // New document opens in a tab of its own: work in the one on show.
    const canvas = page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");
    const figure = canvas.locator(".imageblock#front-view");
    const front = figure.getByRole("img", {name: "Front view", exact: true});
    const chooser = page.getByRole("group", {name: "Project file chooser", exact: true});
    const browse = page.getByRole("button", {name: "Choose project image…", exact: true});
    const path = page.getByRole("textbox", {name: "Image URL or path", exact: true});
    const search = chooser.getByRole("searchbox", {name: "Filter files in this folder", exact: true});
    const saveButton = page.getByRole("button", {name: "Save to project", exact: true});
    const readSource = () => readFile(join(root, owner), "utf8");
    // No tab shows Source.
    const sourceHidden = async () => assert.equal(await page.locator("textarea.source:visible").count(), 0);
    const waitForImage = (image, name, naturalWidth, folder = "art") => image.evaluate(async element => {
        await element.decode();
        return [decodeURIComponent(new URL(element.src).pathname), element.naturalWidth, element.getBoundingClientRect().width];
    }).then(([actual, width, drawn]) => {
        assert(actual.endsWith(`/${folder}/${name}`), actual);
        assert.equal(width, naturalWidth);
        return drawn;
    });
    const choose = async (name, query, folder = "art", targetField = path, expected = name) => {
        await browse.click();
        await chooser.getByRole("button", {name: `Open ${folder}`, exact: true}).click();
        await chooser.getByRole("button", {name: `Choose ${name}`, exact: true}).waitFor();
        assert.equal(await chooser.getByRole("button", {name: "Choose Retired description.txt", exact: true}).count(), 0);
        await search.fill(query);
        await search.press("Enter");
        await chooser.waitFor({state: "hidden"});
        assert.equal(await targetField.inputValue(), expected);
    };
    const save = async expected => {
        if (readOnly) {
            assert.equal(await readSource(), before);
            return;
        }
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
            saveButton.click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        assert.equal(response.request().postDataJSON().document, owner);
        await page.getByRole("status").getByText("No unsaved changes", {exact: true}).waitFor();
        assert.equal(await readSource(), expected);
    };
    const openEdit = async () => {
        await figure.hover();
        await canvas.getByRole("button", {name: "Edit image", exact: true}).click();
        await browse.waitFor();
    };
    // Without a publisher there is no preview: callers skip what depends on it.
    const pdf = async () => {
        if (!canPublish) {
            skipped("PDF geometry checks");
            return null;
        }
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
                && response.request().method() === "POST", {timeout: 60000}),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        return response;
    };
    const back = async response => {
        if (response) await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    };
    const checkImageSizes = async (response, expected) => {
        if (!response) return;
        if (!pdfPython) return skipped("PDF geometry checks");
        assert.deepEqual(JSON.parse(execFileSync(pdfPython, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
print(json.dumps(sorted((list(image.image.size) for page in pdf.pages for image in page.images))))
`], {input: await response.body(), encoding: "utf8"})), expected);
    };
    await sourceHidden();
    assert.equal(await waitForImage(front, "Panel close.png", 25), 64);
    if (settingsFolder) {
        const settings = page.getByRole("form", {name: "Document settings", exact: true});
        const folder = settings.getByRole("textbox", {name: "Default image folder", exact: true});
        const browseFolder = settings.getByRole("button", {name: "Browse project folders…", exact: true});
        const openSettings = async () => {
            await chooseCommand(page, "document", "Document settings");
            await settings.getByText("Images", {exact: true}).click();
        };
        await openSettings();
        assert.equal(await folder.inputValue(), "../art");
        await browseFolder.click();
        await search.press("Escape");
        assert(await browseFolder.evaluate(button => button === button.ownerDocument.activeElement));
        await settings.getByRole("button", {name: "Apply settings", exact: true}).click();
        const unchanged = await pdf();
        if (unchanged) assert.equal(unchanged.request().postDataJSON().source, before, "a no-op retains the original attribute reference");
        await back(unchanged);
        await openSettings();
        await browseFolder.click();
        await chooser.getByRole("button", {name: "Open more-art", exact: true}).click();
        await chooser.getByText("more-art", {exact: true}).waitFor();
        assert.equal(await chooser.getByRole("button", {name: "Choose Panel close.png", exact: true}).count(), 0);
        await chooser.getByRole("button", {name: "Choose this folder", exact: true}).click();
        assert.equal(await folder.inputValue(), "../more-art");
        assert.equal(await waitForImage(front, "Panel close.png", 25), 64);
        await settings.getByRole("button", {name: "Apply settings", exact: true}).click();
        assert.equal(await waitForImage(front, "Panel close.png", 29, "more-art"), 64);
        const reconfigured = before.replace(":imagesdir: {project-art}", ":imagesdir: ../more-art");
        const rendered = await pdf();
        if (rendered) assert.equal(rendered.request().postDataJSON().source, reconfigured);
        await checkImageSizes(rendered, [[29, 13]]);
        await back(rendered);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assert.equal(await waitForImage(front, "Panel close.png", 25), 64);
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        assert.equal(await waitForImage(front, "Panel close.png", 29, "more-art"), 64);
        await openSettings();
        await settings.getByRole("button", {name: "Use document folder", exact: true}).click();
        await settings.getByRole("button", {name: "Apply settings", exact: true}).click();
        const reset = await pdf();
        if (reset) assert.equal(reset.request().postDataJSON().source, before.replace(":imagesdir: {project-art}\r\n", ""));
        await back(reset);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assert.equal(await waitForImage(front, "Panel close.png", 25), 64);
        assert.equal(await readSource(), before);
        passed("The document image-folder control passed browse, Escape, inherited path preservation, exact native source, reset, Undo/Redo, and the published image.");
    }
    await openEdit();
    const canvasGeometry = await page.locator(".preview > iframe").boundingBox();
    await browse.click();
    await chooser.getByRole("button", {name: "Images", exact: true}).click();
    const far = chooser.getByRole("button", {name: "Choose Panel far.PNG", exact: true});
    await far.locator(".thumbnail img").evaluate(img => img.decode());
    assert.equal(await chooser.locator(".image-tile").count(), 3);
    await far.click();
    await chooser.waitFor({state: "hidden"});
    assert.equal(await path.inputValue(), "Panel far.PNG");
    assert.equal(await readSource(), before);
    await page.keyboard.press("Escape");
    await browse.waitFor({state: "hidden"});
    await openEdit();
    await browse.click();
    await search.press("Escape");
    await chooser.waitFor({state: "hidden"});
    assert(await browse.evaluate(button => button === button.ownerDocument.activeElement));
    assert.deepEqual(await page.locator(".preview > iframe").boundingBox(), canvasGeometry);
    assert.equal(await path.inputValue(), "Panel close.png");
    await page.keyboard.press("Escape");
    await browse.waitFor({state: "hidden"});
    assert.equal(await readSource(), before);

    await openEdit();
    await choose("Panel far.PNG", "PANEL FAR");
    assert.equal(await waitForImage(front, "Panel close.png", 25), 64, "selection should not change the document until Apply");
    await page.getByRole("button", {name: "Apply image changes", exact: true}).click();
    assert.equal(await waitForImage(front, "Panel far.PNG", 43), 64);
    await figure.getByText("Figure 1. Inspection face", {exact: true}).waitFor();
    await save(replaced);
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assert.equal(await waitForImage(front, "Panel close.png", 25), 64);
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    assert.equal(await waitForImage(front, "Panel far.PNG", 43), 64);
    await canvas.getByText("Inspect the connector.", {exact: true}).click();
    await page.getByTitle("Insert an image", {exact: true}).click();
    const referenceDirectory = scoped ? "more-art" : "art";
    const referenceWidth = scoped ? 29 : 25;
    await choose("Panel close.png", "CLOSE", referenceDirectory);
    await page.getByRole("textbox", {name: "Description", exact: true}).fill("Reference view");
    await page.getByRole("button", {name: "Insert image", exact: true}).click();
    const reference = canvas.getByRole("img", {name: "Reference view", exact: true});
    await waitForImage(reference, "Panel close.png", referenceWidth, referenceDirectory);
    await save(inserted);
    let finished = inserted;
    const inlineIcon = canvas.getByRole("img", {name: "Connector icon", exact: true});
    if (inline) {
        await canvas.getByText("Inspect the connector.", {exact: true}).evaluate(paragraph => {
            const doc = paragraph.ownerDocument;
            paragraph.closest('[contenteditable="true"]').focus();
            const range = doc.createRange();
            range.setStart(paragraph.firstChild, "Inspect the ".length);
            range.setEnd(paragraph.firstChild, "Inspect the connector".length);
            doc.getSelection().removeAllRanges();
            doc.getSelection().addRange(range);
        });
        await chooseCommand(page, "insert", "Insert inline element…");
        const form = page.getByRole("form", {name: "Insert inline element", exact: true});
        await form.getByLabel("Element type", {exact: true}).selectOption({label: "Inline image"});
        const inlinePath = form.getByRole("textbox", {name: "Image path or URL", exact: true});
        const fileTarget = scoped ? "../art/Panel far.PNG" : "Panel far.PNG";
        await choose("Panel far.PNG", "PANEL FAR", "art", inlinePath, fileTarget);
        await form.getByRole("textbox", {name: "Description (optional)", exact: true}).fill("Connector icon");
        await form.getByRole("button", {name: "Insert", exact: true}).click();
        await waitForImage(inlineIcon, "Panel far.PNG", 43);
        finished = inserted.replace("Inspect the connector.", `Inspect the image:${fileTarget}[Connector icon].`);
        await save(finished);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        await canvas.getByText("Inspect the connector.", {exact: true}).waitFor();
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await waitForImage(inlineIcon, "Panel far.PNG", 43);
    }
    if (readOnly) {
        await page.getByText("Saving draft…", {exact: true}).waitFor({state: "hidden"});
    }
    const [reopened] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/project"
            && response.request().method() === "GET"),
        page.reload(),
    ]);
    assert.equal((await reopened.json()).source, readOnly ? before : finished);
    await sourceHidden();
    assert.equal(await waitForImage(front, "Panel far.PNG", 43), 64);
    await waitForImage(reference, "Panel close.png", referenceWidth, referenceDirectory);
    if (inline) await waitForImage(inlineIcon, "Panel far.PNG", 43);

    const published = await pdf();
    if (published) assert.equal(published.request().postDataJSON().source, finished);
    const printedImages = [[referenceWidth, 13], [43, 13]];
    if (inline) printedImages.push([43, 13]);
    await checkImageSizes(published, printedImages);
    await sourceHidden();
    assert.equal(await readSource(), readOnly ? before : finished);
    passed(`Source-hidden project image selection and replacement passed (${readOnly ? "read-only project draft" : "saved project file"}, ${scoped ? "body-local image directory" : "header image directory"}), exact CRLF, Escape, Undo/Redo, reopened assets, canvas geometry, and both actual PDF images.`);
    if (newDraft) {
        await back(published);
        await page.getByRole("button", {name: "New document", exact: true}).click();
        const settings = page.getByRole("form", {name: "Document settings", exact: true});
        await settings.getByRole("textbox", {name: "Title", exact: true}).fill("New workstation guide");
        await settings.getByRole("button", {name: "Create document", exact: true}).click();
        await canvas.getByRole("heading", {name: "New workstation guide", exact: true}).waitFor();
        await page.locator(".asciidoc-editor:not([hidden])").getByTitle("Insert an image", {exact: true}).click();
        await choose("Panel far.PNG", "PANEL FAR", "art", path, "../art/Panel far.PNG");
        await page.getByRole("textbox", {name: "Description", exact: true}).fill("New workstation");
        await page.getByRole("button", {name: "Insert image", exact: true}).click();
        await waitForImage(canvas.getByRole("img", {name: "New workstation", exact: true}), "Panel far.PNG", 43);
        const draft = await pdf();
        if (draft) assert.match(draft.request().postDataJSON().source, /image::\.\.\/art\/Panel far\.PNG\[New workstation\]/);
        if (draft && pdfPython) {
            const rendered = execFileSync(pdfPython, ["-c", `
import io, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
assert any(image.image.size == (43, 13) for page in pdf.pages for image in page.images)
`], {input: await draft.body()});
            assert.equal(rendered.length, 0);
        } else if (draft) skipped("PDF geometry checks");
        await sourceHidden();
        assert.equal(await readSource(), readOnly ? before : finished);
        passed("A new draft uses the existing project image library and prints the chosen linked figure with Source hidden.");
    }
} finally {
    await browser?.close();
    if (server && server.exitCode === null && server.signalCode === null) {
        const exited = once(server, "exit");
        server.kill();
        await exited;
    }
    await rm(root, {recursive: true, force: true});
}

function serverUrl(process) {
    return new Promise((resolve, reject) => {
        let output = "";
        process.stdout.on("data", chunk => {
            output += chunk;
            const url = output.match(/http:\/\/127\.0\.0\.1:\d+\//);
            if (url) resolve(new URL(url[0]));
        });
        process.stderr.on("data", chunk => { output += chunk; });
        process.once("error", reject);
        process.once("exit", code => reject(new Error(`Publisher stopped (${code})\n${output}`)));
    });
}
