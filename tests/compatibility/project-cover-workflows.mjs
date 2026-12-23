import { projectService, editorDist, publisherArgs, canPublish } from "./project-service.mjs";
import { chooseCommand, guardProjectSource } from "./editor-workflow.mjs";
import { geometryChecks, pdfPython, skipped, passed } from "./pdf-text.mjs";
import assert from "node:assert/strict";
import {execFileSync, spawn} from "node:child_process";
import {once} from "node:events";
import {copyFile, mkdtemp, mkdir, readFile, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {pathToFileURL} from "node:url";

const {chromium} = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const root = await mkdtemp(join(tmpdir(), "asciidoc-project-covers-"));
const owner = "chapters/manual.adoc";
const asset = "Workshop Cover.PDF";
const pageArt = process.argv.includes("--page-art");
const original = [
    "= Workshop guide", ":imagesdir: missing images",
    ':front-cover-image: image:old.pdf[Front art, keep="a,b", page=\'1\', format=pdf]',
    "", "Keep this body.  ", "",
].join("\r\n");
const address = `{docdir}/../artwork/${asset}`;
const amended = original.replace("image:old.pdf[", `image:${address}[`).replace("page='1'", "page='2'")
    .replace("\r\n\r\n", `\r\n:back-cover-image: image:${address}[page=3]\r\n\r\n`);
let server;
let browser;
try {
    await mkdir(join(root, "chapters"));
    await mkdir(join(root, "artwork"));
    await writeFile(join(root, owner), original);
    await copyFile(new URL("../fixtures/artwork-placement/cover-pages.pdf", import.meta.url), join(root, "artwork", asset));
    await copyFile(new URL("../fixtures/artwork-placement/equipment-logo.png", import.meta.url),
        join(root, "artwork", "Workshop Logo.png"));
    await writeFile(join(root, "artwork", "Instructions.adoc"), "= These are not artwork\n");
    const config = [
        "--project-root", root, "--document", owner, "--edit-project-files",
        "--dist", editorDist, "--port", "0",
        ...publisherArgs,
    ];
    if (process.env.PDF_THEME_FILE) config.push("--theme", process.env.PDF_THEME_FILE);
    server = spawn(projectService, config);
    const url = await serverUrl(server);
    browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
    const page = await browser.newPage({viewport: {width: 1330, height: 900}});
    await guardProjectSource(page.context());
    page.setDefaultTimeout(7500);
    await page.route(/^https?:\/\//, route =>
        new URL(route.request().url()).origin === url.origin ? route.continue() : route.abort());
    await page.goto(url.href);
    const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
    const chooser = form.getByRole("group", {name: "Project file chooser", exact: true});
    const frontBrowse = form.getByRole("button", {name: "Choose front cover from project…", exact: true});
    const backBrowse = form.getByRole("button", {name: "Choose back cover from project…", exact: true});
    const first = form.getByLabel("Front cover PDF page", {exact: true});
    const last = form.getByLabel("Back cover PDF page", {exact: true});
    const open = async () => {
        await chooseCommand(page, "document", "PDF publishing layout…");
        await form.waitFor();
        await sourceHidden();
    };
    const pick = async browse => {
        await browse.click();
        await chooser.getByRole("button", {name: "Open artwork", exact: true}).click();
        await chooser.getByRole("button", {name: `Choose ${asset}`, exact: true}).waitFor();
        assert.equal(await chooser.getByRole("button", {name: "Choose Instructions.adoc", exact: true}).count(), 0);
        const search = chooser.getByRole("searchbox", {name: "Filter files in this folder", exact: true});
        await search.fill(asset.toUpperCase());
        await search.press("Enter");
        await chooser.waitFor({state: "hidden"});
    };
    await page.frameLocator(".preview > iframe").getByRole("heading", {name: "Workshop guide", exact: true}).waitFor();
    await open();
    await frontBrowse.click();
    await chooser.getByRole("searchbox").press("Escape");
    assert(await frontBrowse.evaluate(button => button === button.ownerDocument.activeElement));
    assert.equal(await form.getByLabel("Front cover file", {exact: true}).inputValue(), "old.pdf");
    await page.keyboard.press("Escape");
    await form.waitFor({state: "hidden"});

    await open();
    await pick(frontBrowse);
    assert.equal(await first.inputValue(), "1");
    await first.fill("2");
    await form.getByLabel("Back cover", {exact: true}).selectOption({label: "Image or PDF"});
    await pick(backBrowse);
    await last.fill("3");
    assert.equal(await readFile(join(root, owner), "utf8"), original);
    await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
    await form.waitFor({state: "hidden"});
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    await open();
    assert.equal(await first.inputValue(), "1");
    assert.equal(await form.getByLabel("Back cover", {exact: true}).inputValue(), "template");
    await page.keyboard.press("Escape");
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    const [saved] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
        page.getByRole("button", {name: "Save to project", exact: true}).click(),
    ]);
    assert.equal(saved.status(), 200, saved.ok() ? "" : await saved.text());
    assert.equal(await readFile(join(root, owner), "utf8"), amended);
    await page.reload();
    await open();
    assert.equal(await first.inputValue(), "2");
    assert.equal(await last.inputValue(), "3");
    await page.keyboard.press("Escape");
    await form.waitFor({state: "hidden"});
    if (geometryChecks) {
        const [published] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
                && response.request().method() === "POST", {timeout: 60000}),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(published.status(), 200, published.ok() ? "" : await published.text());
        const proof = execFileSync(pdfPython, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
assert any("Keep this body." in page.extract_text() for page in pdf.pages[1:-1])
print(json.dumps([[page.extract_text().strip(), float(page.mediabox.width), float(page.mediabox.height)] for page in (pdf.pages[0], pdf.pages[-1])]))
`], {input: await published.body(), encoding: "utf8"});
        assert.deepEqual(JSON.parse(proof), [["FRONT LAYOUT TWO", 580, 360], ["BACK LAYOUT THREE", 460, 315]]);
        await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    } else skipped("PDF geometry checks");
    await sourceHidden();
    console.log("The Source-hidden cover forms chose project PDF pages without typing paths, kept independent page choices and unrelated options.");
    if (pageArt) {
        await open();
        await form.getByLabel("Title page", {exact: true}).selectOption({label: "Add title page"});
        await form.getByText("Page artwork", {exact: true}).click();
        for (const name of ["title page logo", "title page background", "page background",
            "right-hand page background", "left-hand page background", "page foreground"]) {
            assert(await form.getByRole("button", {name: `Choose ${name} from project…`, exact: true}).isVisible());
        }
        await form.getByRole("button", {name: "Choose title page logo from project…", exact: true}).click();
        await chooser.getByRole("button", {name: "Open artwork", exact: true}).click();
        await chooser.getByRole("button", {name: "Choose Workshop Logo.png", exact: true}).waitFor();
        assert.equal(await chooser.getByRole("button", {name: `Choose ${asset}`, exact: true}).count(), 0);
        await chooser.getByRole("button", {name: "Choose Workshop Logo.png", exact: true}).click();
        await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
        await form.waitFor({state: "hidden"});
        if (canPublish) {
            const [logo] = await Promise.all([
                page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
                    && response.request().method() === "POST", {timeout: 60000}),
                page.getByRole("button", {name: "PDF preview", exact: true}).click(),
            ]);
            assert.equal(logo.status(), 200, logo.ok() ? "" : await logo.text());
            const logoSource = logo.request().postDataJSON().source;
            assert.match(logoSource, /:title-logo-image: \.\.\/artwork\/Workshop Logo\.png\r\n/);
            assert.match(logoSource, /:title-page:\r\n/);
            assert(logoSource.includes(amended.split("\r\n\r\n")[1]));
            if (pdfPython) execFileSync(pdfPython, ["-c", `
import io, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
assert "Workshop guide" in pdf.pages[1].extract_text()
assert any(image.image.size == (8, 6) for image in pdf.pages[1].images)
assert "Keep this body." in pdf.pages[2].extract_text()
`], {input: await logo.body()});
            else skipped("PDF geometry checks");
        } else skipped("PDF geometry checks");
        await sourceHidden();
        passed("The title-page artwork picker retained the cover choices and printed the linked project logo.");
    }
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
