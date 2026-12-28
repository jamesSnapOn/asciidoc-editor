// New documents, saved single files and imported files land in the project.
import { projectService, editorDist, publisherArgs } from "./project-service.mjs";
import {guardProjectSource} from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {mkdtemp, mkdir, readFile, readdir, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {pathToFileURL} from "node:url";

const {chromium} = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const readOnly = process.argv.includes("--read-only");
const root = await mkdtemp(join(tmpdir(), "asciidoc-project-files-"));
const owner = "field/overview.adoc";
const svg = color => Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="${color}"/></svg>`);
const image = (name, color) => ({name, mimeType: "image/svg+xml", buffer: svg(color)});
const original = "= Overview\n\nCheck the pump.\n";
const button = (scope, name) => scope.getByRole("button", {name, exact: true});
let server, browser;

try {
    await mkdir(join(root, "field"));
    await mkdir(join(root, "drawings"));
    await writeFile(join(root, owner), original);
    await writeFile(join(root, "drawings", "Pump.svg"), svg("navy"));
    server = spawn(projectService, [
        "--project-root", root, "--document", owner, "--dist", editorDist, "--port", "0",
        ...publisherArgs, readOnly ? "--read-only" : "--edit-project-files",
    ]);
    const url = await serverUrl(server);
    browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
    const context = await browser.newContext({viewport: {width: 1400, height: 900}});
    context.setDefaultTimeout(9000);
    await guardProjectSource(context);
    const page = await context.newPage();
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    await page.goto(url.href);
    const shown = page.locator(".asciidoc-editor:not([hidden])");
    const canvas = page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");
    const popup = shown.locator(".project-popup");
    const tabs = async () => (await page.locator(".document-tabs [role=tab]").allTextContents()).sort();
    const status = text => shown.getByRole("status").getByText(text, {exact: true}).first().waitFor();
    await canvas.getByRole("heading", {name: "Overview", exact: true}).waitFor();
    if (readOnly) await checkReadOnly(); else await checkWritable();
    assert.deepEqual(errors, []);

    async function checkReadOnly() {
        await button(shown, "Open project document").click();
        await button(popup, "Open field").click();
        await button(popup, "Choose overview.adoc").waitFor();
        assert.equal(await button(popup, "Import files…").count(), 0);
        await page.keyboard.press("Escape");
        await button(shown, "New document").click();
        const form = page.getByRole("form", {name: "Document settings", exact: true});
        assert.equal(await form.getByLabel("File name", {exact: true}).count(), 0);
        await form.getByLabel("Title", {exact: true}).fill("Draft");
        await button(form, "Create document").click();
        await canvas.getByRole("heading", {name: "Draft", exact: true}).waitFor();
        await button(shown, "Save .adoc").waitFor();
        assert.equal(await button(shown, "Save to project…").count(), 0);

        assert.deepEqual((await readdir(join(root, "field"))), ["overview.adoc"]);
        console.log("A read-only project offers no new files, and drafts still save as copies.");
    }

    async function checkWritable() {
        // New document: the file name follows the title until it's changed.
        await button(shown, "New document").click();
        const form = page.getByRole("form", {name: "Document settings", exact: true});
        const name = form.getByLabel("File name", {exact: true});
        const folder = form.getByRole("textbox", {name: /^Folder in project/});
        assert.equal(await name.inputValue(), "Untitled.adoc");
        assert.equal(await folder.inputValue(), "field");
        await form.getByLabel("Title", {exact: true}).fill("Night [shift]: checks");
        assert.equal(await name.inputValue(), "Night shift checks.adoc");
        await name.fill("overview");
        await form.getByLabel("Title", {exact: true}).fill("Night shift");
        assert.equal(await name.inputValue(), "overview");
        await button(form, "Create document").click();
        await form.getByRole("alert").getByText("The project already has a file with this name. Choose another name.", {exact: true}).waitFor();
        assert.equal(await readFile(join(root, owner), "utf8"), original);
        await name.fill("night");
        await folder.fill("shifts/late");
        await button(form, "Create document").click();
        await canvas.getByRole("heading", {name: "Night shift", exact: true}).waitFor();
        assert.deepEqual(await tabs(), ["night.adoc", "overview.adoc"]);
        assert.equal(await readFile(join(root, "shifts/late/night.adoc"), "utf8"), "= Night shift\n:doctype: article\n");
        await status("No unsaved changes");
        // The caret waits in the first paragraph, and Ctrl+S saves it.
        await page.waitForFunction(() => document.activeElement?.tagName === "IFRAME");
        await page.keyboard.insertText("Read the log.");
        await status("Unsaved changes");
        await page.keyboard.press("ControlOrMeta+s");
        await status("No unsaved changes");
        assert.equal(await readFile(join(root, "shifts/late/night.adoc"), "utf8"), "= Night shift\n:doctype: article\n\nRead the log.\n");

        // The project list shows it, and imports into the folder on show.
        await button(shown, "Open project document").click();
        await button(popup, "Open shifts").click();
        await button(popup, "Open late").click();
        await button(popup, "Choose night.adoc").waitFor();
        await popup.locator(".file-import input").setInputFiles([image("Valve.svg", "teal"), {name: "readings.csv", mimeType: "text/csv", buffer: Buffer.from("a,b\n")}]);
        await popup.getByText("Added 2 files", {exact: true}).waitFor();
        await button(popup, "Preview Valve.svg").waitFor();
        assert.deepEqual((await readdir(join(root, "shifts/late"))).sort(), ["Valve.svg", "night.adoc", "readings.csv"]);
        await page.keyboard.press("Escape");

        // A picked image is saved in the project. The text refers to it.
        const panel = shown.locator(".image-panel");
        const insert = async (file, description, change = async () => {}) => {
            await canvas.getByText("Read the log.", {exact: true}).click();
            await shown.getByTitle("Insert an image", {exact: true}).click();
            await panel.locator('.image-file input[type="file"]').setInputFiles(file);
            await panel.locator(".image-thumbnail").waitFor();
            await panel.getByLabel("Description", {exact: true}).fill(description);
            await change();
            await button(panel, "Insert image").click();
            await panel.waitFor({state: "hidden"});
            await canvas.getByRole("img", {name: description, exact: true}).waitFor();
        };
        const target = panel.getByRole("textbox", {name: /^Save in project folder/});
        await insert(image("Pump.svg", "green"), "Beside", async () => assert.equal(await target.inputValue(), "shifts/late/images"));
        await status("Saved the image as shifts/late/images/Pump.svg");
        // Another image with the same name gets a number. Nothing is replaced.
        await insert(image("Pump.svg", "red"), "Shared", () => target.fill("drawings"));
        await insert(image("Pump.svg", "blue"), "Embedded", () => panel.getByLabel("Embed in the document instead", {exact: true}).check());
        for (const label of ["Beside", "Shared"]) {
            assert(await canvas.getByRole("img", {name: label, exact: true}).evaluate(async img => { await img.decode(); return img.naturalWidth === 40; }));
        }
        await page.keyboard.press("ControlOrMeta+s");
        await status("No unsaved changes");
        const written = await readFile(join(root, "shifts/late/night.adoc"), "utf8");
        assert.match(written, /^image::images\/Pump\.svg\[Beside\]$/m);
        assert.match(written, /^image::\.\.\/\.\.\/drawings\/Pump-2\.svg\[Shared\]$/m);
        assert.match(written, /^image::data:image\/svg\+xml;base64,.*\[Embedded\]$/m);
        assert.deepEqual(await readFile(join(root, "drawings/Pump.svg")), svg("navy"));
        assert.deepEqual(await readFile(join(root, "drawings/Pump-2.svg")), svg("red"));

        // A single file from elsewhere joins the project, in its own tab.
        await shown.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
            name: "loose.asc", mimeType: "text/plain", buffer: Buffer.from("= Loose\r\n\r\nFrom a memory stick.\r\n"),
        });
        await canvas.getByRole("heading", {name: "Loose", exact: true}).waitFor();
        await button(shown, "Download a copy").waitFor();
        await canvas.getByText("From a memory stick.", {exact: true}).click();
        await page.keyboard.press("ControlOrMeta+s");
        const location = page.getByRole("form", {name: "Save to project", exact: true});
        assert.equal(await location.getByLabel("File name", {exact: true}).inputValue(), "loose.asc");
        await location.getByRole("textbox", {name: /^Folder in project/}).fill("");
        await button(location, "Save to project").click();
        await shown.locator(".status").getByText("loose.asc", {exact: true}).waitFor();
        await page.waitForFunction(() => document.querySelectorAll('.document-tabs [role="tab"]').length === 3);
        assert.deepEqual(await tabs(), ["loose.asc", "night.adoc", "overview.adoc"]);
        assert.equal(await readFile(join(root, "loose.asc"), "utf8"), "= Loose\r\n\r\nFrom a memory stick.\r\n");
        await button(shown, "Save to project").waitFor();

        // The desktop app reports where a copy went.
        await page.evaluate(() => window.adeDownloaded("/home/writer/Copies/loose.asc", true));
        await status("Saved a copy to /home/writer/Copies/loose.asc");
        console.log("New documents, imported files, picked images and single files are saved in the project, and nothing is replaced.");
    }
} finally {
    await browser?.close();
    server?.kill();
    await rm(root, {recursive: true, force: true});
}

function serverUrl(process) {
    return new Promise((resolve, reject) => {
        let output = "", errors = "";
        process.stdout.on("data", chunk => {
            output += chunk;
            const url = output.match(/http:\/\/127\.0\.0\.1:\d+\//)?.[0];
            if (url) resolve(new URL(url));
        });
        process.stderr.on("data", chunk => { errors += chunk; });
        process.once("error", reject);
        process.once("exit", code => reject(new Error(`Project service exited (${code}): ${errors}`)));
    });
}
