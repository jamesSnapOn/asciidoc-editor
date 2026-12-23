import { projectService, editorDist, publisherArgs, publisherCommand } from "./project-service.mjs";
import { geometryChecks, pdfPython, skipped } from "./pdf-text.mjs";
import {guardProjectSource} from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {execFileSync, spawn} from "node:child_process";
import {once} from "node:events";
import {mkdtemp, mkdir, readFile, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {pathToFileURL} from "node:url";

const {chromium} = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const root = await mkdtemp(join(tmpdir(), "asciidoc-project-links-"));
const owner = "chapters/manual.adoc";
const topic = "topics/Pump setup.adoc";
const legacyTopic = "topics/Pump 70% guide.v2.asc";
const legacyTarget = "../topics/Pump%2070%25%20guide.v2.asc";
const target = "../topics/Pump%20setup.adoc";
const before = "= Workshop manual\r\n\r\nRead the pump instructions.  \r\n\r\nKeep this *note*.\r\n";
const inserted = before.replace("the pump instructions", `xref:${target}#valve[the pump instructions]`);
const retargeted = inserted.replace("#valve[", "#_maintenance[");
const legacyLink = retargeted.replace(
    `xref:${target}#_maintenance[the pump instructions]`,
    `<<${legacyTarget}#_maintenance,the pump instructions>>`,
);
const linked = [
    "= Pump setup",
    ":parts: chapters",
    "",
    "[[valve]]",
    "== Check the *valve*",
    "",
    "Confirm the position.",
    "",
    ...Array.from({length: 24}, (_, index) => [`Keep service note ${index + 1} available.`, ""]).flat(),
    "== Maintenance",
    "",
    "Inspect the condition.",
    "",
    "[#gauge-position]",
    ".Gauge position",
    "image::dial.svg[Pressure dial]",
    "",
    "[#measurements]",
    ".Recorded pressure",
    "|===",
    "|Gauge |275 kPa",
    "|===",
    "",
    "[#procedure-script]",
    ".Test command",
    "----",
    "confirm the reading",
    "----",
    "",
    "Check [[inspection-point,The service door]]the service door afterwards.",
    "",
    "include::{parts}/settings.adoc[tag=published]",
    "",
].join("\r\n");
const canvas = page => page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");
let server;
let browser;
try {
    await mkdir(join(root, "chapters"));
    await mkdir(join(root, "topics"));
    await mkdir(join(root, "topics", "chapters"));
    await writeFile(join(root, "topics", "chapters", "settings.adoc"), [
        "// tag::published[]", "[[pressure-limits]]", "== Recommended limits", "",
        "include::ranges.adoc[]", "", "// end::published[]", "",
        "[[hidden-limits]]", "== Confidential notes", "",
    ].join("\n"));
    await writeFile(join(root, "topics", "chapters", "ranges.adoc"),
        "[[pressure-ranges]]\n=== Ranges by model\n\nKeep these values.\n");
    await writeFile(join(root, owner), before);
    await writeFile(join(root, topic), linked);
    await writeFile(join(root, legacyTopic), linked.replace("Pump setup", "Pump service guide"));
    await writeFile(join(root, "topics", "dial.svg"),
        '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><circle cx="20" cy="20" r="18" fill="#194b75"/></svg>');
    await writeFile(join(root, "topics", "Excerpt.txt"), "A listing excerpt.\n");
    server = spawn(projectService, [
        "--project-root", root, "--document", owner,
        "--dist", editorDist, "--port", "0",
        ...publisherArgs, "--edit-project-files",
    ]);
    const url = await serverUrl(server);
    url.searchParams.set("from", owner);
    url.searchParams.set("include", "manual.adoc");
    browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
    const page = await browser.newPage();
    await guardProjectSource(page.context());
    await page.route(/^https?:\/\//, route => new URL(route.request().url()).origin === url.origin ? route.continue() : route.abort());
    await page.goto(url.href);
    const rendered = canvas(page);
    const browse = page.getByRole("button", {name: "Choose project document", exact: true});
    const chooser = page.getByRole("group", {name: "Project file chooser", exact: true});
    const headings = page.getByRole("combobox", {name: /^(Heading|Destination) in project document$/});
    const address = page.getByRole("textbox", {name: "Link to", exact: true});
    const link = rendered.getByRole("link", {name: "the pump instructions", exact: true});
    const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const verifyFiles = async expected => {
        assert.equal(await readFile(join(root, owner), "utf8"), expected);
        assert.equal(await readFile(join(root, topic), "utf8"), linked);
        assert.equal(await readFile(join(root, legacyTopic), "utf8"), linked.replace("Pump setup", "Pump service guide"));
        await sourceHidden();
    };
    const save = async text => {
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
            page.getByRole("button", {name: "Save to project", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        assert.equal(response.request().postDataJSON().document, owner);
        await page.getByRole("status").getByText("No unsaved changes", {exact: true}).waitFor();
        await verifyFiles(text);
    };
    const selectDocument = async () => {
        await browse.click();
        await chooser.getByRole("button", {name: "Open topics", exact: true}).click();
        const filter = chooser.getByRole("searchbox", {name: "Filter files in this folder", exact: true});
        await chooser.getByRole("button", {name: "Choose Pump setup.adoc", exact: true}).waitFor();
        assert.equal(await chooser.getByRole("button", {name: "Choose Excerpt.txt", exact: true}).count(), 0);
        await filter.press("Enter");
        await chooser.waitFor();
        await filter.fill("PUMP set");
        await filter.press("Enter");
        await headings.waitFor();
    };

    await sourceHidden();
    const prose = rendered.getByText("Read the pump instructions.", {exact: true});
    await prose.evaluate(paragraph => {
        const document = paragraph.ownerDocument;
        const range = document.createRange();
        const host = paragraph.closest('[contenteditable="true"]');
        host.focus();
        range.setStart(paragraph.firstChild, "Read ".length);
        range.setEnd(paragraph.firstChild, "Read the pump instructions".length);
        document.getSelection().removeAllRanges();
        document.getSelection().addRange(range);
    });
    await page.getByTitle("Insert a link", {exact: true}).click();
    await browse.click();
    await chooser.getByRole("searchbox", {name: "Filter files in this folder", exact: true}).press("Escape");
    await chooser.waitFor({state: "hidden"});
    assert(await browse.evaluate(button => button === button.ownerDocument.activeElement));
    await verifyFiles(before);
    await selectDocument();
    await headings.selectOption({label: "Ranges by model"});
    assert.equal(await address.inputValue(), `${target}#pressure-ranges`);
    assert.equal(await headings.locator('option[value="hidden-limits"]').count(), 0);
    const assembled = new URL(await page.getByRole("link", {name: "Open linked document", exact: true}).evaluate(a => a.dataset.editProjectReference || a.href), page.url());
    await page.getByRole("link", {name: "Open linked document", exact: true}).click();
    const nested = canvas(page).locator("h3#pressure-ranges");
    await nested.waitFor();
    assert.equal(assembled.hash, "#pressure-ranges");
    assert.equal(await page.locator("textarea.source:visible").count(), 0);
    await page.locator(".document-tabs [aria-selected=true] + .close-tab").click();
    await headings.selectOption({label: "Check the valve"});
    assert.equal(await address.inputValue(), `${target}#valve`);
    await page.getByRole("button", {name: "Insert link", exact: true}).click();
    await link.waitFor();
    const written = page.getByRole("button", {name: "Save to project", exact: true});
    await written.waitFor();
    await save(inserted);

    await link.press("Alt+Enter");
    await headings.waitFor();
    assert.equal(await headings.inputValue(), "valve");
    await headings.selectOption({label: "Maintenance"});
    const opened = new URL(await page.getByRole("link", {name: "Open linked document", exact: true}).evaluate(a => a.dataset.editProjectReference || a.href), page.url());
    await page.getByRole("link", {name: "Open linked document", exact: true}).click();
    const destination = canvas(page).getByRole("heading", {name: "Maintenance", exact: true});
    await destination.waitFor();
    assert.equal(opened.hash, "#_maintenance");
    assert(await destination.evaluate(element => {
        const view = element.ownerDocument.defaultView;
        const top = element.getBoundingClientRect().top;
        return view.scrollY > 0 && top >= 0 && top < view.innerHeight;
    }), "opening the linked document scrolls to the chosen heading");
    assert.equal(await page.locator("textarea.source:visible").count(), 0);
    await page.locator(".document-tabs [aria-selected=true] + .close-tab").click();
    await page.keyboard.press("Escape");
    await browse.waitFor({state: "hidden"});
    await verifyFiles(inserted);
    assert.equal(await link.getAttribute("href"), "../topics/Pump%20setup.html#valve");
    await link.press("Alt+Enter");
    await headings.selectOption({label: "Maintenance"});
    await page.getByRole("button", {name: "Save link", exact: true}).click();
    await save(retargeted);
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    await save(inserted);
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    await save(retargeted);
    await page.reload();
    await link.press("Alt+Enter");
    await headings.waitFor();
    assert.equal(await headings.inputValue(), "_maintenance");
    await page.keyboard.press("Escape");
    await sourceHidden();
    await verifyFiles(retargeted);
    await link.press("Alt+Enter");
    await browse.click();
    await chooser.getByRole("button", {name: "Open topics", exact: true}).click();
    await chooser.getByRole("button", {name: "Choose Pump 70% guide.v2.asc", exact: true}).click();
    await headings.selectOption({label: "Maintenance"});
    await page.getByRole("button", {name: "Save link", exact: true}).click();
    await save(legacyLink);
    await page.reload();
    await link.press("Alt+Enter");
    await headings.waitFor();
    assert.equal(await headings.inputValue(), "_maintenance");
    assert.equal(await link.getAttribute("href"), "../topics/Pump%2070%25%20guide.v2.html#_maintenance");
    await page.keyboard.press("Escape");
    const linkedPage = new URL(await link.evaluate(a => a.dataset.editProjectReference || a.href), page.url());
    await link.click();
    const openedHeading = canvas(page).getByRole("heading", {name: "Maintenance", exact: true});
    await openedHeading.waitFor();
    assert.equal(linkedPage.searchParams.get("include"), "../topics/Pump 70% guide.v2.asc");
    assert.equal(linkedPage.hash, "#_maintenance");
    assert.equal(await page.locator("textarea.source:visible").count(), 0);
    await page.locator(".document-tabs [aria-selected=true] + .close-tab").click();
    await verifyFiles(legacyLink);

    if (geometryChecks) {
        const [published] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(published.status(), 200, published.ok() ? "" : await published.text());
        const report = execFileSync(pdfPython, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
urls = []
for page in pdf.pages:
    for ref in page.get("/Annots", []):
        action = ref.get_object().get("/A") or {}
        if action.get("/S") == "/URI":
            urls.append(action.get("/URI"))
print(json.dumps(urls))`], {input: await published.body(), encoding: "utf8"});
        assert.deepEqual(JSON.parse(report), ["../topics/Pump%2070%25%20guide.v2.pdf#_maintenance"]);
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    } else skipped("PDF geometry checks");
    console.log("Source-hidden project link creation and editing passed directory search, heading selection, cancel, exact owner-only save, Undo/Redo and reopen.");

    await link.press("Alt+Enter");
    await headings.waitFor();
    const logicalDestinations = [
        ["Headings", "pressure-limits", /Recommended limits/],
        ["Headings", "pressure-ranges", /Ranges by model/],
        ["Figures", "gauge-position", /Gauge position/],
        ["Tables", "measurements", /Recorded pressure/],
        ["Listings and literal blocks", "procedure-script", /Test command/],
        ["Bookmarks", "inspection-point", /The service door/],
    ];
    for (const [group, id, label] of logicalDestinations) {
        await headings.locator(`optgroup[label="${group}"] option[value="${id}"]`).waitFor({state: "attached", timeout: 5000});
        assert.match((await headings.locator(`option[value="${id}"]`).textContent()).trim(), label);
    }
    await headings.selectOption("gauge-position");
    assert.equal(await address.inputValue(), `${legacyTarget}#gauge-position`);
    await page.keyboard.press("Escape");
    await browse.waitFor({state: "hidden"});
    await verifyFiles(legacyLink);
    await link.press("Alt+Enter");
    await headings.selectOption("gauge-position");
    const openedFigure = new URL(await page.getByRole("link", {name: "Open linked document", exact: true}).evaluate(a => a.dataset.editProjectReference || a.href), page.url());
    await page.getByRole("link", {name: "Open linked document", exact: true}).click();
    await canvas(page).locator(".imageblock#gauge-position").waitFor();
    assert.equal(openedFigure.hash, "#gauge-position");
    assert.equal(await page.locator("textarea.source:visible").count(), 0);
    await page.locator(".document-tabs [aria-selected=true] + .close-tab").click();
    await page.getByRole("button", {name: "Save link", exact: true}).click();
    const figureLink = legacyLink.replace("#_maintenance,", "#gauge-position,");
    await save(figureLink);
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    await save(legacyLink);
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    await save(figureLink);
    await page.reload();
    await link.press("Alt+Enter");
    await headings.waitFor();
    assert.equal(await headings.inputValue(), "gauge-position");
    await page.keyboard.press("Escape");
    if (geometryChecks) {
        const [figureReference] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(figureReference.status(), 200);
        const targetPdf = join(root, "pump-output.pdf");
        execFileSync(publisherCommand.file, ["-o", targetPdf, join(root, legacyTopic)], {env: publisherCommand.env});
        const proof = JSON.parse(execFileSync(pdfPython, ["-c", `
import io, json, sys
from pypdf import PdfReader
source = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
target = PdfReader(sys.argv[1])
outbound = [entry.get_object().get('/A', {}).get('/URI') for page in source.pages for entry in page.get('/Annots', [])]
print(json.dumps({'links': [url for url in outbound if url], 'targets': list(target.named_destinations)}))
`, targetPdf], {input: await figureReference.body(), encoding: "utf8"}));
        assert.deepEqual(proof.links, ["../topics/Pump%2070%25%20guide.v2.pdf#gauge-position"]);
        for (const [, id] of logicalDestinations) assert(proof.targets.includes(id), id);
        console.log("The pinned PDFs contain the chosen named blocks and bookmarks.");
    } else skipped("PDF geometry checks");
    console.log("Source-hidden project destination picker and exact owner-only repair verified named blocks and bookmarks.");

    const retiredLink = figureLink.replace("#gauge-position,", "#retired-gauge,");
    await writeFile(join(root, owner), retiredLink);
    const repair = await browser.newPage();
    await guardProjectSource(repair.context());
    await repair.route(/^https?:\/\//, route => new URL(route.request().url()).origin === url.origin ? route.continue() : route.abort());
    await repair.goto(url.href);
    const broken = canvas(repair).getByRole("link", {name: "the pump instructions", exact: true});
    await broken.press("Alt+Enter");
    const repairChoice = repair.getByRole("combobox", {name: "Destination in project document", exact: true});
    await repair.getByText("The current destination is not visible in this document's preview.", {exact: true}).waitFor();
    assert.equal(await repairChoice.inputValue(), "retired-gauge");
    assert.equal(await repair.getByRole("textbox", {name: "Link to", exact: true}).inputValue(), `${legacyTarget}#retired-gauge`);
    await repairChoice.selectOption("inspection-point");
    await repair.getByRole("button", {name: "Save link", exact: true}).click();
    const [repaired] = await Promise.all([
        repair.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
        repair.getByRole("button", {name: "Save to project", exact: true}).click(),
    ]);
    assert.equal(repaired.status(), 200);
    await verifyFiles(retiredLink.replace("#retired-gauge,", "#inspection-point,"));
    assert.equal(await repair.locator("textarea.source").isVisible(), false);
    await repair.close();
} finally {
    await browser?.close();
    if (server && server.exitCode === null && server.signalCode === null) {
        const exited = once(server, "exit");
        server.kill();
        await exited;
    }
    await rm(root, {recursive: true, force: true});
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
