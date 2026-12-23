// Use a disposable project so testing either renderer never rebuilds a manual.
import { projectService, editorDist } from "./project-service.mjs";
import {guardProjectSource} from "./editor-workflow.mjs";
import {canReadPdfText, extractPdfText} from "./pdf-text.mjs";
import {skipSuite} from "./tools.mjs";
import {existsSync} from "node:fs";
import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {once} from "node:events";
import {mkdtemp, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {pathToFileURL} from "node:url";
const {chromium} = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const root = await mkdtemp(join(tmpdir(),"editor-typst-"));
const suffix = process.platform === "win32" ? ".exe" : "";
const adapter = resolve(process.env.TYPST_ADAPTER ?? "publishers/typst/target/release/asciidoc-typst" + suffix);
// Optional: build the adapter with cargo build --release in publishers/typst.
if (!existsSync(adapter) || !canReadPdfText) {
    await rm(root, {recursive: true, force: true});
    skipSuite(import.meta.filename, "the Typst adapter (set TYPST_ADAPTER or build publishers/typst) and Poppler's pdftotext");
}
let browser, server;
try {
    await writeFile(join(root,"manual.adoc"),"= Workshop\n\nStart here.\n\ninclude::topic.adoc[]\n");
    await writeFile(join(root,"topic.adoc"),"== Setup\n\nIncluded steps.\n");
    server = spawn(projectService,["--project-root",root,"--document","manual.adoc","--port","0",
        "--dist",editorDist,"--typst-adapter",adapter],
        {stdio:["ignore","pipe","inherit"]});
    const [chunk] = await Promise.race([once(server.stdout,"data"),
        once(server,"exit").then(()=>{throw Error("Project service exited before startup");})]);
    const url = new URL(chunk.toString().match(/http:\/\/127\.0\.0\.1:\d+\//)[0]);
    browser = await chromium.launch({channel:process.env.BROWSER_CHANNEL ?? "chrome"});
    const page = await browser.newPage({viewport:{width:1440,height:900}});
    await guardProjectSource(page.context());
    page.setDefaultTimeout(15000);
    await page.goto(url.href);
    const button = name => page.getByRole("button",{name,exact:true});
    const canvas = page.frameLocator(".preview > iframe");
    await canvas.getByText("Start here.",{exact:true}).first().click();
    await page.keyboard.press("Home");
    await page.keyboard.insertText("Unsaved update. ");
    await canvas.getByText(/Unsaved update/).first().waitFor();
    async function proof(endpoint, action) {
        const [response] = await Promise.all([
            page.waitForResponse(r=>new URL(r.url()).pathname === "/api/"+endpoint+"-preview"),
            action(),
        ]);
        assert.equal(response.status(),200);
        const text = extractPdfText(await response.body());
        assert.match(text,/Unsaved update/);
        assert.match(text,/Included steps/);
        await page.getByRole("link",{name:"Open PDF",exact:true}).waitFor();
        assert.equal(await page.locator("textarea.source").isVisible(),false);
    }
    await proof("typst",()=>button("Typst draft").click());
    const renderer=page.getByRole("combobox",{name:"PDF renderer"});
    assert.equal(await renderer.inputValue(),"typst");
    await page.getByText("Draft only. Check pagination in Asciidoctor PDF.",{exact:true}).waitFor();
    await proof("pdf",()=>renderer.selectOption("asciidoctor"));
    await button("Back to editor").click();
    await proof("pdf",()=>button("PDF preview").click());
    await proof("typst",()=>renderer.selectOption("typst"));
    await button("Back to editor").click();
    await canvas.getByText(/Unsaved update/).first().waitFor();
    console.log("Both renderers preserved the unsaved draft and included text with Source hidden.");
} finally {
    await browser?.close();
    if (server?.exitCode === null && server.kill()) await once(server,"exit");
    await rm(root,{recursive:true,force:true});
}
