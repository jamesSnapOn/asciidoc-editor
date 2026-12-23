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
const project = await mkdtemp(join(tmpdir(), "asciidoc-included-block-"));
const rootFile = "chapters/manual.adoc";
const ownerFile = "topics/valve.adoc";
const crlf = text => text.replaceAll("\n", "\r\n");
const include = "include::../topics/valve.adoc[tag=published]";
const guarded = process.argv.includes("--excerpt");
const excerpt = guarded ? "\ninclude::../topics/valve.adoc[lines=8]\n" : "";
const root = crlf(`= Valve manual\n\nRetain this root paragraph.\n\n${include}\n\n${include}\n${excerpt}`);
const owner = crlf([
    "// tag::published[]", "", "Check the *isolation switch*. +", "Keep this part of the same paragraph.  ", "  ",
    "Read the exact gauge value.  ", "", "Keep this later instruction.", "// end::published[]", "", "Owner-only note.  ", "",
].join("\n")).replace("Check the *isolation switch*. +\r\n", "Check the *isolation switch*. +\n");
const paragraph = "Use the insulated tool.";
const firstBullet = "Record the indicated pressure.";
const secondBullet = "Retest the relief valve.";
const inserted = owner.replace("Keep this part of the same paragraph.  \r\n  \r\n",
    `Keep this part of the same paragraph.  \r\n  \r\n${paragraph}\r\n\r\n`);
const withList = inserted.replace("Read the exact gauge value.  \r\n\r\n", `Read the exact gauge value.  \r\n\r\n* ${firstBullet}\r\n* ${secondBullet}\r\n\r\n`);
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
    const form = page.getByRole("form", {name: "Insert block", exact: true});
    const body = form.getByLabel("Text", {exact: true});
    const visibleParagraph = text => canvas(page).getByText(text, {exact: true});
    const saveIncluded = page.getByRole("button", {name: "Save included edits", exact: true});
    const saveRoot = page.getByRole("button", {name: "Save to project", exact: true});
    const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const assemble = async () => {
        await page.getByRole("button", {name: "Show included references", exact: true, pressed: true}).click();
        await canvas(page).getByText("isolation switch", {exact: true}).nth(1).waitFor();
        await sourceHidden();
    };
    const openAfter = async selection => {
        await selection.click();
        const dimensions = () => selection.evaluate(element => {
            const box = element.closest(".paragraph").getBoundingClientRect();
            return [box.width, box.height];
        });
        const before = await dimensions();
        await chooseCommand(page, "insert", "Insert block…");
        await form.waitFor({timeout: 4000});
        assert.equal(await form.locator(".authoring-position").textContent(), `After this paragraph in ${ownerFile}`);
        assert.deepEqual(await dimensions(), before);
        await sourceHidden();
    };
    const submit = () => form.getByRole("button", {name: "Insert", exact: true}).click();
    const check = async expected => {
        await sourceHidden();
        if (await saveRoot.count()) assert.equal(await saveRoot.isDisabled(), true);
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
        const printed = extractPdfText(await response.body());
        for (const phrase of [paragraph, firstBullet, secondBullet, "Keep this later instruction."]) {
            assert.equal(printed.split(phrase).length - 1, 2, phrase);
        }
        assert.doesNotMatch(printed, /Owner-only note/);
        assert(printed.indexOf("Keep this part of the same paragraph.") < printed.indexOf(paragraph));
        assert(printed.indexOf(paragraph) < printed.indexOf("Read the exact gauge value."));
        assert(printed.indexOf("Read the exact gauge value.") < printed.indexOf(firstBullet));
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    };

    await page.goto(url.href);
    await assemble();
    const marked = canvas(page).getByText("isolation switch", {exact: true}).nth(1);
    await openAfter(marked);
    await body.fill("Do not keep this draft.");
    await body.press("Escape");
    await form.waitFor({state: "hidden"});
    await check(owner);
    await openAfter(marked);
    await body.fill(paragraph);
    await submit();
    if (guarded) {
        await form.getByRole("alert").getByText(/includes by line numbers/).waitFor();
        assert.equal(await saveIncluded.count(), 0);
        assert.equal(await visibleParagraph(paragraph).count(), 0);
        await body.press("Escape");
        await check(owner);
        console.log("Source-hidden insertion protects the same topic’s numeric include excerpt.");
    } else {
        await visibleParagraph(paragraph).nth(1).waitFor();
        await page.keyboard.press("ControlOrMeta+z");
        await visibleParagraph(paragraph).first().waitFor({state: "hidden"});
        await saveIncluded.waitFor({state: "hidden"});
        await page.keyboard.press("ControlOrMeta+Shift+z");
        await visibleParagraph(paragraph).nth(1).waitFor();
        await saveOwner(inserted);
        await openAfter(visibleParagraph("Read the exact gauge value.").first());
        await form.getByLabel("Block type", {exact: true}).selectOption({label: "Bulleted list"});
        await form.getByLabel("Items, one per line", {exact: true}).fill(`${firstBullet}\n${secondBullet}`);
        await submit();
        await visibleParagraph(secondBullet).nth(1).waitFor();
        await saveOwner(withList);
        await publish();
        await page.reload();
        await assemble();
        const newParagraph = visibleParagraph(paragraph).nth(1);
        assert.equal(await newParagraph.evaluate(element => element.isContentEditable), true);
        assert.equal(await visibleParagraph(secondBullet).nth(1).evaluate(element => element.isContentEditable), true);
        await newParagraph.click();
        await page.keyboard.press("End");
        await page.keyboard.insertText(" Before closing.");
        await visibleParagraph(`${paragraph} Before closing.`).nth(1).waitFor();
        await page.keyboard.press("ControlOrMeta+z");
        await newParagraph.waitFor();
        await saveIncluded.waitFor({state: "hidden"});
        await check(withList);
        passed("Source-hidden paragraph and list insertion kept their included owner, neighboring bytes, history, and published order.");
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
