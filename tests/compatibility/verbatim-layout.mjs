import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";
import {extractPdfText} from "./pdf-text.mjs";

const {chromium} = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href
    : "playwright");
const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? "chrome" });
try {
    const page = await browser.newPage({ acceptDownloads: true });
    await page.goto(process.argv[2] ?? "http://127.0.0.1:8081/?pdf-preview");
    const canvas = page.frameLocator(".preview iframe");
    const form = page.getByRole("form", { name: "Block properties", exact: true });
    const tabWidth = form.getByLabel("Tab width (columns)", { exact: true });
    const indent = form.getByLabel("Indent (columns)", { exact: true });
    const specs = [["source,text", "----"], ["listing", "----"], ["literal", "...."]];
    const layout = "[tabsize=6,indent=3]";
    const draft = (settings, revised = false) => [
        "= Work instructions", ":tabsize: 4", "",
        ...specs.flatMap(([kind, fence], index) => {
            const number = index + 1;
            return [`[${kind},role=detail]`, ...(settings ? [settings] : []), fence,
                `\tALPHA${number}${revised ? "X" : ""}\tMARK${number}  `,
                `  BRAVO${number}\tTAIL${number}\t`, fence, ""];
        }),
        "Keep this paragraph.", "",
    ].join("\r\n");
    const open = async source => {
        await page.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
            name: "work-instructions.adoc", mimeType: "text/plain", buffer: Buffer.from(source),
        });
        await canvas.getByRole("heading", { name: "Work instructions", exact: true }).waitFor();
        await sourceHidden();
    };
    const save = async () => {
        const [download] = await Promise.all([page.waitForEvent("download"),
            page.getByRole("button", { name: "Save .adoc", exact: true }).click()]);
        return readFile(await download.path(), "utf8");
    };
    const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const code = number => canvas.locator("pre[data-edit-verbatim]").filter({ hasText: `ALPHA${number}` });
    const properties = async number => {
        await code(number).click();
        await page.getByRole("button", { name: "Block properties", exact: true }).click();
    };
    const apply = async () => {
        await form.getByRole("button", { name: "Apply block properties", exact: true }).click();
        try {
            await form.waitFor({ state: "hidden", timeout: 10000 });
        } catch (error) {
            const details = await form.getByRole("alert").allTextContents();
            if (details.length) throw new Error(details.join("\n"), { cause: error });
            throw error;
        }
    };
    const undo = () => page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    const redo = () => page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();

    await open(draft(""));
    const defaultCanvas = await geometry(code, 2, 8);
    const defaultPdf = await assertPublished(page, 2, 8);
    await properties(1);
    await tabWidth.fill("6");
    await indent.fill("-1");
    await form.getByRole("button", { name: "Apply block properties", exact: true }).click();
    await form.getByRole("alert").getByText(/nonnegative whole number/).waitFor();
    await indent.press("Escape");
    await form.waitFor({ state: "hidden" });
    assert.equal(await save(), draft(""));
    for (const number of [1, 2, 3]) {
        await properties(number);
        assert.equal(await tabWidth.inputValue(), "");
        assert.equal(await indent.inputValue(), "");
        await tabWidth.fill("6");
        await indent.fill("3");
        await apply();
    }
    assert.equal(await save(), draft(layout));
    const adjustedCanvas = await geometry(code, 4, 12);
    const adjustedPdf = await assertPublished(page, 4, 12);
    compareIndent(defaultCanvas, adjustedCanvas, 1);
    compareIndent(defaultPdf, adjustedPdf, 1);
    await sourceHidden();

    await properties(1);
    await indent.fill("0");
    await apply();
    assert.equal(await save(), draft(layout).replace("indent=3", "indent=0"));
    const strippedCanvas = await geometry(code, 4, 12);
    compareIndent([adjustedCanvas[0]], [strippedCanvas[0]], -3);
    await undo();
    assert.equal(await save(), draft(layout));

    await code(1).waitFor();
    let edited = draft(layout);
    for (const number of [1, 2, 3]) {
        const block = code(number);
        const [word] = await block.evaluate(measureWords, [`ALPHA${number}`]);
        await block.click({ position: word.caret });
        await page.keyboard.insertText("X");
        const previous = edited;
        edited = edited.replace(`ALPHA${number}`, `ALPHA${number}X`);
        assert.equal(await save(), edited);
        await undo();
        assert.equal(await save(), previous);
        await redo();
        assert.equal(await save(), edited);
    }
    await open(draft(layout, true));
    for (const number of [1, 2, 3]) {
        await properties(number);
        assert.equal(await tabWidth.inputValue(), "6");
        assert.equal(await indent.inputValue(), "3");
        await tabWidth.fill("");
        await indent.fill("");
        await apply();
    }
    assert.equal(await save(), draft("", true));
    compareIndent(defaultCanvas, await geometry(code, 2, 8), 0);
    compareIndent(defaultPdf, await assertPublished(page, 2, 8), 0);

    const withHighlighter = draft(layout, true)
        .replace(":tabsize: 4\r\n", ":tabsize: 4\r\n:source-highlighter: rouge\r\n");
    await open(withHighlighter);
    await properties(1);
    await form.getByLabel("Highlighted line numbers", { exact: true }).fill("2");
    await apply();
    assert.equal(await save(), withHighlighter.replace(layout, `${layout}\r\n[highlight="2"]`));
    const highlighted = await code(1).evaluate(block => {
        const view = block.ownerDocument.defaultView;
        const ranges = view.CSS.highlights.get("asciidoc-code-lines");
        return ranges ? [...ranges].map(range => range.toString()) : [];
    });
    assert.deepEqual(highlighted, ["BRAVO1", "TAIL1"]);
    await geometry(code, 4, 12);
    await assertPublished(page, 4, 12);
    await sourceHidden();
    console.log("Tab width and indentation passed in all three delimited verbatim styles with Source hidden.");
} finally {
    await browser.close();
}

