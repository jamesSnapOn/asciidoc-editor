import { projectService, editorDist, publisherArgs } from "./project-service.mjs";
import {guardProjectSource} from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { extractPdfText, pdfChecks, skipped, passed } from "./pdf-text.mjs";

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const project = await mkdtemp(join(tmpdir(), "asciidoc-duplicate-included-paragraph-"));
const rootFile = "chapters/manual.adoc";
const ownerFile = "topics/valve.adoc";
const crlf = text => text.replaceAll("\n", "\r\n");
const filtered = process.argv.includes("--filtered");
const anchored = process.argv.includes("--anchored");
const include = `include::../topics/valve.adoc[${filtered ? "tag=published" : ""}]`;
const root = crlf(`= Valve manual\n\nRetain this lead paragraph.\n\n${include}\n${anchored ? "" : `\n${include}\n`}\nRetain this closing paragraph.\n`);
const first = "Measure the *pressure*. +\nRecord the exact reading.  ";
const anchor = anchored ? "[[stable-paragraph]]\r\n" : "";
const owner = crlf("// tag::published[]\n\nKeep commissioning context.  \n\n")
    + anchor + first + crlf("\n// end::published[]\n");
const duplicated = owner.replace(`${first}\r\n// end`, `${first}\r\n\r\n${first}\r\n\r\n// end`);
const pathFor = filename => join(project, filename);
const canvas = page => page.frameLocator(".preview > iframe");
let server;
let browser;
try {
    await mkdir(pathFor("chapters"));
    await mkdir(pathFor("topics"));
    await writeFile(pathFor(rootFile), root);
    await writeFile(pathFor(ownerFile), owner);
    server = spawn(projectService, [
        "--project-root", project, "--document", rootFile,
        "--dist", editorDist, "--port", "0",
        ...publisherArgs, "--edit-project-files",
    ]);
    const url = await serverUrl(server);
    browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
    const page = await browser.newPage();
    await guardProjectSource(page.context());
    await page.route(/^https?:\/\//, route => new URL(route.request().url()).origin === url.origin ? route.continue() : route.abort());
    const paragraphs = canvas(page).locator(`p[data-included-text=${JSON.stringify(ownerFile)}]`).filter({hasText: "Measure the pressure"});
    const saveIncluded = page.getByRole("button", {name: "Save included edits", exact: true});
    const saveRoot = page.getByRole("button", {name: "Save to project", exact: true});
    const organizer = page.getByRole("toolbar", {name: "This block", exact: true}).getByText("Organize block", {exact: true});
    const command = page.getByRole("button", {name: "Duplicate paragraph", exact: true});
    const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const assemble = async () => {
        await page.getByRole("button", {name: "Show included references", exact: true, pressed: true}).click();
        await paragraphs.nth(anchored ? 0 : 1).waitFor();
        await sourceHidden();
    };
    const check = async expected => {
        await sourceHidden();
        if (await saveRoot.count()) assert.equal(await saveRoot.isDisabled(), true);
        assert.equal(await readFile(pathFor(ownerFile), "utf8"), expected);
        assert.equal(await readFile(pathFor(rootFile), "utf8"), root);
    };
    const saveOwner = async expected => {
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
            saveIncluded.click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        assert.equal(response.request().postDataJSON().document, ownerFile);
        await page.getByRole("status").getByText("Included edits saved.", {exact: true}).waitFor();
        await check(expected);
    };
    const publish = async () => {
        if (!pdfChecks) return skipped();
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        const printed = extractPdfText(await response.body());
        assert.equal(printed.split("Measure the pressure.").length - 1, 4);
        assert.equal(printed.split("Record the exact reading.").length - 1, 4);
        assert.doesNotMatch(printed, /Before closing\./);
        assert.match(printed, /Retain this lead paragraph\./);
        assert.match(printed, /Retain this closing paragraph\./);
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    };
    const copy = paragraphs.nth(3);
    const copyFocused = () => copy.evaluate(element => element.ownerDocument.activeElement === element);

    await page.goto(url.href);
    await assemble();
    await paragraphs.nth(anchored ? 0 : 1).click();
    await organizer.click({timeout: 4000});
    await command.click({timeout: 4000});
    if (filtered || anchored) {
        const reason = filtered ? /included as an excerpt/ : /duplicate.*(?:link target|anchor).*stable-paragraph/i;
        await page.getByRole("status").getByText(reason).waitFor();
        assert.equal(await paragraphs.count(), anchored ? 1 : 2);
        assert.equal(await saveIncluded.count(), 0);
        await check(owner);
        console.log(`Managed paragraph duplication protected ${filtered ? "filtered uses of the same source" : "the original link target"}.`);
    } else {
        await copy.waitFor();
        assert.equal(await copyFocused(), true);
        assert.deepEqual(await paragraphs.evaluateAll(elements => elements.map(element => element.isContentEditable)), [true, true, true, true]);
        await page.keyboard.press("ControlOrMeta+z");
        await copy.waitFor({state: "hidden"});
        await saveIncluded.waitFor({state: "hidden"});
        await page.keyboard.press("ControlOrMeta+Shift+z");
        await copy.waitFor();
        assert.equal(await copyFocused(), true);
        await copy.evaluate(element => {
            const document = element.ownerDocument;
            const range = document.createRange();
            range.selectNodeContents(element);
            range.collapse(false);
            const selection = document.getSelection();
            selection.removeAllRanges();
            selection.addRange(range);
        });
        await page.keyboard.insertText(" Before closing.");
        const edited = paragraphs.filter({hasText: "Before closing."});
        await edited.nth(1).waitFor();
        assert.equal(await paragraphs.nth(0).textContent().then(text => text.includes("Before closing.")), false);
        assert.equal(await paragraphs.nth(2).textContent().then(text => text.includes("Before closing.")), false);
        await page.keyboard.press("ControlOrMeta+z");
        await edited.first().waitFor({state: "hidden"});
        await saveOwner(duplicated);
        await publish();
        await page.reload();
        await assemble();
        await copy.waitFor();
        assert.deepEqual(await paragraphs.evaluateAll(elements => elements.map(element => element.isContentEditable)), [true, true, true, true]);
        await check(duplicated);
        passed("Source-hidden duplication kept each physical paragraph independently editable and published both repeated copies.");
    }
} finally {
    await browser?.close();
    if (server && server.exitCode === null && server.signalCode === null) {
        const exited = once(server, "exit");
        server.kill();
        await exited;
    }
    await rm(project, {recursive: true, force: true});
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
