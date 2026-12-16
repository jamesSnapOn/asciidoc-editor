import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {randomUUID} from "node:crypto";
import {execFileSync} from "node:child_process";
import {extractPdfText} from "./pdf-text.mjs";

// Exercise the optional template library only when the test service has
// explicitly been given its own disposable directory.
export function writerTemplateWorkflows({open, save, assertSaved, documentBytes, publishedPdf, preview}) {
    return [{
        id: "save-and-publish-a-template-copy",
        async run(page) {
            await page.setViewportSize({width: 1180, height: 680});
            const heading = "Workshop reference";
            const name = "Workshop " + randomUUID();
            const body = "Left column note.\n\n[.column]\n<<<\n\nRight column note.\n\n"
                + '[options="header"]\n|===\n|Location |Inspector\n|Warehouse |Taylor\n|===\n';
            const original = documentBytes(heading, ":title-page:\n:pagenums:\n", body, "crlf");
            await open(page, "template-library", original, heading);
            const settings = () => chooseCommand(page, "document", "Document settings");
            const form = page.getByRole("form", {name: "Document settings", exact: true});
            const template = form.getByRole("combobox", {name: "Template", exact: true});
            const edit = () => form.getByRole("button", {name: "Customize template…"}).click();
            const copy = form.getByRole("group", {name: "Save a template copy"});
            const label = copy.getByLabel("New template name");
            const choose = (key, value, group = copy) => group.getByRole("combobox", {name: key, exact: true}).selectOption(value);
            const pageBounds = async () => {
                const frame = await page.locator(".preview iframe").boundingBox();
                const title = await preview(page).getByRole("heading", {name: heading, exact: true}).boundingBox();
                return {frame, title};
            };
            const originalPage = await pageBounds();
            await settings();
            await template.selectOption({label: process.env.PDF_TABLE_TEMPLATE});
            await edit();
            await label.fill("Discarded");
            await choose("Text columns", "3");
            await label.press("Escape");
            await copy.waitFor({state: "hidden"});
            assert(await form.isVisible());
            await edit();
            assert.equal(await label.inputValue(), "");
            assert.equal(await copy.getByLabel("Text columns").inputValue(), "");
            await label.fill(name);
            await choose("Text columns", "2");
            await choose("Column gap", "8mm");
            await choose("Begin numbering at", "title");
            await choose("Show headers and footers from", "body");
            for (const [section, fields] of [
                ["Title page", {"Title alignment": "center", "Title position from top": "20%", "Title color": "000000"}],
                ["Figures and tables", {"Figure alignment": "right", "Figure frame": "1", "Frame color": "00695C",
                    "Table grid": "0.5", "Header row background": "183A63", "Header row text": "183A63"}],
                ["Header", {"Header height": "15mm", "Right page · center": "{document-title}", "Left page · center": "{document-title}"}],
                ["Footer", {"Footer height": "12mm", "Right page · center": "{page-number} / {page-count}", "Left page · center": "{page-number} / {page-count}"}],
            ]) {
                const group = copy.locator("details").filter({has: page.locator("summary").filter({hasText: new RegExp("^" + section + "$")})});
                await group.locator("summary").click();
                for (const [key, value] of Object.entries(fields)) await choose(key, value, group);
            }
            assert.deepEqual(await pageBounds(), originalPage, "expanding template options must keep the document in place");
            assert(await form.evaluate(element => element.scrollHeight > element.clientHeight
                && element.getBoundingClientRect().bottom <= window.innerHeight),
                "all settings stay reachable in a short desktop window");
            const submit = async () => {
                const [response] = await Promise.all([
                    page.waitForResponse(r => r.url().endsWith("/api/writer-template")),
                    copy.getByRole("button", {name: "Save template copy", exact: true}).click(),
                ]);
                return response;
            };
            const rejected = await submit();
            assert.equal(rejected.status(), 400);
            await copy.getByRole("alert").filter({hasText: /different colors for header row/i}).waitFor();
            assert.equal(await label.inputValue(), name);
            assert.equal(await copy.getByLabel("Text columns").inputValue(), "2");
            await choose("Header row text", "FFFFFF");
            const response = await submit();
            const item = await response.json();
            assert.equal(response.status(), 201, JSON.stringify(item.error));
            assert(!item.diagnostic, item.diagnostic);
            await copy.waitFor({state: "hidden"});
            assert.equal(await template.locator("option:checked").textContent(), name);
            await form.getByRole("button", {name: "Apply settings"}).click();
            await form.waitFor({state: "hidden"});
            const saved = await save(page);
            assert(saved.toString().includes(":pdf-theme: " + item.theme + "\r\n"));
            assert(saved.toString().includes(":pdf-themesdir: " + item.themesdir + "\r\n"));
            assert.equal(saved.toString().replace(/^:pdf-theme(?:sdir)?:[^\n]*\n/gm, ""), original.toString());
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo applying a template", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo applying a template", saved, await save(page));
            await open(page, "reopen-template", saved, heading);
            const header = preview(page).locator("table.tableblock thead th").first();
            assert.deepEqual(await header.evaluate(cell => {
                const style = cell.ownerDocument.defaultView.getComputedStyle(cell);
                return [style.backgroundColor, style.color];
            }), ["rgb(24, 58, 99)", "rgb(255, 255, 255)"]);
            await settings();
            assert.equal(await template.locator("option:checked").textContent(), name);
            await edit();
            assert.equal(await copy.getByLabel("Text columns").inputValue(), "2");
            await label.press("Escape");
            await template.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel customization of a saved copy", saved, await save(page));
            const pdf = await publishedPdf(page);
            const pages = extractPdfText(pdf).split("\f");
            if (process.env.PDF_GEOMETRY_PYTHON) {
                execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, sys
from pypdf import PdfReader
page = PdfReader(io.BytesIO(sys.stdin.buffer.read())).pages[1]
fills, stack, headings = [], [None], []
def draw(op, args, *_):
    if op == b"q": stack.append(stack[-1])
    elif op == b"Q": stack.pop()
    elif op in (b"rg", b"g", b"sc", b"scn") and len(args) in (1, 3) and not isinstance(args[0], str):
        rgb = tuple(round(float(c)*255) for c in args)
        stack[-1] = rgb if len(rgb) == 3 else rgb * 3
    elif op in (b"f", b"f*", b"B", b"B*"): fills.append(stack[-1])
def text(value, *_):
    if "inspector" in value.lower(): headings.append(stack[-1])
page.extract_text(visitor_operand_before=draw, visitor_text=text)
assert (24, 58, 99) in fills, fills
assert (255, 255, 255) in headings, headings
`], {input: pdf});
            }
            assert.match(pages[0], /Workshop reference/);
            assert.match(pages[1], /Left column note\.\s{4,}Right column note\./);
            assert.match(pages[1], /Warehouse\s+Taylor/);
            assert.match(pages[1], /Workshop reference/);
            assert.match(pages[1], /2\s*\/\s*\d+/);
        }
    }];
}
