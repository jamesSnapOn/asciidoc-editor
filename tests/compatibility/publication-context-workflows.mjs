import { projectService, editorDist, publisherArgs } from "./project-service.mjs";
import {chooseCommand, watchSource, downloadDraft} from "./editor-workflow.mjs";
import {extractPdfText, pdfChecks, skipped} from "./pdf-text.mjs";
import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {once} from "node:events";
import {cp, mkdtemp, readFile, rm} from "node:fs/promises";
import {tmpdir} from "node:os";
import {resolve} from "node:path";
import {createInterface} from "node:readline";
import {fileURLToPath, pathToFileURL} from "node:url";

const {chromium} = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const fixture = fileURLToPath(new URL("../fixtures/publication-context/", import.meta.url));
const root = await mkdtemp(resolve(tmpdir(), "asciidoc-publications-"));
let browser;
try {
    await cp(fixture, root, {recursive: true});
    browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
    const travel = await readFile(resolve(root, "travel.adoc"));
    await checkManual("studio.adoc", "Atlas", "ST-10", ["Reception", "Production"], false);
    assert.deepEqual(await readFile(resolve(root, "travel.adoc")), travel);
    const studio = await readFile(resolve(root, "studio.adoc"));
    await checkManual("travel.adoc", "Nova", "TR-20", ["Mobile"], true);
    assert.deepEqual(await readFile(resolve(root, "studio.adoc")), studio);
} finally {
    await browser?.close();
    await rm(root, {recursive: true, force: true});
}

// Each run starts from a configured publication. Choosing a parent from an
// isolated topic is a separate workflow.
async function checkManual(file, product, number, stations, portable) {
    const original = await readFile(resolve(root, file), "utf8");
    const page = await browser.newPage({serviceWorkers: "block"});
    const violations = await watchSource(page);
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    const server = spawn(projectService, [
        "--project-root", root, "--document", file,
        "--dist", editorDist, "--port", "0",
        ...publisherArgs, "--edit-project-files",
    ]);
    let diagnostic = "";
    server.stderr.on("data", chunk => { diagnostic = (diagnostic + chunk).slice(-2000); });
    const stopped = once(server, "exit");
    try {
        const lines = createInterface({input: server.stdout});
        const [banner] = await Promise.race([once(lines, "line", {signal: AbortSignal.timeout(15000)}), stopped]);
        const url = banner?.match?.(/http:\/\/127\.0\.0\.1:\d+\//)?.[0];
        assert(url, "Preview service did not start. " + diagnostic);
        page.setDefaultTimeout(7500);
        const origin = new URL(url).origin;
        await page.route(/^https?:\/\//, route => new URL(route.request().url()).origin === origin
            ? route.continue() : route.abort());
        await page.goto(url);
        const canvas = page.frameLocator(".preview > iframe");
        const button = name => page.getByRole("button", {name, exact: true});
        await page.getByRole("button", {name: "Show included references", pressed: true}).click();
        const checkText = (text, name) => {
            const flat = text.replace(/\s+/g, " ");
            const occurrences = [...flat.matchAll(/Check the label on the ([\w ]+) unit\.\s*•?\s*Station: (\w+)\s*•?\s*Guide: ([\w-]+)/g)];
            assert.deepEqual(occurrences.map(match => match.slice(1)), stations.map(s => [name, s, number]), flat);
            assert.equal(flat.includes("Keep the carrying case."), portable);
            assert.doesNotMatch(flat, /\{(station|product|guide-number)\}/);
        };
        async function checkCanvas(name) {
            await canvas.getByText("Check the label on the " + name + " unit.", {exact: true}).first().waitFor();
            checkText(await canvas.locator("body").innerText(), name);
        }
        async function draft() {
            const saved = await downloadDraft(page);
            const chunks = [];
            for await (const chunk of await saved.createReadStream()) chunks.push(chunk);
            return Buffer.concat(chunks).toString("utf8");
        }
        await checkCanvas(product);
        await chooseCommand(page, "document", "Document attributes");
        const form = page.getByRole("form", {name: "Document attributes", exact: true});
        await form.getByLabel("Authored attribute").selectOption({label: "product"});
        const value = form.getByLabel("Value", {exact: true});
        assert.equal(await value.inputValue(), product);
        const revised = product + " Plus";
        await value.fill(revised);
        await button("Apply attribute").click();
        await form.getByRole("button", {name: "Close", exact: true}).click();
        await checkCanvas(revised);
        const expected = original.replace(":product: " + product, ":product: " + revised);
        assert.equal(await draft(), expected);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        await checkCanvas(product);
        assert.equal(await draft(), original);
        await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
        await checkCanvas(revised);
        if (pdfChecks) {
            const [pdf] = await Promise.all([
                page.waitForResponse(r => r.url().endsWith("/api/pdf-preview") && r.request().method() === "POST",
                    {timeout: 60000}),
                button("PDF preview").click(),
            ]);
            assert.equal(pdf.status(), 200, pdf.ok() ? "" : await pdf.text());
            checkText(extractPdfText(await pdf.body()), revised);
            await button("Back to editor").click();
        } else skipped();
        assert.equal(await readFile(resolve(root, file), "utf8"), original);
        const [save] = await Promise.all([
            page.waitForResponse(r => r.url().endsWith("/api/project-file") && r.request().method() === "PUT"),
            button("Save to project").click(),
        ]);
        assert.equal(save.status(), 200);
        assert.equal(await readFile(resolve(root, file), "utf8"), expected);
        const topic = "topics/identification.adoc";
        assert.deepEqual(await readFile(resolve(root, topic)), await readFile(resolve(fixture, topic)));
        await page.reload();
        await page.getByRole("button", {name: "Show included references", pressed: true}).click();
        await checkCanvas(revised);
        assert.deepEqual(violations, []);
        assert.deepEqual(errors, []);
        console.log(file, "passed with Source hidden");
    } finally {
        server.kill();
        await stopped;
        await page.close();
    }
}
