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
const project = await mkdtemp(join(tmpdir(), "asciidoc-move-included-paragraph-"));
const rootFile = "chapters/manual.adoc";
const ownerFile = "topics/valve.adoc";
const crlf = text => text.replaceAll("\n", "\r\n");
const include = "include::../topics/valve.adoc[tag=published]";
const guarded = process.argv.includes("--excerpt");
const filtered = process.argv.includes("--filtered");
const other = guarded ? "include::../topics/valve.adoc[lines=6]\n\n"
    : filtered ? "include::../topics/valve.adoc[tag=first]\n\n" : "";
const root = crlf(`= Valve manual\n\nRetain this lead paragraph.\n\n${include}\n\n${include}\n\n${other}Retain this closing paragraph.\n`);
const first = "Measure the *pressure*. +\nRecord the exact reading.  ";
const second = "Refit the cover.  ";
const gap = "\r\n  \r\n";
const firstTag = filtered ? crlf("// tag::first[]\n\n") : "";
const firstEnd = filtered ? crlf("\n\n// end::first[]\n") : "";
const owner = crlf("// tag::published[]\n\nKeep commissioning context.  \n\n")
    + firstTag + first + firstEnd + gap + second + "\n" + crlf("// end::published[]\n\nOwner-only note.  \n");
const swapped = owner.replace(`${first}${gap}${second}`, `${second}${gap}${first}`);
const pathFor = filename => join(project, filename);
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
    const pressure = canvas(page).getByText("pressure", {exact: true}).nth(1);
    const saveIncluded = page.getByRole("button", {name: "Save included edits", exact: true});
    const toolbar = page.getByRole("toolbar", {name: "This block", exact: true});
    const organizer = toolbar.getByText("Organize block", {exact: true});
    const move = direction => toolbar.getByRole("button", {name: `Move block ${direction}`, exact: true});
    const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const assemble = async () => {
        await page.getByRole("button", {name: "Show included references", exact: true, pressed: true}).click();
        await pressure.waitFor();
        if (filtered) await canvas(page).getByText("pressure", {exact: true}).nth(2).waitFor();
        await sourceHidden();
    };
    const movedParagraphs = () => canvas(page).locator(`p[data-included-text=${JSON.stringify(ownerFile)}]`).allTextContents();
    const order = async labels => {
        assert.deepEqual((await movedParagraphs()).filter(text => /Measure the pressure|Refit the cover/.test(text))
            .map(text => text.startsWith("Measure") ? "Measure" : "Refit"), labels);
    };
    const focus = async () => assert.equal(await pressure.evaluate(element => {
        const paragraph = element.closest("p");
        return paragraph.ownerDocument.activeElement === paragraph;
    }), true);
    const command = async direction => {
        if (!(await move(direction).isVisible())) await organizer.click({timeout: 4000});
        await move(direction).click();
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
    const publish = async refitFirst => {
        if (!pdfChecks) return skipped();
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(response.status(), 200, response.ok() ? "" : await response.text());
        const printed = extractPdfText(await response.body());
        const expected = refitFirst ? ["Refit the cover.", "Measure the pressure."] : ["Measure the pressure.", "Refit the cover."];
        assert.deepEqual([...printed.matchAll(/Measure the pressure\.|Refit the cover\./g)].map(match => match[0]), [...expected, ...expected]);
        assert.equal(printed.split("Record the exact reading.").length - 1, 2);
        assert.match(printed, /Retain this lead paragraph\./);
        assert.match(printed, /Retain this closing paragraph\./);
        assert.doesNotMatch(printed, /Owner-only note/);
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    };

    await page.goto(url.href);
    await assemble();
    await pressure.click();
    await command("down");
    if (guarded || filtered) {
        const reason = guarded ? /includes by line numbers/ : /shares an adjacent paragraph in every occurrence/;
        await page.getByRole("status").getByText(reason).waitFor();
        assert.equal(await saveIncluded.count(), 0);
        await check(owner);
        console.log(`Included paragraph moving preserved ${guarded ? "a dependent numeric excerpt" : "a filtered occurrence without its sibling"}.`);
    } else {
        await saveIncluded.waitFor();
        await order(["Refit", "Measure", "Refit", "Measure"]);
        await focus();
        await page.keyboard.press("ControlOrMeta+z");
        await saveIncluded.waitFor({state: "hidden"});
        await order(["Measure", "Refit", "Measure", "Refit"]);
        await focus();
        await page.keyboard.press("ControlOrMeta+Shift+z");
        await saveIncluded.waitFor();
        await focus();
        await saveOwner(swapped);
        await publish(true);
        await page.reload();
        await assemble();
        await order(["Refit", "Measure", "Refit", "Measure"]);
        await pressure.click();
        await command("down");
        await page.getByRole("status").getByText(/adjacent paragraph in the same included file/).waitFor();
        await check(swapped);
        await pressure.click();
        await command("up");
        await saveIncluded.waitFor();
        await focus();
        await order(["Measure", "Refit", "Measure", "Refit"]);
        await saveOwner(owner);
        await publish(false);
        passed("Source-hidden paragraph moves kept the selection in the same repeated occurrence, exact owner source and published order.");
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
