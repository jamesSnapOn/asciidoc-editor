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
const project = await mkdtemp(join(tmpdir(), "asciidoc-callout-owner-"));
const rootFile = "chapters/manual.adoc";
const ownerFile = "topics/valve.adoc";
const crlf = text => text.replaceAll("\n", "\r\n");
const include = "include::../topics/valve.adoc[tag=published]";
const guarded = process.argv.includes("--excerpt");
const excerpt = guarded ? "\ninclude::../topics/valve.adoc[lines=10]\n" : "";
const root = crlf(`= Valve manual\n\nRoot text.\n\n${include}\n\n${include}\n${excerpt}`);
const owner = crlf([
    "// tag::published[]", "[source,text,role=field]", "----", "release handle <1>",
    "read gauge  ", "lock cabinet", "----", "<1> Release the lock.", "",
    "Retain this included paragraph.  ", "// end::published[]", "", "Owner-only note.  ", "",
].join("\n")).replace("read gauge  \r\n", "read gauge  \n");
const added = owner.replace("read gauge  \n", "read gauge   <2>\n")
    .replace("<1> Release the lock.\r\n", "<1> Release the lock.\r\n<2> Record the pressure.\r\n");
const edited = added.replace("Release the lock.", "Release the interlock.");
const relocated = edited.replace("read gauge   <2>", "read gauge  ").replace("lock cabinet", "lock cabinet <2>");
const reordered = relocated.replace("release handle <1>", "release handle <2>").replace("lock cabinet <2>", "lock cabinet <1>")
    .replace("<1> Release the interlock.\r\n<2> Record the pressure.", "<1> Record the pressure.\r\n<2> Release the interlock.");
const removed = reordered.replace("release handle <2>", "release handle").replace("<2> Release the interlock.\r\n", "");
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
    const copies = canvas(page).locator(".listingblock pre");
    const explanations = text => canvas(page).locator(".colist").getByText(text, {exact: true});
    const form = page.getByRole("form", {name: "Code callouts", exact: true});
    const picker = form.getByLabel("Callout", {exact: true});
    const text = form.getByLabel("Explanation", {exact: true});
    const action = label => form.getByRole("button", {name: label, exact: true}).click();
    const saveIncluded = page.getByRole("button", {name: "Save included edits", exact: true});
    const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const assemble = async () => {
        await page.getByRole("button", {name: "Show included references", exact: true, pressed: true}).click();
        await copies.nth(1).waitFor();
        await sourceHidden();
    };
    const openAt = async (label, line, index = 1) => {
        const pre = copies.nth(index);
        const position = await pre.evaluate((block, label) => {
            const document = block.ownerDocument;
            const iter = document.createTreeWalker(block, NodeFilter.SHOW_TEXT);
            while (iter.nextNode()) {
                const node = iter.currentNode;
                const start = node.data.indexOf(label);
                if (start < 0) continue;
                const range = document.createRange();
                range.setStart(node, start + 1);
                range.setEnd(node, start + 2);
                const box = range.getBoundingClientRect();
                const blockBox = block.getBoundingClientRect();
                return {x: box.left + box.width / 2 - blockBox.left, y: box.top + box.height / 2 - blockBox.top};
            }
        }, label);
        assert(position, `The selected code line is displayed: ${label}`);
        await pre.click({position});
        await page.getByRole("button", {name: "Callouts", exact: true}).click({timeout: 4000});
        await form.waitFor();
        assert.equal(await picker.locator('option[value=""]').textContent(), `New callout on code line ${line}`);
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
    const publish = async ({first, second}) => {
        if (!pdfChecks) return skipped();
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        const printed = extractPdfText(await response.body());
        assert.equal(printed.split(first).length - 1, 2);
        if (second) assert.equal(printed.split(second).length - 1, 2);
        assert.equal(printed.split("Retain this included paragraph.").length - 1, 2);
        assert.doesNotMatch(printed, /Owner-only note|<[1-2]>/);
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    };

    await page.goto(url.href);
    await assemble();
    await openAt("read gauge", 2);
    await text.fill("Discard this explanation.");
    await text.press("Escape");
    await form.waitFor({state: "hidden"});
    assert.equal(await saveIncluded.count(), 0);
    await check(owner);
    if (guarded) {
        await openAt("read gauge", 2);
        await text.fill("Record the pressure.");
        await action("Add callout");
        const reason = form.getByRole("alert").getByText(/includes by line numbers/);
        await reason.waitFor();
        assert.equal(await saveIncluded.count(), 0);
        assert.equal(await explanations("Record the pressure.").count(), 0);
        await text.press("Escape");
        await check(owner);
        console.log("Source-hidden callout creation preserved a dependent numeric excerpt and all original file bytes.");
    } else {
        await openAt("read gauge", 2);
        await text.fill("Record the pressure.");
        await action("Add callout");
        await explanations("Record the pressure.").nth(1).waitFor();
        await saveOwner(added);

        await openAt("release handle", 1, 0);
        await picker.selectOption("1");
        assert.equal(await text.inputValue(), "Release the lock.");
        await text.fill("Release the interlock.");
        await action("Save explanation");
        await explanations("Release the interlock.").nth(1).waitFor();
        await saveOwner(edited);

        await openAt("lock cabinet", 3);
        await picker.selectOption("2");
        await action("Move marker to this line");
        await form.waitFor({state: "hidden"});
        await saveOwner(relocated);
        await openAt("lock cabinet", 3);
        await picker.selectOption("2");
        await action("Move earlier");
        await form.waitFor({state: "hidden"});
        await saveOwner(reordered);
        await publish({first: "Record the pressure.", second: "Release the interlock."});

        await openAt("release handle", 1);
        await picker.selectOption("2");
        await action("Remove callout");
        await form.waitFor({state: "hidden"});
        await explanations("Release the interlock.").first().waitFor({state: "hidden"});
        await page.keyboard.press("ControlOrMeta+z");
        await explanations("Release the interlock.").nth(1).waitFor();
        await saveIncluded.waitFor({state: "hidden"});
        await page.keyboard.press("ControlOrMeta+Shift+z");
        await explanations("Release the interlock.").nth(1).waitFor({state: "hidden"});
        await saveOwner(removed);
        await page.reload();
        await assemble();
        await openAt("lock cabinet", 3, 0);
        await picker.selectOption("1");
        assert.equal(await text.inputValue(), "Record the pressure.");
        assert.equal(await picker.locator("option").count(), 2);
        await text.press("Escape");
        await check(removed);
        await publish({first: "Record the pressure."});
        passed("Source-hidden callout creation, editing, relocation, reordering, deletion, history and PDF passed in both included copies.");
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
