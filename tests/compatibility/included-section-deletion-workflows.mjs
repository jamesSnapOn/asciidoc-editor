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
const project = await mkdtemp(join(tmpdir(), "asciidoc-delete-included-section-"));
const rootFile = "chapters/manual.adoc";
const ownerFile = "topics/valve.adoc";
const otherFile = "topics/notes.adoc";
const directoryFile = "topics/directory.adoc";
const crlf = text => text.replaceAll("\n", "\r\n");
const mode = process.argv[2] ?? "default";
const repeated = mode === "--repeat" || mode === "--sole";
const copies = repeated ? 2 : 1;
const sole = mode === "--sole";
const guarded = ["--master-link", "--topic-link", "--excerpt", "--nested", "--generated", "--pending"].includes(mode);
const detailsId = mode === "--generated" ? "_draft_details" : "draft-details";
const include = `include::../topics/valve.adoc[${mode === "--excerpt" ? "tag=published" : ""}]`;
const extra = mode === "--topic-link" ? "\ninclude::../topics/notes.adoc[]\n"
    : mode === "--pending" ? "\ninclude::../topics/directory.adoc[]\n" : "";
const rootLink = mode === "--master-link" ? "Read <<draft-details,the essential reference>>.\n\n"
    : mode === "--generated" ? "Read <<_draft_details_2,the independent report>>.\n\n" : "";
const surviving = sole ? "Keep the standalone guide." : "Read <<inspection,the final inspection>>.";
const final = mode === "--generated" ? "\n== Draft details\n\nKeep the independent report.\n" : "";
const root = crlf(`= Valve manual\n:toc:\n\n${rootLink}${surviving}\n\n== Root lead-in\n\nKeep this front matter.\n\n${include}\n${repeated ? `\n${include}\n` : ""}${extra}\n== Root ending\n\nKeep these final instructions.\n${final}`);
const otherTopic = mode === "--topic-link" || mode === "--pending"
    ? crlf("[[notes]]\n== Notes\n\nRead xref:valve.adoc#draft-details[the essential reference].\n")
    : "A separate topic stays unchanged.\r\n";
const directoryTopic = "include::notes.adoc[]\r\n";
const before = mode === "--excerpt" ? crlf("// tag::published[]\n\n") : "";
const section = crlf("[[draft-calibration]]\n== Draft calibration\n\n")
    + "This calibration is obsolete.  \n\n"
    + (mode === "--nested" ? "include::notes.adoc[]\r\n\r\n" : "")
    + crlf(`[[${detailsId}]]\n=== Draft details\n\nThese details are obsolete. See <<draft-calibration,the draft>>.  \n  \n`);
