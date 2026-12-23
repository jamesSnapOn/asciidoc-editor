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
const project = await mkdtemp(join(tmpdir(), "asciidoc-include-tag-picker-"));
const owner = "chapters/manual.adoc";
const target = "topics/valve.adoc";
const mode = process.argv[2] ?? "default";
const insertion = mode === "--new";
const wildcard = mode === "--wildcard";
const replacing = mode === "--replace";
const switching = mode === "--switch";
const opaque = mode === "--opaque" || replacing;
const padding = mode === "--padding" ? " \t" : "";
const ending = "\r\n";
const directive = "include::{topics}/valve.adoc";
const prefix = `= Valve manual${ending}:topics: ../topics${ending}${opaque ? `:selection: published${ending}` : ""}${ending}Keep this front matter.${ending}`;
const properties = opaque ? 'tags={selection}' : wildcard ? 'tags="!*,published"' : 'tag = published';
const original = insertion ? prefix : `${prefix}${ending}${directive}[${properties}, indent=0, custom="unchanged value"]${padding}${ending}`;
const updated = insertion ? `${prefix}${ending}include::../topics/valve.adoc[tags=*]${ending}`
    : original.replace(properties, replacing ? 'tags=published;!draft' : opaque ? properties : wildcard ? 'tags="published,!*"' : 'tags = published;!draft')
        .replace(mode === "--opaque" ? 'indent=0' : '\u0000', 'indent=2');
const source = [
    'Keep untagged introduction.', '',
    '// tag::published[]', 'Keep approved instructions.', '',
    '// tag::draft[]', 'Remove writer notes.', '// end::draft[]', '',
    'Keep approved continuation.', '// end::published[]', '',
    '<!-- tag::appendix[] -->', 'Retain the optional appendix.', '<!-- end::appendix[] -->', '',
    '// tag::unpaired[]', 'Retain unpaired material.', '',
].join(ending);
const pathFor = filename => join(project, filename);
const canvas = page => page.frameLocator(".preview > iframe");
let server;
let browser;
try {
    await mkdir(pathFor("chapters"));
    await mkdir(pathFor("topics"));
    await writeFile(pathFor(owner), original);
    await writeFile(pathFor(target), source);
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
    const form = page.getByRole("form", {name: insertion ? "Insert include" : "Edit include", exact: true});
    const ruleTarget = form.getByLabel("Tag or region", {exact: true});
    const action = form.getByLabel("Tag rule action", {exact: true});
    const saveButton = page.getByRole("button", {name: "Save to project", exact: true});
    const status = page.getByRole("status");
    const hidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const open = async () => {
        if (insertion) {
            await canvas(page).getByText("Keep this front matter.", {exact: true}).click();
            await chooseCommand(page, "insert", "Include file…");
            await form.getByLabel("File path or URL", {exact: true}).fill("../topics/valve.adoc");
            await form.getByRole("button", {name: "Find tags", exact: true}).click();
        } else {
            await canvas(page).locator("a[data-edit-include]").press("Alt+Enter");
        }
        await form.waitFor();
        await ruleTarget.locator('option[value="appendix"]').waitFor({state: "attached", timeout: 5000});
        assert.equal(await ruleTarget.locator('option[value="unpaired"]').count(), 0);
        await hidden();
    };
    const save = async expected => {
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
            saveButton.click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        assert.equal(response.request().postDataJSON().document, owner);
        await status.getByText("No unsaved changes", {exact: true}).waitFor();
        assert.equal(await readFile(pathFor(owner), "utf8"), expected);
        assert.equal(await readFile(pathFor(target), "utf8"), source);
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
        assert.match(text, /Keep this front matter/);
        assert.match(text, /Keep approved instructions/);
        assert.match(text, /Keep approved continuation/);
        assert.equal(text.includes("Remove writer notes."), insertion || mode === "--opaque");
        assert.equal(text.includes("Keep untagged introduction."), false);
        assert.equal(text.includes("Retain the optional appendix."), insertion);
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
        await hidden();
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
    if (replacing) {
        await form.getByRole("button", {name: "Replace tag filter", exact: true}).click();
        await action.selectOption("include");
        await ruleTarget.selectOption("published");
        await form.getByRole("button", {name: "Add tag rule", exact: true}).click();
        await action.selectOption("exclude");
        await ruleTarget.selectOption("draft");
        await form.getByRole("button", {name: "Add tag rule", exact: true}).click();
    } else if (opaque) {
        await form.getByText("The existing tag filter is preserved.", {exact: true}).waitFor();
        const indentation = form.getByLabel("Content indentation", {exact: true});
        if (await indentation.count()) await indentation.selectOption("fixed");
        else await form.getByLabel("Indentation", {exact: true}).fill("2");
    } else if (wildcard) {
        await form.getByRole("button", {name: "Move Exclude all tagged regions down", exact: true}).click();
    } else {
        await action.selectOption(insertion || switching ? "include" : "exclude");
        await ruleTarget.selectOption(insertion ? "*" : "draft");
        await form.getByRole("button", {name: "Add tag rule", exact: true}).click();
        if (switching) {
            await form.getByRole("button", {name: "Change action for Include draft", exact: true}).click();
        }
    }
    await form.getByRole("button", {name: insertion ? "Insert include" : "Apply include changes", exact: true}).click();
    await form.waitFor({state: "hidden"});
    await save(updated);
    await publish();
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    await save(original);
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    await save(updated);
    await page.reload();
    await canvas(page).locator("a[data-edit-include]").waitFor();
    await hidden();
    assert.equal(await readFile(pathFor(owner), "utf8"), updated);
    assert.equal(await readFile(pathFor(target), "utf8"), source);
    passed(`Source-hidden Include tag picker verified ${mode}, exact source, Undo/Redo, reopened output, and pinned PDF.`);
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
