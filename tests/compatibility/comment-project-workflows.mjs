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
const project = await mkdtemp(join(tmpdir(), "asciidoc-comment-owners-"));
const rootFile = "chapters/manual.adoc";
const ownerFile = "topics/owner.adoc";
const excerptFile = "topics/excerpt.adoc";
const crlf = text => text.replaceAll("\n", "\r\n");
const root = crlf("= Workshop manual\n\n// Root review note.\nRoot paragraph.\n\ninclude::../topics/owner.adoc[]\n\ninclude::../topics/owner.adoc[]\n\ninclude::../topics/excerpt.adoc[lines=5]\n");
const owner = crlf("// tag::procedure[]\n//  Original owner note.\nOwner paragraph.\n\nRetain this topic neighbor.\n// end::procedure[]\n");
const excerpt = crlf("// Excerpt owner note.\n\nParagraph outside the excerpt.\n\nVisible excerpt paragraph.\n");
const withNote = owner.replace("Owner paragraph.\r\n", crlf("Owner paragraph.\n\n////\nPrivate draft note.\nKeep this discussion in the topic.\n////\n"));
const finalOwner = withNote.replace("Original owner note.", "Edited owner note.");
const pathFor = file => join(project, file);
const canvas = page => page.frameLocator(".preview > iframe");

let server;
let browser;
try {
    await mkdir(pathFor("chapters"));
    await mkdir(pathFor("topics"));
    await writeFile(pathFor(rootFile), root);
    await writeFile(pathFor(ownerFile), owner);
    await writeFile(pathFor(excerptFile), excerpt);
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
    const copies = canvas(page).locator(`p[data-included-text=${JSON.stringify(ownerFile)}]`).getByText("Owner paragraph.", {exact: true});
    const visibleExcerpt = canvas(page).locator(`p[data-included-text=${JSON.stringify(excerptFile)}]`).getByText("Visible excerpt paragraph.", {exact: true});
    const review = () => chooseCommand(page, "review", "Review comments…");
    const form = page.getByRole("form", {name: "Review comments", exact: true});
    const text = form.getByLabel("Comment text", {exact: true});
    const choose = name => form.getByRole("button", {name, exact: true}).click();
    const submit = () => form.getByRole("button", {name: "Save comment", exact: true}).click();
    const saveIncluded = page.getByRole("button", {name: "Save included edits", exact: true});
    const checkFiles = async (expected, expectedExcerpt = excerpt) => {
        assert.equal(await readFile(pathFor(ownerFile), "utf8"), expected);
        assert.equal(await readFile(pathFor(rootFile), "utf8"), root);
        assert.equal(await readFile(pathFor(excerptFile), "utf8"), expectedExcerpt);
    };
    const assemble = async () => {
        await page.getByRole("button", {name: "Show included references", exact: true, pressed: true}).click();
        await copies.nth(1).waitFor();
        await visibleExcerpt.waitFor();
        assert.equal(await page.locator("textarea.source").isVisible(), false);
    };
    const saveOwner = async (file = ownerFile) => {
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
            saveIncluded.click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        assert.equal(response.request().postDataJSON().document, file);
        await page.getByRole("status").getByText("Included edits saved.", {exact: true}).waitFor();
    };
    const published = async () => {
        if (!pdfChecks) {
            skipped();
            return null;
        }
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        const printed = extractPdfText(await response.body());
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
        return printed;
    };

    await page.goto(url.href);
    await assemble();
    const baseline = await published();
    if (baseline !== null) assert.equal([...baseline.matchAll(/Owner paragraph\./g)].length, 2);
    await canvas(page).getByText("Root paragraph.", {exact: true}).click();
    await review();
    assert.deepEqual(await form.getByRole("group", {name: "Existing comments"}).getByRole("button").allTextContents(), ["Root review note."]);
    await text.press("Escape");
    await copies.nth(1).click();
    const box = await copies.nth(1).boundingBox();
    await review();
    await form.getByText(`File: ${ownerFile}`, {exact: true}).waitFor({timeout: 5000});
    assert.deepEqual(await copies.nth(1).boundingBox(), box);
    assert.deepEqual(await form.getByRole("group", {name: "Existing comments"}).getByRole("button").allTextContents(), ["Original owner note."]);
    await choose("Original owner note.");
    await text.fill("Do not keep this edit.");
    await text.press("Escape");
    await form.waitFor({state: "hidden"});
    assert.equal(await saveIncluded.count(), 0);
    await checkFiles(owner);

    await copies.first().click();
    await review();
    await form.getByLabel("Comment style", {exact: true}).selectOption("block");
    await text.fill("Private draft note.\nKeep this discussion in the topic.");
    await submit();
    await form.waitFor({state: "hidden"});
    await saveIncluded.waitFor();
    await copies.first().click();
    await page.keyboard.press("ControlOrMeta+z");
    await saveIncluded.waitFor({state: "hidden"});
    await copies.nth(1).click();
    await review();
    assert.equal(await form.getByRole("button", {name: "Private draft note.", exact: true}).count(), 0);
    await text.press("Escape");
    await copies.nth(1).click();
    await page.keyboard.press("ControlOrMeta+Shift+z");
    await saveOwner();
    await checkFiles(withNote);
    assert.equal(await published(), baseline);

    await page.reload();
    await assemble();
    await copies.nth(1).click();
    await review();
    await choose("Private draft note.");
    assert.equal(await text.inputValue(), "Private draft note.\nKeep this discussion in the topic.");
    await choose("Original owner note.");
    await text.fill("Edited owner note.");
    await submit();
    await saveOwner();
    await checkFiles(finalOwner);
    await copies.first().click();
    await review();
    await choose("Edited owner note.");
    await form.getByRole("button", {name: "Delete comment", exact: true}).click();
    await saveOwner();
    const deleted = finalOwner.replace("//  Edited owner note.\r\n", "");
    await checkFiles(deleted);
    assert.equal(await published(), baseline);

    await visibleExcerpt.click();
    await review();
    await form.getByText(`File: ${excerptFile}`, {exact: true}).waitFor();
    await choose("Excerpt owner note.");
    await form.getByRole("button", {name: "Delete comment", exact: true}).click();
    assert.match(await form.getByRole("alert").innerText(), /line numbers/);
    await text.press("Escape");
    assert.equal(await saveIncluded.count(), 0);
    await checkFiles(deleted);
    await visibleExcerpt.click();
    await review();
    await choose("Excerpt owner note.");
    await text.fill("Reviewed excerpt note.");
    await submit();
    await saveOwner(excerptFile);
    const editedExcerpt = excerpt.replace("Excerpt owner note.", "Reviewed excerpt note.");
    await checkFiles(deleted, editedExcerpt);
    await visibleExcerpt.click();
    await review();
    await text.fill("It stays after the selected line.");
    await submit();
    await saveOwner(excerptFile);
    await checkFiles(deleted, editedExcerpt + "// It stays after the selected line.\r\n");
    assert.equal(await published(), baseline);
    assert.equal(await page.locator("textarea.source").isVisible(), false);
    passed("Composed comment review passed with Source hidden, exact owner files and identical published pages.");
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
