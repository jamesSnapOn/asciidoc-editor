import { projectService, editorDist, publisherArgs } from "./project-service.mjs";
import { chooseCommand, guardProjectSource } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, mkdir, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { extractPdfText, pdfChecks, skipped, passed } from "./pdf-text.mjs";

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const project = await mkdtemp(join(tmpdir(), "asciidoc-include-file-picker-"));
const owner = "chapters/manual.adoc";
const pumpFile = "topics/mechanical/Pump setup.adoc";
const backupFile = "topics/mechanical/Backup guide.adoc";
const editing = process.argv.includes("--attribute");
const readOnly = process.argv.includes("--read-only");
const inspecting = process.argv.includes("--inspect");
const ending = "\r\n";
const preface = ["= Workshop manual", ":parts: ../topics/mechanical", "", "Keep this introduction.", ""].join(ending);
const original = editing ? `${preface}${ending}include::{parts}/Pump setup.adoc[tag=published, indent=0, custom="unchanged value"] \t${ending}` : preface;
const expected = editing ? original.replace("{parts}/Pump setup.adoc", "../topics/mechanical/Backup guide.adoc")
    : `${preface}${ending}include::../topics/mechanical/Pump setup.adoc[]${ending}`;
const pump = ["// tag::published[]", "Follow the pump setup instructions.", "// end::published[]", ""].join(ending);
const backup = ["// tag::published[]", "Follow the replacement backup guide.", "// end::published[]", ""].join(ending);
const pathFor = filename => join(project, filename);
const canvas = page => page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");
let server;
let browser;
try {
    await mkdir(pathFor("chapters"));
    await mkdir(pathFor("topics/mechanical"), {recursive: true});
    await writeFile(pathFor(owner), original);
    await writeFile(pathFor(pumpFile), pump);
    await writeFile(pathFor(backupFile), backup);
    await writeFile(pathFor("topics/mechanical/illustration.png"), "not a topic");
    await writeFile(pathFor("topics/mechanical/.draft.adoc"), "= Private draft\n");
    await symlink(pathFor(pumpFile), pathFor("topics/mechanical/Linked topic.adoc"));
    server = spawn(projectService, [
        "--project-root", project, "--document", owner,
        "--dist", editorDist, "--port", "0",
        ...publisherArgs,
        ...(readOnly ? ["--read-only"] : []),
    ]);
    const url = await serverUrl(server);
    browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
    const page = await browser.newPage();
    await guardProjectSource(page.context());
    await page.context().route(/^https?:\/\//, route => new URL(route.request().url()).origin === url.origin ? route.continue() : route.abort());
    const form = page.getByRole("form", {name: editing ? "Edit include" : "Insert include", exact: true});
    const chooser = form.getByRole("group", {name: "Project file chooser", exact: true});
    const targetInput = form.getByLabel("File path or URL", {exact: true});
    const browse = form.getByRole("button", {name: "Choose project file", exact: true});
    const filter = chooser.getByLabel("Filter files in this folder", {exact: true});
    const hidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const openEditor = async () => {
        if (editing) await canvas(page).locator("a[data-edit-include]").press("Alt+Enter");
        else {
            await canvas(page).getByText("Keep this introduction.", {exact: true}).click();
            await chooseCommand(page, "insert", "Include file…");
        }
        await form.waitFor();
    };
    const checkFiles = async text => {
        await hidden();
        assert.equal(await readFile(pathFor(owner), "utf8"), text);
        assert.equal(await readFile(pathFor(pumpFile), "utf8"), pump);
        assert.equal(await readFile(pathFor(backupFile), "utf8"), backup);
    };
    const save = async text => {
        const [saved] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
            page.getByRole("button", {name: "Save to project", exact: true}).click(),
        ]);
        assert.equal(saved.status(), 200, saved.ok() ? "" : await saved.text());
        assert.equal(saved.request().postDataJSON().document, owner);
        await page.getByRole("status").getByText("No unsaved changes", {exact: true}).waitFor();
        await checkFiles(text);
    };
    const openFolder = async () => {
        await browse.click();
        await chooser.getByRole("button", {name: "Open topics", exact: true}).click();
        await chooser.getByRole("button", {name: "Open mechanical", exact: true}).click();
        await chooser.getByRole("button", {name: "Choose Pump setup.adoc", exact: true}).waitFor();
    };

    const editable = new URL(url.href);
    if (!readOnly) {
        editable.searchParams.set("from", owner);
        editable.searchParams.set("include", "manual.adoc");
    }
    await page.goto(editable.href);
    await openEditor();
    if (readOnly) {
        assert.equal(await browse.count(), 0);
        await targetInput.fill("../topics/mechanical/Pump setup.adoc");
        await page.keyboard.press("Escape");
        await form.waitFor({state: "hidden"});
        await checkFiles(original);
        console.log("Read-only Include draft kept typed paths available without opening the project file chooser.");
    } else {
        await openFolder();
        await filter.focus();
        await page.keyboard.press("Escape");
        await chooser.waitFor({state: "hidden"});
        await form.waitFor();
        await checkFiles(original);
        await openFolder();
        await chooser.getByRole("button", {name: "Up one folder", exact: true}).click();
        await chooser.getByRole("button", {name: "Open mechanical", exact: true}).click();
        await chooser.getByRole("button", {name: "Choose Pump setup.adoc", exact: true}).waitFor();
        assert.equal(await chooser.getByRole("button", {name: /Linked topic|draft\.adoc|illustration\.png/}).count(), 0);
        if (editing) {
            await chooser.getByRole("button", {name: "Choose Pump setup.adoc", exact: true}).click();
            assert.equal(await targetInput.inputValue(), "{parts}/Pump setup.adoc");
            await openFolder();
        }
        await filter.fill(editing ? "backUP" : "pump SET");
        await chooser.getByRole("button", {name: editing ? "Choose Pump setup.adoc" : "Choose Backup guide.adoc", exact: true}).waitFor({state: "hidden"});
        await chooser.getByRole("button", {name: editing ? "Choose Backup guide.adoc" : "Choose Pump setup.adoc", exact: true}).click();
        await chooser.waitFor({state: "hidden"});
        assert.equal(await targetInput.inputValue(), editing ? "../topics/mechanical/Backup guide.adoc" : "../topics/mechanical/Pump setup.adoc");
        if (inspecting) {
            const link = form.getByRole("link", {name: "Open included file", exact: true});
            await link.waitFor({timeout: 5000});
            const destination = new URL(await link.getAttribute("href"), page.url());
            assert.equal(destination.searchParams.get("include"), await targetInput.inputValue());
            await link.click();
            const expectedText = editing ? "Follow the replacement backup guide." : "Follow the pump setup instructions.";
            await canvas(page).getByText(expectedText, {exact: true}).waitFor();
            assert.equal(await page.locator("textarea.source:visible").count(), 0);
            await page.locator(".document-tabs [aria-selected=true] + .close-tab").click();
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            await checkFiles(original);
            console.log("Source-hidden Include inspection opened the chosen topic before insertion and preserved both project files through Escape.");
        } else {
            await form.getByRole("button", {name: editing ? "Apply include changes" : "Insert include", exact: true}).click();
            await form.waitFor({state: "hidden"});
            await save(expected);
            if (pdfChecks) {
                const [pdf] = await Promise.all([
                    page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
                    page.getByRole("button", {name: "PDF preview", exact: true}).click(),
                ]);
                assert.equal(pdf.status(), 200, pdf.ok() ? "" : await pdf.text());
                const printed = extractPdfText(await pdf.body());
                assert.match(printed, /Keep this introduction/);
                assert.equal(printed.includes("Follow the pump setup instructions."), !editing);
                assert.equal(printed.includes("Follow the replacement backup guide."), editing);
                await page.getByRole("button", {name: "Back to editor", exact: true}).click();
            } else skipped();
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            await save(original);
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await save(expected);
            await page.reload();
            await canvas(page).locator("a[data-edit-include]").waitFor();
            await checkFiles(expected);
            passed(`Source-hidden project file chooser verified ${editing ? "preserving and changing an attributed reference" : "selecting a managed topic without typing a path"}, exact save, Undo/Redo, reopen, and pinned PDF.`);
        }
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
