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
const project = await mkdtemp(join(tmpdir(), "asciidoc-move-included-section-"));
const rootFile = "chapters/manual.adoc";
const ownerFile = "topics/valve.adoc";
const nestedFile = "topics/common/gauge.adoc";
const crlf = text => text.replaceAll("\n", "\r\n");
const repeated = process.argv.includes("--repeat");
const filtered = process.argv.includes("--filtered");
const excerpt = process.argv.includes("--excerpt");
const nested = process.argv.includes("--nested");
const collision = process.argv.includes("--collision");
const generated = process.argv.includes("--generated");
const count = repeated ? 2 : 1;
const include = `include::../topics/valve.adoc[${filtered ? "tag=published" : ""}]`;
const extra = repeated ? `\n${include}\n` : excerpt ? "\ninclude::../topics/./valve.adoc[lines=4]\n" : "";
const headerAttributes = generated ? ":series: readings\n" : "";
const destination = generated ? "_gauge_readings" : "gauge-reading";
const root = crlf(`= Valve manual\n${headerAttributes}\nSee <<${destination},the existing gauge reading>>.\n\n== Root lead-in\n\nRetain this lead paragraph.\n\n${include}\n${extra}\n== Root closing\n\nRetain this closing paragraph.\n`);
const first = crlf("[[calibration]]\n== Calibration\n\n") + "Calibrate the gauge.\n\n"
    + (nested ? crlf("include::common/gauge.adoc[]\n\n") : "")
    + crlf(generated ? "=== Gauge {series}\n\nRecord three readings.  " : "[[gauge-reading]]\n=== Gauge reading\n\nRecord three readings.  ");
const second = "[#inspection]\n" + crlf("== Inspection\n\n")
    + (generated ? "=== Gauge readings\r\n\r\n" : "")
    + (collision ? "[[gauge-reading]]\r\n" : "") + "Examine the seals.  ";
const gap = "\r\n  \r\n";
const owner = (filtered ? crlf("// tag::published[]\n\n") : "") + first + gap + second + "\n"
    + (filtered ? crlf("// end::published[]\n") : "");
