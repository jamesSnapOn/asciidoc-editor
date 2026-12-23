// Optional read-only corpus check. Import files one at a time into an isolated
// Rich text editor. With --exercise, also type into a copy of the first
// editable paragraph in each file and check save, Undo and reopen.
import { readdir, readFile, stat } from "node:fs/promises";
import { basename, extname, join, relative, resolve } from "node:path";
import {downloadDraft, watchSource, openFromStart} from "./editor-workflow.mjs";
import { pathToFileURL } from "node:url";

const args = process.argv.slice(2);
const checkIncludes = args.includes("--check-includes");
const all = args.includes("--exercise-all");
const exercise = all || args.includes("--exercise");
const paths = args.filter(arg => !["--strict", "--exercise", "--exercise-all", "--check-includes"].includes(arg));
if (paths.length !== 1 || paths[0].startsWith("--")) {
    console.error("Usage: node tests/compatibility/audit-prose.mjs [--strict] [--check-includes] [--exercise | --exercise-all] <directory-or-file>");
    console.error("Set AUDIT_ORIGIN to a local editor URL (default http://127.0.0.1:8081/).");
    process.exit(args.includes("--help") ? 0 : 2);
}

async function* documents(directory) {
    for (const entry of await readdir(directory, {withFileTypes: true})) {
        const path = join(directory, entry.name);
        if (entry.isDirectory() && entry.name !== ".git") yield* documents(path);
        if (entry.isFile() && /\.(?:adoc|asciidoc|asc)$/i.test(entry.name)) yield path;
    }
}

const root = resolve(paths[0]);
const isFile = (await stat(root)).isFile();
const files = isFile ? [root] : [];
if (!isFile) {
    for await (const path of documents(root)) files.push(path);
}
if (!files.length) throw new Error("No .adoc, .asciidoc or .asc files found");

const url = new URL(process.env.AUDIT_ORIGIN ?? "http://127.0.0.1:8081/");
if (!["localhost", "127.0.0.1", "[::1]"].includes(url.hostname)
    || !["http:", "https:"].includes(url.protocol) || url.username || url.password || url.search) {
    throw new Error("Use a local standalone editor URL without a query string");
}

// Distinguish generated include controls from author text. An include is
// addressable only when the editor has mapped it to its original directive.
// Do not count ordinary links or mixed prose as generated controls.
function inspect(content) {
    const report = {paragraphs: 0, editable: 0, protected: 0, literalMacros: 0,
        includeLinks: 0, unmappedIncludes: 0, codeSamples: 0, issues: []};
    const directive = /^(image|video|audio|toc|include|ifdef|ifndef|ifeval|endif)::[^\r\n]*\[.*\]\s*$/m;
    const targets = [];
    for (const [index, p] of content.querySelectorAll("div.paragraph > p").entries()) {
        if (!p.getClientRects().length || getComputedStyle(p).visibility !== "visible") continue;
        const text = p.innerText.trim();
        if (!text) continue;
        const copy = p.cloneNode(true);
        const links = [...copy.querySelectorAll("a.include[href]")];
        for (const link of links) link.remove();
        if (links.length && !copy.textContent.trim()) {
            report.includeLinks += links.length;
            report.unmappedIncludes += links.filter(a => !a.hasAttribute("data-edit-include")).length;
            continue;
        }

        report.paragraphs++;
        // A contenteditable paragraph can still have every text node
        // inside a protected object. Check the actual text runs as well.
        const walker = p.ownerDocument.createTreeWalker(p, NodeFilter.SHOW_TEXT);
        let editable = false;
        while (walker.nextNode()) {
            const node = walker.currentNode;
            if (node.data.trim() && node.parentElement.isContentEditable) {
                editable = true;
                break;
            }
        }
        if (editable) {
            report.editable++;
            targets.push(index);
        } else report.protected++;
        for (const example of copy.querySelectorAll("code")) {
            if (directive.test(example.textContent.trim())) report.codeSamples++;
            example.remove();
        }
        const macro = directive.exec(copy.textContent.trim())?.[1];
        if (macro) report.literalMacros++;
        if (!editable || macro) {
            report.issues.push({
                paragraph: report.paragraphs,
                sourceLine: Number(p.dataset.editLine || p.parentElement.dataset.sourceLine) || null,
                protected: !editable,
                hostEditable: p.isContentEditable,
                context: p.parentElement.parentElement.className,
                macro,
            });
        }
    }
    return {report, targets};
}