async function geometry(code, leading, within) {
    const positions = [];
    for (const number of [1, 2, 3]) {
        const [first, second, next] = await code(number).evaluate(measureWords,
            [`ALPHA${number}`, `BRAVO${number}`, `MARK${number}`]);
        const unit = first.width / 6;
        const actual = [(first.x - second.x) / unit, (next.x - first.x) / unit];
        assert.ok(Math.abs(actual[0] - leading) < .15, `Block ${number} leading columns: ${actual[0]}`);
        assert.ok(Math.abs(actual[1] - within) < .15, `Block ${number} tab columns: ${actual[1]}`);
        positions.push({ x: second.x, unit });
    }
    return positions;
}

function compareIndent(before, after, shift) {
    before.forEach((previous, index) => {
        const current = after[index];
        const moved = (current.x - previous.x) / previous.unit;
        assert.ok(Math.abs(moved - shift) < .15, `Block ${index + 1} indent moved ${moved} columns instead of ${shift}`);
    });
}

function measureWords(element, labels) {
    const document = element.ownerDocument;
    const box = element.getBoundingClientRect();
    return labels.map(label => {
        const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
        for (let node = walker.nextNode(); node; node = walker.nextNode()) {
            const start = node.nodeValue.indexOf(label);
            if (start < 0) continue;
            const range = document.createRange();
            range.setStart(node, start);
            range.setEnd(node, start + label.length);
            const word = range.getBoundingClientRect();
            range.setStart(node, start + label.length - 1);
            const last = range.getBoundingClientRect();
            return { x: word.x, width: word.width, caret: {
                x: last.right - box.x - last.width / 4, y: last.top - box.y + last.height / 2,
            }};
        }
        throw new Error(`Missing code text: ${label}`);
    });
}

async function assertPublished(page, leading, within) {
    const [response] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
            && response.request().method() === "POST"),
        page.getByRole("button", { name: "PDF preview", exact: true }).click(),
    ]);
    if (!response.ok()) throw new Error(await response.text());
    const xml = extractPdfText(await response.body(), ["-bbox"]);
    const positions = [];
    for (const number of [1, 2, 3]) {
        const word = label => {
            const match = xml.match(new RegExp(`<word xMin="([\\d.]+)"[^>]* xMax="([\\d.]+)"[^>]*>${label}${label.startsWith("ALPHA") ? "X?" : ""}</word>`));
            assert.ok(match, `Missing PDF code text: ${label}`);
            return [Number(match[1]), Number(match[2])];
        };
        const [first, end] = word(`BRAVO${number}`);
        const unit = (end - first) / 6;
        const [alpha] = word(`ALPHA${number}`);
        const [mark] = word(`MARK${number}`);
        assert.ok(Math.abs((alpha - first) / unit - leading) < .15, `PDF block ${number} leading columns`);
        assert.ok(Math.abs((mark - alpha) / unit - within) < .15, `PDF block ${number} tab columns`);
        positions.push({ x: first, unit });
    }
    await page.getByRole("button", { name: "Back to editor", exact: true }).click();
    return positions;
}
