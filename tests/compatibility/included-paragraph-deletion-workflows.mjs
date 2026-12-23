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
const project = await mkdtemp(join(tmpdir(), "asciidoc-delete-included-paragraph-"));
const rootFile = "chapters/manual.adoc";
const ownerFile = "topics/valve.adoc";
const crlf = text => text.replaceAll("\n", "\r\n");
const include = "include::../topics/valve.adoc[tag=published]";
const guarded = process.argv.includes("--excerpt");
const linked = process.argv.includes("--linked");
const sole = process.argv.includes("--sole");
const occurrence = linked ? 0 : 1;
const excerpt = guarded ? "\ninclude::../topics/valve.adoc[lines=8]\n" : "";
const crossReference = linked ? "\n<<must-stay,See the required instruction>>.\n" : "";
const root = crlf(`= Valve manual\n\nRetain this root paragraph.\n\n${include}\n${linked ? "" : `\n${include}\n`}${excerpt}${crossReference}`);
const first = "Remove *this instruction*. +\nThe second line goes with it.  \r\n  \r\n";
const final = crlf("Remove the final draft line.  \n");
const next = "Keep the next visible step.";
const owner = crlf("// tag::published[]\n\n")
    + (sole ? final : crlf("Keep commissioning context.  \n\n" + (linked ? "[[must-stay]]\n" : ""))
        + first + crlf(`${next}  \n\n`) + final)
    + crlf("// end::published[]\n\nOwner-only note.  \n");
const firstRemoved = owner.replace(first, "");
const bothRemoved = firstRemoved.replace(final, "");
const pathFor = file => join(project, file);
const canvas = page => page.frameLocator(".preview > iframe");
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
    const visible = text => canvas(page).getByText(text, {exact: true});
    const doomed = visible(sole ? "Remove the final draft line." : "this instruction");
    const last = visible("Remove the final draft line.");
    const neighbors = visible(next);
    const saveIncluded = page.getByRole("button", {name: "Save included edits", exact: true});
    const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const assemble = async () => {
        await page.getByRole("button", {name: "Show included references", exact: true, pressed: true}).click();
        await doomed.nth(occurrence).waitFor();
        await sourceHidden();
    };
    const check = async expected => {
        await sourceHidden();
        assert.equal(await readFile(pathFor(ownerFile), "utf8"), expected);
        assert.equal(await readFile(pathFor(rootFile), "utf8"), root);
    };
    const saveOwner = async expected => {
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
            saveIncluded.click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        assert.equal(response.request().postDataJSON().document, ownerFile);
        await page.getByRole("status").getByText("Included edits saved.", {exact: true}).waitFor();
        await check(expected);
    };
    const publish = async () => {
        if (!pdfChecks) return skipped();
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        const pdf = await response.body();
        const printed = extractPdfText(pdf);
        assert.match(printed, /Retain this root paragraph\./);
        assert.doesNotMatch(printed, /Owner-only note/);
        if (linked) {
            assert.match(printed, /Remove this instruction/);
            assert.match(printed, /See the required instruction/);
            if (process.env.PDF_GEOMETRY_PYTHON) {
                execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
assert "must-stay" in pdf.named_destinations
assert any(annot.get_object().get("/Dest") == "must-stay" for page in pdf.pages for annot in page.get("/Annots", []))`], {input: pdf});
            }
        } else {
            assert.doesNotMatch(printed, /Remove this instruction|The second line goes with it|Remove the final draft line/);
            if (!sole) assert.equal(printed.split(next).length - 1, 2);
        }
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    };
    const clickTrash = async target => {
        // Bring the repeated paragraph and its action fully into the viewport
        // before measuring. Playwright otherwise scrolls during hover.
        await target.evaluate(element => element.scrollIntoView({block: "center", behavior: "instant"}));
        const pre = await target.boundingBox();
        await target.hover();
        const trash = canvas(page).getByRole("button", {name: "Delete paragraph", exact: true});
        await trash.hover({timeout: 4000});
        assert.deepEqual(await target.boundingBox(), pre);
        await trash.click();
    };
    const focused = wrapper => wrapper.evaluate(element => element.ownerDocument.activeElement === element.closest("p"));

    await page.goto(url.href);
    await assemble();
    await clickTrash(doomed.nth(occurrence));
    if (guarded || linked) {
        const reason = guarded ? /includes by line numbers/ : /link.*must-stay|point to this paragraph/i;
        await page.getByRole("status").getByText(reason).waitFor();
        assert.equal(await doomed.count(), occurrence + 1);
        assert.equal(await saveIncluded.count(), 0);
        await check(owner);
        if (linked) await publish();
        console.log(`Source-hidden deletion preserved the included paragraph with ${guarded ? "a numeric excerpt" : "an incoming master link"}.`);
    } else {
        await doomed.first().waitFor({state: "hidden"});
        if (!sole) assert.equal(await focused(neighbors.nth(1)), true);
        await page.keyboard.press("ControlOrMeta+z");
        await doomed.nth(1).waitFor();
        await saveIncluded.waitFor({state: "hidden"});
        assert.equal(await focused(doomed.nth(1)), true);
        await page.keyboard.press("ControlOrMeta+Shift+z");
        await doomed.first().waitFor({state: "hidden"});
        if (!sole) {
            await saveOwner(firstRemoved);
            await last.nth(1).click();
            await page.keyboard.press("Alt+Shift+Enter");
            await last.first().waitFor({state: "hidden"});
            assert.equal(await focused(neighbors.nth(1)), true);
        }
        await saveOwner(bothRemoved);
        await publish();
        await page.reload();
        await page.getByRole("button", {name: "Show included references", exact: true, pressed: true}).click();
        if (!sole) await neighbors.nth(1).waitFor();
        assert.equal(await doomed.count(), 0);
        assert.equal(await last.count(), 0);
        await check(bothRemoved);
        passed(`Source-hidden deletion preserved ${sole ? "the sole paragraph’s undo path" : "both neighbors and exact tagged source"}, and the pinned PDF reflects the removal.`);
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