const swapped = owner.replace(`${first}${gap}${second}`, `${second}${gap}${first}`);
const nestedSource = "Keep the separately owned gauge paragraph.\r\n";
const pathFor = filename => join(project, filename);
const canvas = page => page.frameLocator(".preview > iframe");
let server;
let browser;
try {
    await mkdir(pathFor("chapters"));
    await mkdir(pathFor("topics/common"), {recursive: true});
    await writeFile(pathFor(rootFile), root);
    await writeFile(pathFor(ownerFile), owner);
    await writeFile(pathFor(nestedFile), nestedSource);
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
    const main = canvas(page).getByRole("heading", {name: "Calibration", exact: true})
        .and(canvas(page).locator("[data-included-text]")).nth(count - 1);
    const saveIncluded = page.getByRole("button", {name: "Save included edits", exact: true});
    const status = page.getByRole("status");
    const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const assemble = async () => {
        await page.getByRole("button", {name: "Show included references", exact: true, pressed: true}).click();
        await main.waitFor();
        if (nested) await canvas(page).getByText("Keep the separately owned gauge paragraph.", {exact: true}).waitFor();
        await sourceHidden();
    };
    const check = async expected => {
        await sourceHidden();
        assert.equal(await readFile(pathFor(ownerFile), "utf8"), expected);
        assert.equal(await readFile(pathFor(rootFile), "utf8"), root);
        assert.equal(await readFile(pathFor(nestedFile), "utf8"), nestedSource);
    };
    const saveOwner = async expected => {
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
            saveIncluded.click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        assert.equal(response.request().postDataJSON().document, ownerFile);
        await status.getByText("Included edits saved.", {exact: true}).waitFor();
        await check(expected);
    };
    const order = async inspectionFirst => {
        const pair = inspectionFirst ? ["Inspection", "Calibration", "Gauge reading"] : ["Calibration", "Gauge reading", "Inspection"];
        const expected = ["Root lead-in", ...Array.from({length: count}, () => pair).flat(), "Root closing"];
        await page.waitForFunction(ordering => {
            const headings = document.querySelector(".preview > iframe")?.contentDocument?.querySelectorAll("h2,h3");
            return headings && JSON.stringify(Array.from(headings, element => element.textContent.trim())) === JSON.stringify(ordering);
        }, expected, {timeout: 5000});
        const href = await canvas(page).getByRole("link", {name: "the existing gauge reading", exact: true}).getAttribute("href");
        assert.equal(href, "#gauge-reading");
    };
    const focus = () => page.waitForFunction(index => {
        const doc = document.querySelector(".preview > iframe")?.contentDocument;
        const heading = doc?.querySelectorAll('h2[id="calibration"][contenteditable="true"]')[index];
        return heading && doc.activeElement === heading;
    }, count - 1, {timeout: 5000});
    const command = direction => page.getByRole("button", {name: `Move section ${direction}`, exact: true}).click({timeout: 4000});
    const publish = async () => {
        if (!pdfChecks) return skipped();
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        const pdf = await response.body();
        const printed = extractPdfText(pdf);
        const expected = ["Examine the seals.", "Calibrate the gauge.", "Record three readings."];
        assert.deepEqual([...printed.matchAll(/Examine the seals\.|Calibrate the gauge\.|Record three readings\./g)].map(match => match[0]), Array.from({length: count}, () => expected).flat());
        if (process.env.PDF_GEOMETRY_PYTHON) {
            execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
assert "gauge-reading" in pdf.named_destinations
assert any(annot.get_object().get("/Dest") == "gauge-reading" for page in pdf.pages for annot in page.get("/Annots", []))`], {input: pdf});
        }
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    };

    await page.goto(url.href);
    await assemble();
    if (generated) {
        assert.deepEqual(await canvas(page).locator("h3").evaluateAll(headings => headings.map(heading => heading.id)), ["_gauge_readings", "_gauge_readings_2"]);
    }
    await main.click();
    await command("down");
    if (filtered || excerpt || nested || collision || generated) {
        const reason = filtered || excerpt ? /included as an excerpt/ : nested ? /crosses content owned by another/ : generated ? /automatically generated link target/ : /share a link target/;
        await status.getByText(reason).waitFor();
        assert.equal(await saveIncluded.count(), 0);
        await check(owner);
        const protectedContent = filtered ? "the tagged include" : excerpt ? "the alternate-path numeric excerpt" : nested ? "the other topic’s nested content" : generated ? "a generated link destination that depends on root attributes" : "the shared link destination";
        console.log(`Managed section movement protected ${protectedContent}.`);
    } else {
        await saveIncluded.waitFor();
        await order(true);
        await focus();
        await page.keyboard.press("ControlOrMeta+z");
        await saveIncluded.waitFor({state: "hidden"});
        await order(false);
        await focus();
        await page.keyboard.press("ControlOrMeta+Shift+z");
        await saveIncluded.waitFor();
        await order(true);
        await focus();
        await saveOwner(swapped);
        await publish();
        await page.reload();
        await assemble();
        await order(true);
        await main.click();
        await command("down");
        await status.getByText(/adjacent anchored section in the same included file/).waitFor();
        await check(swapped);
        await main.click();
        await command("up");
        await saveIncluded.waitFor();
        await order(false);
        await focus();
        await saveOwner(owner);
        if (!repeated) {
            await main.click();
            await command("down");
            await order(true);
            await focus();
            await page.keyboard.press("ControlOrMeta+ArrowRight");
            await page.keyboard.type(" in the field");
            await canvas(page).getByRole("heading", {name: "Calibration in the field", exact: true}).waitFor();
            await page.keyboard.press("ControlOrMeta+z");
            await order(true);
            await page.keyboard.press("ControlOrMeta+z");
            await order(false);
            await saveIncluded.waitFor({state: "hidden"});
            await check(owner);
        }
        passed(`Source-hidden section movement kept ${repeated ? "the selected repeated occurrence, " : ""}owner bytes, the full subtree, history, and the published anchor.`);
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