const playwrightModule = process.env.PLAYWRIGHT_MODULE;
const {chromium} = await import(playwrightModule
    ? pathToFileURL(resolve(playwrightModule)).href
    : "playwright");
const browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
const totals = {files: files.length, loaded: 0, failed: 0, paragraphs: 0, editable: 0, protected: 0, literalMacros: 0, includeLinks: 0, unmappedIncludes: 0, codeSamples: 0};
if (exercise) Object.assign(totals, {exercised: 0, insertions: 0});
if (checkIncludes) totals.includeDialogs = 0;
const results = [];
try {
    const context = await browser.newContext({acceptDownloads: exercise || checkIncludes, serviceWorkers: "block"});
    let loadingEditor = true;
    await context.route("**/*", route => {
        const request = route.request();
        return loadingEditor && request.method() === "GET" && new URL(request.url()).origin === url.origin
            ? route.continue() : route.abort();
    });
    await context.routeWebSocket("**/*", socket => socket.close());
    const page = await context.newPage();
    page.setDefaultTimeout(6000);
    const source = page.locator("textarea.source");
    // Each imported file opens in a tab of its own: work in the one on show.
    const canvas = page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe").locator("#content[data-editor-rendered]");
    await page.goto(url.href);
    await openFromStart(page);
    await page.getByRole("button", {name: "Rich text", exact: true}).click();
    // Empty and attribute-only documents can have a zero-height canvas.
    await canvas.waitFor({state: "attached", timeout: 20000});
    if (await source.isVisible()) throw new Error("Source must be hidden");
    loadingEditor = false;
    const violations = await watchSource(page);

    const importDraft = async (name, buffer) => {
        await page.locator('.asciidoc-editor:not([hidden]) input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
            name, mimeType: "text/plain", buffer,
        });
        await page.locator(`.preview[data-document-filename=${JSON.stringify(name)}]`).waitFor({state: "attached"});
        if (await source.isVisible()) throw new Error("Source visible");
    };
    const exportDraft = async () => {
        const file = await downloadDraft(page);
        try {
            return await readFile(await file.path());
        } finally {
            await file.delete();
        }
    };

    for (const [index, path] of files.sort().entries()) {
        if (index % 10 === 0) console.error("Checked", index, "of", files.length, "files");
        const file = isFile ? basename(path) : relative(root, path);
        let stage = "read file";
        const result = {file};
        results.push(result);
        try {
            const buffer = await readFile(path);
            // A distinct name signals completion even for consecutive identical
            // documents or documents with the same basename in different folders.
            const name = `audit-${index}${extname(path)}`;
            stage = "import in Rich text";
            await importDraft(name, buffer);
            stage = "inspect canvas";
            const {report, targets} = await canvas.evaluate(inspect);
            Object.assign(result, report);
            totals.loaded++;
            for (const [key, count] of Object.entries(report)) if (key !== "issues") totals[key] += count;
            if (checkIncludes) {
                const controls = canvas.locator("a[data-edit-include]");
                const count = await controls.count();
                const lines = buffer.toString("utf8").replace(/^\uFEFF/, "").split(/\r?\n/);
                const edit = page.getByRole("form", {name: "Edit include", exact: true});
                const pathField = edit.getByLabel("File path or URL", {exact: true});
                for (let n = 0; n < count; n++) {
                    const control = controls.nth(n);
                    const line = Number(await control.getAttribute("data-edit-include"));
                    stage = "open the include on line " + line;
                    await control.press("Alt+Enter");
                    const target = await pathField.inputValue();
                    if (!target || !lines[line - 1]?.trim().startsWith("include::" + target + "["))
                        throw new Error("incorrect target");
                    stage = "cancel the include on line " + line;
                    await pathField.press("Escape");
                    await edit.waitFor({state: "hidden"});
                    totals.includeDialogs++;
                }
                stage = "save after cancelling the include dialogs";
                if (count && !(await exportDraft()).equals(buffer)) throw new Error("unexpected include change");
            }
            if (!exercise || !report.editable) continue;

            // Work in bounded batches so the app's finite undo history
            // and repeated document layout remain cheap on long chapters.
            const positions = all ? targets : targets.slice(0, 1);
            const paragraphs = canvas.locator("div.paragraph > p");
            const undo = page.getByTitle("Undo (ctrl+Z)", {exact: true});
            for (let first = 0; first < positions.length; first += 20) {
                if (first) await importDraft("batch-" + first + "-" + name, buffer);
                const batch = positions.slice(first, first + 20);
                const tokens = [];
                for (const position of batch) {
                    stage = "type in paragraph " + (position + 1);
                    const token = " trial" + index + "x" + position + "y739";
                    if (buffer.includes(token)) throw new Error("ambiguous token");
                    await paragraphs.nth(position).evaluate(p => {
                        p.closest("[contenteditable=true]").focus();
                        const range = p.ownerDocument.createRange();
                        range.selectNodeContents(p);
                        range.collapse(false);
                        const selection = p.ownerDocument.getSelection();
                        selection.removeAllRanges();
                        selection.addRange(range);
                    });
                    await page.keyboard.insertText(token);
                    tokens.push(token);
                }
                stage = "save the insertions";
                const saved = await exportDraft();
                let restored = saved;
                for (const [number, token] of tokens.entries()) {
                    stage = "preserve the edit in paragraph " + (batch[number] + 1);
                    const offset = restored.indexOf(token);
                    if (offset < 0) throw new Error("missing edit");
                    restored = Buffer.concat([restored.subarray(0, offset), restored.subarray(offset + token.length)]);
                }
                stage = "preserve every other byte in batch " + first;
                if (!restored.equals(buffer)) throw new Error("unexpected edit");
                stage = "undo to exact original bytes in batch " + first;
                for (const token of tokens) await undo.click();
                if (!(await exportDraft()).equals(buffer)) throw new Error("unexpected undo");
                stage = "reopen and verify editable text";
                await importDraft("reopen-" + first + "-" + name, saved);
                const texts = await paragraphs.evaluateAll(nodes => nodes.map(p => p.isContentEditable ? p.textContent : null));
                for (const [number, token] of tokens.entries()) {
                    if (!texts[batch[number]]?.includes(token.trim())) throw new Error("changed paragraph on reopen");
                }
                if (!(await exportDraft()).equals(saved)) throw new Error("reopened bytes changed");
                totals.insertions += tokens.length;
            }
            result.exercised = true;
            totals.exercised++;
        } catch (error) {
            // Playwright's detailed error output can contain rendered prose.
            Object.assign(result, {error: stage, timeout: error.name === "TimeoutError"});
            console.error("File", index + 1, "failed to", stage, error.name);
            totals.failed++;
            if (page.isClosed() || results.slice(-3).filter(r => r.timeout).length === 3) break;
        }
    }
    if (violations.length || await source.isVisible()) throw new Error("Source visible or used during audit");
} finally {
    await browser.close();
}
console.log(JSON.stringify({totals, results}, null, 2));
if (totals.failed || (args.includes("--strict") && (totals.protected || totals.literalMacros || totals.unmappedIncludes))) process.exitCode = 1;