const after = sole ? "" : "[#inspection]\n" + crlf("== Inspection\n\nRetain the inspection steps.  \n");
const end = mode === "--excerpt" ? crlf("// end::published[]\n") : "";
const previous = mode === "--last" ? after + "\r\n" : "";
const following = mode === "--last" ? "" : after;
const original = before + previous + section + following + end;
const remaining = before + previous + following + end;
const pathFor = filename => join(project, filename);
const canvas = page => page.frameLocator(".preview > iframe");
let server;
let browser;
let releaseNotes;
try {
    await mkdir(pathFor("chapters"));
    await mkdir(pathFor("topics"));
    await writeFile(pathFor(rootFile), root);
    await writeFile(pathFor(ownerFile), original);
    await writeFile(pathFor(otherFile), otherTopic);
    await writeFile(pathFor(directoryFile), directoryTopic);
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
    let notesStarted;
    if (mode === "--pending") {
        let started;
        notesStarted = new Promise(resolve => { started = resolve; });
        const delay = new Promise(resolve => { releaseNotes = resolve; });
        await page.route(url => url.pathname === "/api/project" && url.searchParams.get("include") === "notes.adoc", async route => {
            started();
            await delay;
            await route.continue();
        });
    }
    const heading = label => canvas(page).getByRole("heading", {name: label, exact: true});
    const selected = heading("Draft calibration").nth(copies - 1);
    const saveIncluded = page.getByRole("button", {name: "Save included edits", exact: true});
    const status = page.getByRole("status");
    const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const assemble = async () => {
        await page.getByRole("button", {name: "Show included references", exact: true, pressed: true}).click();
        await sourceHidden();
    };
    const focused = selector => page.waitForFunction(({selector, index}) => {
        const document = window.document.querySelector(".preview > iframe")?.contentDocument;
        return document && document.querySelectorAll(selector)[index] === document.activeElement;
    }, {selector, index: sole && selector === "#content" ? 0 : copies - 1}, {timeout: 5000});
    const files = async expected => {
        await sourceHidden();
        assert.equal(await readFile(pathFor(ownerFile), "utf8"), expected);
        assert.equal(await readFile(pathFor(rootFile), "utf8"), root);
        assert.equal(await readFile(pathFor(otherFile), "utf8"), otherTopic);
        assert.equal(await readFile(pathFor(directoryFile), "utf8"), directoryTopic);
    };
    const confirmDeletion = async (choice, command) => {
        const confirmation = page.waitForEvent("dialog", {timeout: 6000}).then(async dialog => {
            if (dialog.type() !== "confirm" || !dialog.message().match(/Draft calibration.*all its contents/)) {
                await dialog.dismiss();
                throw new Error(dialog.message());
            }
            await (choice ? dialog.accept() : dialog.dismiss());
        });
        await Promise.all([confirmation, command()]);
    };
    const rollover = async () => {
        await selected.scrollIntoViewIfNeeded();
        const bounds = () => selected.evaluate(element => {
            const rect = element.getBoundingClientRect();
            const view = element.ownerDocument.defaultView;
            return [rect.left + view.scrollX, rect.top + view.scrollY, rect.width, rect.height];
        });
        const before = await bounds();
        await selected.hover();
        const remove = canvas(page).getByRole("button", {name: "Delete section", exact: true});
        await remove.hover({timeout: 4000});
        assert.deepEqual(await bounds(), before);
        await remove.click();
    };
    const shortcut = async () => {
        await selected.click();
        await page.keyboard.press("Alt+Shift+Enter");
    };
    const toolbar = async () => {
        await selected.click();
        await page.getByRole("toolbar", {name: "This block", exact: true})
            .getByRole("button", {name: "Delete section", exact: true}).click();
    };
    const save = async () => {
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
            saveIncluded.click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        assert.equal(response.request().postDataJSON().document, ownerFile);
        await status.getByText("Included edits saved.", {exact: true}).waitFor();
        await files(remaining);
    };
    const pdf = async deleted => {
        if (!pdfChecks) return skipped();
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        const bytes = await response.body();
        const printed = extractPdfText(bytes);
        assert.match(printed, /Keep this front matter/);
        assert.match(printed, /Keep these final instructions/);
        if (!sole) assert.equal(printed.split("Retain the inspection steps.").length - 1, copies);
        if (deleted) assert.doesNotMatch(printed, /calibration is obsolete|details are obsolete|Draft calibration|Draft details/i);
        else assert.match(printed, /calibration is obsolete/);
        if (process.env.PDF_GEOMETRY_PYTHON) {
            execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
assert (sys.argv[3] in pdf.named_destinations) == (sys.argv[1] == 'retained')
if sys.argv[2] == '1':
    assert 'inspection' in pdf.named_destinations
    assert any(annotation.get_object().get('/Dest') == 'inspection' for page in pdf.pages for annotation in page.get('/Annots', []))
if sys.argv[3] == '_draft_details':
    assert '_draft_details_2' in pdf.named_destinations
    assert any(annotation.get_object().get('/Dest') == '_draft_details_2' for page in pdf.pages for annotation in page.get('/Annots', []))`, deleted ? "removed" : "retained", sole ? "0" : "1", detailsId], {input: bytes});
        }
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    };

    await page.goto(url.href);
    await assemble();
    await selected.waitFor();
    if (mode === "--pending") {
        await notesStarted;
        let uncheckedPrompt;
        const dismiss = async dialog => { uncheckedPrompt = dialog.message(); await dialog.dismiss(); };
        page.on("dialog", dismiss);
        await rollover();
        page.off("dialog", dismiss);
        assert.equal(uncheckedPrompt, undefined, "An unresolved topic can still contain an incoming reference");
        await status.getByText(/until all included files are available/).waitFor({timeout: 5000});
        assert.equal(await saveIncluded.count(), 0);
        await files(original);
        releaseNotes();
    }
    if (mode === "--topic-link" || mode === "--pending") {
        await canvas(page).getByRole("link", {name: "the essential reference", exact: true}).waitFor();
    }
    if (mode === "--nested") {
        await canvas(page).getByText("A separate topic stays unchanged.", {exact: true}).waitFor();
    }
    if (guarded) {
        await rollover();
        const reason = mode === "--excerpt" ? /included as an excerpt/ : mode === "--nested" ? /crosses content owned by another/
            : mode === "--generated" ? /renumber.*_draft_details_2/ : /link.*draft-details/;
        await status.getByText(reason).waitFor({timeout: 5000});
        assert.equal(await saveIncluded.count(), 0);
        await files(original);
        await pdf(false);
        passed(`Included Delete section protected ${mode.slice(2)} and left the published section intact.`);
    } else {
        await confirmDeletion(false, rollover);
        await selected.waitFor();
        await files(original);
        await confirmDeletion(true, mode === "--last" ? toolbar : repeated ? shortcut : rollover);
        await selected.waitFor({state: "hidden"});
        await focused(sole ? "#content" : 'h2[id="inspection"]');
        await page.keyboard.press("ControlOrMeta+z");
        await selected.waitFor();
        await focused('h2[id="draft-calibration"]');
        await saveIncluded.waitFor({state: "hidden"});
        await page.keyboard.press("ControlOrMeta+Shift+z");
        await selected.waitFor({state: "hidden"});
        await focused(sole ? "#content" : 'h2[id="inspection"]');
        await save();
        await pdf(true);
        await page.reload();
        await assemble();
        if (sole) await heading("Root ending").waitFor();
        else await heading("Inspection").nth(copies - 1).waitFor();
        assert.equal(await heading("Draft calibration").count(), 0);
        assert.equal(await heading("Draft details").count(), 0);
        await files(remaining);
        passed(`Source-hidden included section deletion kept exact owner bytes, confirmation, ${sole ? "empty-topic history" : "neighbor focus"}, and PDF output.`);
    }
} finally {
    releaseNotes?.();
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
