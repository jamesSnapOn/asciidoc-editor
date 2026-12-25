// Edit a project document in WKWebView, the web view inside the Mac app.
// The other suites drive Chrome, which delivers events that WebKit doesn't.
// Needs macOS and the Swift compiler from Apple's Command Line Tools.
//
//   node tests/compatibility/mac-webview-workflows.mjs
import assert from "node:assert/strict";
import {execFile, spawn, spawnSync} from "node:child_process";
import {once} from "node:events";
import {mkdtemp, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {createInterface} from "node:readline";
import {fileURLToPath} from "node:url";
import {promisify} from "node:util";
import {editorDist, projectService} from "./project-service.mjs";
import {skipSuite} from "./tools.mjs";

// /usr/bin/swiftc exists on every Mac, and offers to install the tools when
// they're missing. Ask xcode-select first, which only reports.
if (process.platform !== "darwin"
    || spawnSync("xcode-select", ["-p"], {stdio: "ignore"}).status !== 0
    || spawnSync("xcrun", ["--find", "swiftc"], {stdio: "ignore"}).status !== 0)
    skipSuite(import.meta.url, "macOS and swiftc from Apple's Command Line Tools (xcode-select --install)");

// Runs inside the editor's page. The events are the ones a click sends.
async function editDocument() {
    const wait = async (what, check) => {
        for (let tries = 0; tries < 100; tries++) {
            const value = check();
            if (value) return value;
            await new Promise(done => setTimeout(done, 50));
        }
        throw new Error("Timed out: " + what);
    };
    const canvas = document.querySelector(".asciidoc-editor .preview iframe").contentDocument;
    const buttons = selector => [...document.querySelectorAll(selector)];
    const labelled = label => buttons(".selection-dock button").find(b => b.textContent.trim() === label);
    const mouse = (target, type) => target.dispatchEvent(new MouseEvent(type, {bubbles: true, cancelable: true, detail: 1}));
    const click = target => {
        for (const type of ["mouseover", "mousedown", "mouseup"]) mouse(target, type);
        target.closest("[contenteditable], [tabindex]").focus();
        mouse(target, "click");
    };

    const text = [...canvas.querySelectorAll("p")].find(p => p.textContent === "Read the gauge.");
    click(text);
    await wait("Properties shows a paragraph", () => labelled("Paragraph properties"));
    const caret = canvas.getSelection();
    caret.selectAllChildren(text);
    caret.collapseToEnd();
    canvas.execCommand("insertText", false, " Log it.");
    await wait("typing marks the document as changed",
        () => document.querySelector(".workspace-bar").dataset.tabModified === "true");

    click(canvas.querySelector("td"));
    await wait("the pencil appears beside a table", () => {
        const tools = canvas.getElementById("ade-preview-tools");
        return !tools.hidden && tools.querySelector("[aria-label='Edit table']");
    });
    await wait("table commands", () => labelled("Delete table"));
    const add = await wait("row commands", () => labelled("Insert row after"));
    const rows = canvas.querySelectorAll("tr").length;
    mouse(add, "mousedown");
    add.click();
    await wait("a new table row", () => canvas.querySelectorAll("tr").length === rows + 1);

    const entry = await wait("the paragraph in Outline",
        () => document.querySelector(".section-tree [aria-label='Paragraph: Read the gauge. Log it.']"));
    entry.click();
    await wait("Outline opens the paragraph's properties", () => labelled("Paragraph properties"));
    if (!canvas.activeElement.textContent.startsWith("Read the gauge.")) throw new Error("The paragraph isn't active.");

    // Drag both borders of the side panel. The document's frame must not keep
    // the pointer when it crosses the page.
    const box = selector => document.querySelector(selector).getBoundingClientRect();
    const drag = async (handle, x, y) => {
        const {left, top, width, height} = box(handle);
        const from = [left + width / 2, top + height / 2];
        await webkit.messageHandlers.drag.postMessage([...from, from[0] + x, from[1] + y]);
    };
    const wide = box(".selection-dock").width + 150;
    await drag(".dock-width-resizer", -150, 0);
    await wait("a wider side panel", () => Math.abs(box(".selection-dock").width - wide) < 3);
    const tall = box(".dock-outline").height + 90;
    await drag(".dock-split-resizer", 0, 90);
    await wait("a taller outline", () => Math.abs(box(".dock-outline").height - tall) < 3);

    // Raw HTML in a document must not run, or it could change project files.
    await new Promise(done => setTimeout(done, 500));
    return JSON.stringify({injected: window.injected ?? null, hosts: canvas.querySelectorAll("[onerror]").length});
}

const root = await mkdtemp(join(tmpdir(), "asciidoc-mac-webview-"));
let server;
try {
    await writeFile(join(root, "field notes.adoc"), `= Field notes

Read the gauge.

|===
|Point |Value

|Inlet
|4 bar
|===

++++
<img src="missing.png" onerror="top.injected = 'image'">
<iframe srcdoc="<script>top.injected = 'frame'</script>"></iframe>
++++
`);
    const program = join(root, "mac-webview");
    const script = join(root, "script.js");
    await writeFile(script, `return await (${editDocument})();`);
    const source = fileURLToPath(new URL("mac-webview.swift", import.meta.url));
    const run = promisify(execFile);
    await run("xcrun", ["swiftc", "-o", program, source]);

    server = spawn(projectService, ["--project-root", root, "--document", "field notes.adoc",
        "--no-pdf", "--dist", editorDist, "--port", "0"], {stdio: ["ignore", "pipe", "inherit"]});
    const [banner] = await once(createInterface({input: server.stdout}), "line", {signal: AbortSignal.timeout(15000)});
    const url = banner.match(/http:\/\/127\.0\.0\.1:\d+\/$/)[0];
    const {stdout} = await run(program, [url, script], {timeout: 120000});
    assert.deepEqual(JSON.parse(stdout), {injected: null, hosts: 1});
    console.log("The Mac web view edits text and tables, shows their controls, resizes the side panel and runs no script from the document.");
} finally {
    server?.kill();
    await rm(root, {recursive: true, force: true});
}
