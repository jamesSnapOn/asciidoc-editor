import { projectService, editorDist, publisherArgs } from "./project-service.mjs";
import {guardProjectSource} from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { extractPdfText, pdfChecks, skipped, passed } from "./pdf-text.mjs";

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const project = await mkdtemp(join(tmpdir(), "asciidoc-include-heading-nesting-"));
const owner = "chapters/manual.adoc";
const target = "topics/pump.adoc";
const opaque = process.argv.includes("--opaque");
const originalOffset = opaque ? "{depth}" : "+1";
const ending = "\r\n";
const original = [
    "= Workshop manual", ":depth: +1", "", "== Workshop", "", "=== Pump work", "", "Keep this introduction.", "",
    ":leveloffset: +1", "", `include::../topics/pump.adoc[leveloffset = ${originalOffset}, indent=0, custom="unchanged value"] \t`, "",
].join(ending);
const expected = opaque ? original.replace('custom="unchanged value"]', 'custom="unchanged value",encoding=UTF-8]')
    : original.replace("leveloffset = +1", "leveloffset = 1");
const topic = ["== Pump checks", "", "Inspect the pump housing.", ""].join(ending);
const pathFor = filename => join(project, filename);
const canvas = page => page.frameLocator(".preview > iframe");
let server;
let browser;
try {
    await mkdir(pathFor("chapters"));
    await mkdir(pathFor("topics"));
    await writeFile(pathFor(owner), original);
    await writeFile(pathFor(target), topic);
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
    const form = page.getByRole("form", {name: "Edit include", exact: true});
    const nesting = form.getByLabel("Heading nesting", {exact: true});
    const show = page.getByRole("button", {name: "Show included references", exact: true, pressed: true});
    const hide = page.getByRole("button", {
      name: "Show included references",
      exact: true, pressed: false,
    });
    const hidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const heading = async level => {
        await canvas(page).getByRole("heading", {level, name: "Pump checks", exact: true}).waitFor();
        await hidden();
    };
    const open = async () => {
        await canvas(page).locator("a[data-edit-include]").press("Alt+Enter");
        await nesting.waitFor({timeout: 5000});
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
        assert.equal(await readFile(pathFor(target), "utf8"), topic);
        await hidden();
    };
    const publish = async fontSize => {
        if (!pdfChecks) return skipped();
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        const pdf = await response.body();
        const printed = extractPdfText(pdf);
        assert.match(printed, /Pump checks/);
        assert.match(printed, /Inspect the pump housing/);
        if (process.env.PDF_GEOMETRY_PYTHON) {
            execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, sys
from pypdf import PdfReader
sizes = []
for page in PdfReader(io.BytesIO(sys.stdin.buffer.read())).pages:
    page.extract_text(visitor_text=lambda text, cm, tm, font, size: sizes.append(size) if text.strip() == 'Pump checks' else None)
assert sizes == [float(sys.argv[1])], sizes`, String(fontSize)], {input: pdf});
        }
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    };
    const editable = new URL(url.href);
    editable.searchParams.set("from", owner);
    editable.searchParams.set("include", "manual.adoc");
    await page.goto(editable.href);
    await open();
    assert.equal(await nesting.inputValue(), opaque ? "preserve" : "+1");
    await page.keyboard.press("Escape");
    await form.waitFor({state: "hidden"});
    await show.click();
    await heading(4);
    await publish(13);
    await hide.click();
    await open();
    if (opaque) await form.getByLabel("Encoding", {exact: true}).fill("UTF-8");
    else await nesting.selectOption({label: "Use a fixed offset of 1 level"});
    await form.getByRole("button", {name: "Apply include changes", exact: true}).click();
    await form.waitFor({state: "hidden"});
    await save(expected);
    await show.click();
    await heading(opaque ? 4 : 3);
    await publish(opaque ? 13 : 18);
    await hide.click();
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    await save(original);
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    await save(expected);
    await page.reload();
    await show.click();
    await heading(opaque ? 4 : 3);
    passed(`Source-hidden Include heading nesting verified ${opaque ? "preserving an attribute offset" : "relative versus fixed offset"}, exact save, Undo/Redo, reopened hierarchy, and pinned PDF heading size.`);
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
