import { projectService, editorDist, publisherArgs } from "./project-service.mjs";
import { chooseCommand, guardProjectSource } from "./editor-workflow.mjs";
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
const project = await mkdtemp(join(tmpdir(), "asciidoc-include-line-picker-"));
const owner = "chapters/manual.adoc";
const target = "topics/pump.adoc";
const opaque = process.argv.includes("--opaque");
const insertion = process.argv.includes("--new");
const ending = "\r\n";
const expression = opaque ? "{selection}" : '"1,7.."';
const header = ["= Pump manual", ":topics: ../topics", ...(opaque ? [":selection: 3..4"] : []), "", "Retain the root introduction.", ""].join(ending);
const original = insertion ? header
    : `${header}${ending}include::{topics}/pump.adoc[lines = ${expression}, tag=published,indent=0, custom="unchanged value"] \t${ending}`;
const expected = insertion ? `${original}${ending}include::../topics/pump.adoc[lines=3..4]${ending}`
    : opaque ? original.replace("indent=0", "indent=2")
    : original.replace('"1,7.."', '"9..-1,3..4,5"');
const lines = ["First paragraph.", "", "Second paragraph.", "", "Middle paragraph.", "", "Older last range.", "", "Final instructions.", "", "Last line."];
const included = lines.join(ending) + ending;
const pathFor = filename => join(project, filename);
const canvas = page => page.frameLocator(".preview > iframe");
let server;
let browser;
try {
    await mkdir(pathFor("chapters"));
    await mkdir(pathFor("topics"));
    await writeFile(pathFor(owner), original);
    await writeFile(pathFor(target), included);
    server = spawn(projectService, [
        "--project-root", project, "--document", owner,
        "--dist", editorDist, "--port", "0",
        ...publisherArgs, "--edit-project-files",
    ]);
    const url = await serverUrl(server);
    browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
    const page = await browser.newPage();
    await guardProjectSource(page.context());
    await page.route(/^https?:\/\//, route => new URL(route.request().url()).origin === url.origin ? route.continue() : route.abort());
    const form = page.getByRole("form", {name: /^(Edit|Insert) include$/});
    const picker = form.getByRole("group", {name: "Line selection", exact: true});
    const start = picker.getByLabel("First line", {exact: true});
    const through = picker.getByLabel("Through line", {exact: true});
    const selectionType = picker.getByLabel("Line selection type", {exact: true});
    const hidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const open = async (adding = insertion) => {
        if (adding) {
            await canvas(page).getByText("Retain the root introduction.", {exact: true}).click();
            await chooseCommand(page, "insert", "Include file…");
            await form.getByLabel("File path or URL", {exact: true}).fill("../topics/pump.adoc");
            await form.getByRole("button", {name: "Find tags", exact: true}).click();
        } else {
            await canvas(page).locator("a[data-edit-include]").press("Alt+Enter");
        }
        await picker.waitFor({timeout: 5000});
        await picker.getByText("This file has 11 lines.", {exact: true}).waitFor();
        await hidden();
    };
    const save = async text => {
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
            page.getByRole("button", {name: "Save to project", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        assert.equal(response.request().postDataJSON().document, owner);
        await page.getByRole("status").getByText("No unsaved changes", {exact: true}).waitFor();
        assert.equal(await readFile(pathFor(owner), "utf8"), text);
        assert.equal(await readFile(pathFor(target), "utf8"), included);
        await hidden();
    };
    const publish = async () => {
        if (!pdfChecks) return skipped();
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        const text = extractPdfText(await response.body());
        assert.match(text, /Retain the root introduction/);
        assert.match(text, /Second paragraph/);
        assert.doesNotMatch(text, /First paragraph|Older last range/);
        if (opaque || insertion) assert.doesNotMatch(text, /Middle paragraph|Final instructions|Last line/);
        else assert.match(text, /Middle paragraph[\s\S]*Final instructions[\s\S]*Last line/);
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    };

    const editable = new URL(url.href);
    editable.searchParams.set("from", owner);
    editable.searchParams.set("include", "manual.adoc");
    await page.goto(editable.href);
    await open();
    await page.keyboard.press("Escape");
    await form.waitFor({state: "hidden"});
    assert.equal(await readFile(pathFor(owner), "utf8"), original);
    await open();
    if (insertion) {
        await selectionType.selectOption("range");
        await start.fill("3");
        await through.fill("4");
        await picker.getByRole("button", {name: "Add selection", exact: true}).click();
    } else if (opaque) {
        await picker.getByText("The existing line filter is preserved.", {exact: true}).waitFor();
        const indentation = form.getByLabel("Content indentation", {exact: true});
        if (await indentation.count()) await indentation.selectOption("fixed");
        else await form.getByLabel("Indentation", {exact: true}).fill("2");
    } else {
        await picker.getByRole("button", {name: "Remove Line 1", exact: true}).click();
        await picker.getByRole("button", {name: "Edit Lines 7 through end", exact: true}).click();
        assert.equal(await selectionType.inputValue(), "end");
        assert.equal(await start.inputValue(), "7");
        await start.fill("9");
        await picker.getByRole("button", {name: "Update selection", exact: true}).click();
        await selectionType.selectOption("range");
        await start.fill("3");
        await through.fill("2");
        assert.equal(await picker.getByRole("button", {name: "Add selection", exact: true}).isDisabled(), true);
        await through.fill("4");
        await picker.getByRole("button", {name: "Add selection", exact: true}).click();
        await selectionType.selectOption("single");
        await start.fill("5");
        await picker.getByRole("button", {name: "Add selection", exact: true}).click();
        await form.getByText("Line ranges take precedence when both filters are set.", {exact: true}).waitFor();
    }
    await form.getByRole("button", {name: insertion ? "Insert include" : "Apply include changes", exact: true}).click();
    await form.waitFor({state: "hidden"});
    await save(expected);
    await publish();
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    await save(original);
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    await save(expected);
    await page.reload();
    await open(false);
    if (!opaque) await picker.getByRole("button", {name: insertion ? "Edit Lines 3 through 4" : "Edit Lines 9 through end", exact: true}).waitFor();
    const workflow = insertion ? "inserting a bounded snippet" : opaque ? "opaque expression preservation" : "single, bounded, and through-end choices";
    passed(`Source-hidden Include line selections verified ${workflow}, exact save, Undo/Redo, reopened controls, and pinned PDF.`);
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
