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
const project = await mkdtemp(join(tmpdir(), "asciidoc-optional-include-"));
const owner = "chapters/manual.adoc";
const required = process.argv.includes("--required");
const inherited = process.argv.includes("--inherited");
const option = inherited ? "opts={include-options}" : required ? 'options="keep, optional, another"' : 'opts="custom"';
const setting = inherited ? option : required ? 'options="keep, another"' : 'opts="custom,optional"';
const ending = "\r\n";
const original = [
    "= Workshop manual", ":include-options: optional", "", "Retain the front instructions.", "",
    `include::../topics/not-present.adoc[${option}, indent=0, custom="unchanged value"] \t`, "", "Retain the later instructions.", "",
].join(ending);
const expected = inherited ? original.replace('custom="unchanged value"]', 'custom="unchanged value",encoding=UTF-8]') : original.replace(option, setting);
const pathFor = filename => join(project, filename);
const canvas = page => page.frameLocator(".preview > iframe");
let server;
let browser;
try {
    await mkdir(pathFor("chapters"));
    await writeFile(pathFor(owner), original);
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
    const optional = form.getByLabel("Allow a missing file", {exact: true});
    const show = page.getByRole("button", {name: "Show included references", exact: true, pressed: true});
    const hide = page.getByRole("button", {
      name: "Show included references",
      exact: true, pressed: false,
    });
    const hidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const open = async () => {
        await canvas(page).locator("a[data-edit-include]").press("Alt+Enter");
        await optional.waitFor({timeout: 5000});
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
        await hidden();
    };
    const publish = async optionalFile => {
        if (!pdfChecks) return skipped();
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        if (optionalFile) {
            assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
            const printed = extractPdfText(await response.body());
            assert.match(printed, /Retain the front instructions/);
            assert.match(printed, /Retain the later instructions/);
            assert.doesNotMatch(printed, /Unresolved directive/);
        } else {
            assert.equal(response.status(), 422);
            assert.match(await response.text(), /include file not found/);
        }
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    };
    const editable = new URL(url.href);
    editable.searchParams.set("from", owner);
    editable.searchParams.set("include", "manual.adoc");
    await page.goto(editable.href);
    await open();
    assert.equal(await optional.isDisabled(), inherited);
    if (!inherited) assert.equal(await optional.isChecked(), required);
    await page.keyboard.press("Escape");
    await form.waitFor({state: "hidden"});
    await open();
    if (inherited) await form.getByLabel("Encoding", {exact: true}).fill("UTF-8");
    else await optional.setChecked(!required);
    await form.getByRole("button", {name: "Apply include changes", exact: true}).click();
    await form.waitFor({state: "hidden"});
    await save(expected);
    await show.click();
    await canvas(page).getByText("Retain the later instructions.", {exact: true}).waitFor();
    if (required) await canvas(page).getByText(/Unresolved directive/).waitFor();
    else await canvas(page).getByText(/Unresolved directive/).waitFor({state: "hidden"});
    await publish(!required);
    await hide.click();
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    await save(original);
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    await save(expected);
    await page.reload();
    await open();
    assert.equal(await optional.isDisabled(), inherited);
    if (!inherited) assert.equal(await optional.isChecked(), !required);
    const workflow = inherited ? "preserving inherited options" : required ? "requiring the file again" : "allowing a missing file";
    passed(`Source-hidden Include verified ${workflow}, exact options, Undo/Redo, reopened settings, and pinned PDF.`);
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
