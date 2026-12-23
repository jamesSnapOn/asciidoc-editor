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
const project = await mkdtemp(join(tmpdir(), "asciidoc-legacy-heading-owner-"));
const rootFile = "chapters/manual.adoc";
const ownerFile = "topics/valve.adoc";
const modern = process.argv.includes("--modern");
const repeated = process.argv.includes("--repeat");
const implicit = repeated || modern || process.argv.includes("--implicit");
const closingMarkers = process.argv.includes("--symmetric") ? "  ==" : "";
const destination = implicit ? "_calibration_check" : "calibration";
const crlf = text => text.replaceAll("\n", "\r\n");
const excerpt = process.argv.includes("--lines") ? "lines=2..-1" : "tag=published";
const single = crlf(`= Valve system manual\n:toc:\n\nKeep this front matter.\n\n== Maintenance\n\ninclude::../topics/valve.adoc[${excerpt},leveloffset=+1]\n\n<<${destination},See the calibration check>>.\n`);
const root = repeated ? single.replace(`<<${destination},See the calibration check>>.`,
    `== Review\r\n\r\ninclude::../topics/valve.adoc[${excerpt},leveloffset=+1]`) : single;
const title = "Calibration check";
const revised = "Calibration check and alignment";
const pair = label => crlf(modern ? `== ${label}${closingMarkers}  \n` : `${label}  \n${"-".repeat(label.length + 1)}  \n`);
const owner = crlf("// tag::published[]\n" + (implicit ? "" : "[[calibration]]\n")) + pair(title) + crlf([
    "", "Confirm the first setting.", "", "[source,text]", "----", "Inside the listing",
    "-".repeat("Inside the listing".length), "----", "",
    ...(modern ? ["== Daily checks", "", "Keep this neighboring section.", ""] : []),
    "// end::published[]", "",
].join("\n"));
const savedOwner = owner.replace(pair(title), pair(implicit && !repeated ? `${revised} [[${destination}]]` : revised));
const pathFor = file => join(project, file);
const canvas = page => page.frameLocator(".preview > iframe");
let releaseProof;
const proofGate = new Promise(resolve => { releaseProof = resolve; });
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
    await page.route("**/api/legacy-title", async route => {
        const payload = route.request().postDataJSON();
        assert.equal(payload.file, ownerFile);
        assert([owner, savedOwner].includes(payload.source), "certify the authored lines");
        await proofGate;
        await route.continue();
    });
    const copies = canvas(page).locator("h3[data-included-text]").filter({hasText: /^Calibration check/});
    const heading = repeated ? copies.nth(1) : canvas(page).locator(`h3#${destination}[data-included-text]`);
    const saveIncluded = page.getByRole("button", {name: "Save included edits", exact: true});
    const assemble = () => page.getByRole("button", {name: "Show included references", exact: true, pressed: true}).click();
    const assertHeading = async label => {
        await heading.getByText(label, {exact: true}).waitFor();
        assert.equal(await heading.getAttribute("contenteditable"), "true");
        assert.equal(await heading.getAttribute("data-included-text"), ownerFile);
        if (repeated) {
            assert.deepEqual(await copies.allTextContents(), [label,label]);
        } else assert.equal(await canvas(page).getByRole("link", {name: "See the calibration check", exact: true}).getAttribute("href"), `#${destination}`);
        assert.equal(await page.locator("textarea.source").isVisible(), false);
    };
    const publish = async label => {
        if (!pdfChecks) return skipped();
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        const file = await response.body();
        const text = extractPdfText(file);
        assert(text.includes(label));
        assert.match(text, /Maintenance\s*\n\s*Calibration check/);
        assert.match(text, /Confirm the first setting\./);
        assert.match(text, /Inside the listing\s+------------------/);
        if (repeated) assert.equal(text.split("Confirm the first setting.").length,3);
        else assert.match(text, /See the calibration check\./);
        if (modern) assert.match(text, /Daily checks\s+Keep this neighboring section\./);
        if (process.env.PDF_GEOMETRY_PYTHON) {
            const linked = execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
matches = [name for name in pdf.named_destinations if name == sys.argv[1] or name.startswith(sys.argv[1] + "_")]
assert len(matches) == int(sys.argv[2]), (matches, pdf.named_destinations.keys())
assert any(x.get_object().get("/Dest") == sys.argv[1] for page in pdf.pages for x in page.get("/Annots", []))
print("linked")`, repeated && label===revised ? "_calibration_check_and_alignment" : destination, repeated ? "2" : "1"], {input: file, encoding: "utf8"});
            assert.equal(linked.trim(), "linked");
        }
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    };

    await page.goto(url.href);
    const verifying = page.waitForRequest(request => new URL(request.url()).pathname === "/api/legacy-title", {timeout: 7500});
    await assemble();
    await verifying;
    const unproved = canvas(page).locator(modern ? `h3#${destination}` : ".paragraph p").getByText(title, {exact: true});
    await unproved.first().waitFor();
    assert.equal(await unproved.first().getAttribute("contenteditable"), null);
    assert.equal(await heading.count(), 0);
    if (modern) {
        const proof = page.waitForResponse(response => new URL(response.url()).pathname === "/api/legacy-title");
        const proofSettles = async () => {
            releaseProof();
            const response = await proof;
            assert.equal(response.status(), 200);
            await response.finished();
            await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
        };
        if (closingMarkers) {
            const reference = canvas(page).getByRole("link", {name: "See the calibration check", exact: true});
            const anchor = await reference.elementHandle();
            await reference.hover();
            await canvas(page).getByRole("button", {name: "Edit link", exact: true}).click();
            const panel = page.locator("form.link-panel");
            await panel.waitFor();
            await proofSettles();
            assert.equal(await panel.isVisible(), true);
            assert.equal(await anchor.evaluate(element => element.isConnected), true);
            assert.equal(await heading.count(), 0, "keep the link form and its canvas anchor stable");
            await page.keyboard.press("Escape");
            await panel.waitFor({state: "hidden"});
        } else {
            const front = canvas(page).getByText("Keep this front matter.", {exact: true});
            await front.click();
            await page.keyboard.press(process.platform==="darwin" ? "Meta+ArrowRight" : "End");
            await page.keyboard.insertText(" Draft.");
            const current = canvas(page).getByText("Keep this front matter. Draft.", {exact: true});
            await current.waitFor();
            await proofSettles();
            assert.equal(await current.evaluate(node => node.ownerDocument.activeElement === node), true);
            assert.equal(await heading.count(), 0, "defer the refresh while a writer is typing");
            await page.keyboard.insertText(" Continue.");
            await canvas(page).getByText("Keep this front matter. Draft. Continue.", {exact: true}).waitFor();
        }
        await page.getByRole("button", {name: "Rich text", exact: true}).focus();
    } else {
        releaseProof();
    }
    await assertHeading(title);
    assert.equal(await canvas(page).locator(".listingblock pre").first().innerText(), "Inside the listing\n------------------");
    assert.equal(await readFile(pathFor(ownerFile), "utf8"), owner);
    await publish(title);

    await heading.click();
    await page.keyboard.press(process.platform==="darwin" ? "Meta+ArrowRight" : "End");
    await page.keyboard.type(" and alignment");
    await assertHeading(revised);
    await saveIncluded.waitFor();
    await page.keyboard.press("ControlOrMeta+z");
    await assertHeading(title);
    await saveIncluded.waitFor({state: "hidden"});
    await page.keyboard.press("ControlOrMeta+Shift+z");
    await assertHeading(revised);
    const [saved] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
        saveIncluded.click(),
    ]);
    assert.equal(saved.status(), 200, saved.ok() ? "" : await saved.text());
    assert.equal(saved.request().postDataJSON().document, ownerFile);
    await page.getByRole("status").getByText("Included edits saved.", {exact: true}).waitFor();
    assert.equal(await readFile(pathFor(ownerFile), "utf8"), savedOwner);
    assert.equal(await readFile(pathFor(rootFile), "utf8"), root);
    await publish(revised);
    await page.reload();
    await assemble();
    await assertHeading(revised);
    assert.equal(await saveIncluded.count(), 0);
    assert.equal(await readFile(pathFor(ownerFile), "utf8"), savedOwner);
    passed(`Source-hidden ${modern ? "one-line" : "legacy"} included section authoring passed with owner-only edits and a working pinned PDF link.`);
} finally {
    releaseProof();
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
