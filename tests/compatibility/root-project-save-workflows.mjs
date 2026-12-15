import {guardProjectSource} from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const project = await mkdtemp(join(tmpdir(), "asciidoc-root-save-"));
const owner = "manuals/service guide.adoc";
const topic = "topics/inspection.adoc";
const original = "= Service guide\r\n\r\nRecord the pressure.\r\n\r\ninclude::../topics/inspection.adoc[]\r\n\r\n";
const topicSource = "== Inspect the valve\r\n\r\nKeep this topic unchanged.\r\n";
const rootPath = join(project, owner);
const topicPath = join(project, topic);
const preview = page => page.frameLocator(".preview > iframe");
const save = page => page.getByRole("button", {name: "Save to project", exact: true});
let server;
let browser;

try {
    await mkdir(join(project, "manuals"));
    await mkdir(join(project, "topics"));
    await writeFile(rootPath, original);
    await writeFile(topicPath, topicSource);
    server = spawn(process.env.PYTHON ?? "python3", [
        "tools/pdf-preview.py", "--project-root", project, "--document", owner,
        "--dist", resolve(process.env.EDITOR_DIST ?? "dist"), "--port", "0",
        "--asciidoctor-pdf", process.env.ASCIIDOCTOR_PDF ?? "asciidoctor-pdf", "--edit-project-files",
    ]);
    const url = await serverUrl(server);
    browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
    const pages = await Promise.all([browser.newPage(), browser.newPage()]);
    for (const page of pages) await guardProjectSource(page.context());
    const changes = [" Use the new gauge.", " Recheck the old gauge."];
    const proposed = changes.map(change => original.replace("Record the pressure.", `Record the pressure.${change}`));

    for (const [index, page] of pages.entries()) {
        await page.route(/^https?:\/\//, route => new URL(route.request().url()).origin === url.origin ? route.continue() : route.abort());
        const [launch] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "GET"),
            page.goto(url.href),
        ]);
        const metadata = await launch.json();
        assert.equal(metadata.document, owner);
        assert.match(metadata.revision, /^[0-9a-f]{64}$/);
        await preview(page).getByRole("heading", {name: "Service guide", exact: true}).waitFor();
        assert(await save(page).isDisabled());
        await sourceHidden(page);
        await append(page, "Record the pressure.", changes[index]);
        assert(await save(page).isEnabled());
    }

    const results = await Promise.all(pages.map(saveProject));
    assert.deepEqual(results.map(response => response.status()).sort(), [200, 409]);
    for (const response of results) assert.equal(response.request().postDataJSON().document, owner);
    const winner = results.findIndex(response => response.ok());
    const loser = 1 - winner;
    await pages[winner].getByRole("status").getByText("No unsaved changes", {exact: true}).waitFor();
    await pages[loser].getByRole("status").getByText(/changed on disk/).waitFor();
    await preview(pages[loser]).getByText(`Record the pressure.${changes[loser]}`, {exact: true}).waitFor();
    assert.equal(await readFile(rootPath, "utf8"), proposed[winner]);
    assert.equal(await readFile(topicPath, "utf8"), topicSource);

    const externalChange = original.replace("Record the pressure.", "Record the external inspection.");
    await writeFile(rootPath, externalChange);
    await append(pages[winner], `Record the pressure.${changes[winner]}`, " Keep this local draft.");
    assert.equal((await saveProject(pages[winner])).status(), 409);
    await pages[winner].getByRole("status").getByText(/changed on disk/).waitFor();
    assert.equal(await readFile(rootPath, "utf8"), externalChange);
    assert.equal(await readFile(topicPath, "utf8"), topicSource);
    await pages[winner].reload();
    await preview(pages[winner]).getByText("Record the external inspection.", {exact: true}).waitFor();
    for (const page of pages) await sourceHidden(page);
    console.log("Configured project document saves exact owner bytes with Source hidden. Concurrent and external edits are protected.");
} finally {
    await browser?.close();
    server?.kill();
    await rm(project, {recursive: true, force: true});
}

async function sourceHidden(page) {
    assert.equal(await page.locator("textarea.source").isVisible(), false);
}

async function append(page, before, suffix) {
    await sourceHidden(page);
    await preview(page).getByText(before, {exact: true}).click();
    await page.keyboard.press("End");
    await page.keyboard.insertText(suffix);
    await preview(page).getByText(before + suffix, {exact: true}).waitFor();
}

async function saveProject(page) {
    const [response] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
        save(page).click(),
    ]);
    return response;
}

function serverUrl(process) {
    return new Promise((resolve, reject) => {
        let output = "";
        let errors = "";
        process.stdout.on("data", chunk => {
            output += chunk;
            const url = output.match(/http:\/\/127\.0\.0\.1:\d+\/\?pdf-preview/)?.[0];
            if (url) resolve(new URL(url));
        });
        process.stderr.on("data", chunk => { errors += chunk; });
        process.once("error", reject);
        process.once("exit", code => reject(new Error(`Project service exited (${code}): ${errors}`)));
    });
}
