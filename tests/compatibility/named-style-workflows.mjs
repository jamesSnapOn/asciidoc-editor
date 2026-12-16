import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";
import {mkdtemp, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join} from "node:path";

export function namedStyleWorkflows({open, save, assertSaved, documentBytes, preview, enabled, fixed, pdfPreview}) {
    const standard = {
        id: "apply-standard-asciidoc-phrase-styles",
        async run(page) {
            const heading = "Standard phrase styles";
            const body = "Mark [tagged]#opening words# and keep [tagged]#fragile phrase#.\n\n"
                + "Read [tagged]#word-boundaries# and retain [tagged]#wide   gap#.\n\n"
                + "Compare [tagged]#larger text# with [tagged]#ordinary text#.\n";
            const changes = [
                ["opening words", "overline", "textDecorationLine", "overline"],
                ["fragile phrase", "nowrap", "whiteSpace", "nowrap"],
                ["word-boundaries", "nobreak", "overflowWrap", "normal"],
                ["wide   gap", "pre-wrap", "whiteSpace", "pre-wrap"],
                ["larger text", "big", "fontSize", null],
            ];
            const frame = preview(page);
            const form = page.getByRole("form", {name: "Named style", exact: true});
            const picker = form.getByRole("combobox", {name: "Phrase style", exact: true});
            const styled = text => frame.locator("span.tagged").filter({hasText: text.replace(/ +/g, " ")});
            const openPicker = async text => {
                await styled(text).click();
                await chooseCommand(page, "style", "Phrase style…");
                await picker.waitFor();
            };
            const original = documentBytes(heading, "", body, "crlf");
            let revised = body;
            await open(page, "standard-phrase-styles", original, heading);
            for (const [text, role, property, expected] of changes) {
                await openPicker(text);
                assert.equal(await picker.inputValue(), "");
                await picker.selectOption(role);
                await form.getByRole("button", {name: "Apply named style", exact: true}).click();
                await frame.locator("span.tagged." + role).waitFor();
                const actual = await styled(text).evaluate((element, prop) =>
                    element.ownerDocument.defaultView.getComputedStyle(element)[prop], property);
                if (expected !== null) assert.equal(actual, expected);
                revised = revised.replace("[tagged]#" + text + "#", "[.tagged." + role + "]#" + text + "#");
            }
            const renderedSize = async text => styled(text).evaluate(element =>
                parseFloat(element.ownerDocument.defaultView.getComputedStyle(element).fontSize));
            assert((await renderedSize("larger text")) > (await renderedSize("ordinary text")));
            const expected = documentBytes(heading, "", revised, "crlf");
            assertSaved("standard phrase styles retain the existing unknown role", expected, await save(page));
            await open(page, "standard-phrase-styles-reopened", expected, heading);
            await openPicker("opening words");
            assert.equal(await picker.inputValue(), "overline");
            await picker.selectOption("");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel keeps the original style declaration", expected, await save(page));
            await openPicker("opening words");
            await picker.selectOption("");
            await form.getByRole("button", {name: "Apply named style", exact: true}).click();
            const reset = documentBytes(heading, "", revised.replace("[.tagged.overline]", "[.tagged]"), "crlf");
            assertSaved("reset removes only the chosen style", reset, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo restores the exact earlier named role", expected, await save(page));
            await openPicker("opening words");
            const applied = form.getByRole("combobox", {name: "Applied style", exact: true});
            await applied.selectOption({label: "Add another style"});
            await picker.selectOption("nowrap");
            await form.getByRole("button", {name: "Apply named style", exact: true}).click();
            const combined = Buffer.from(expected.toString().replace("[.tagged.overline]", "[.tagged.overline.nowrap]"));
            const combinedSpan = frame.locator("span.tagged.overline.nowrap");
            await combinedSpan.waitFor();
            assert.deepEqual(await combinedSpan.evaluate(element => {
                const css = element.ownerDocument.defaultView.getComputedStyle(element);
                return [css.textDecorationLine, css.whiteSpace];
            }), ["overline", "nowrap"]);
            assertSaved("append a standard role without replacing existing styles", combined, await save(page));
            await open(page, "combined-standard-roles-reopened", combined, heading);
            await openPicker("opening words");
            await applied.selectOption("nowrap");
            assert.equal(await picker.inputValue(), "nowrap");
            await picker.selectOption("");
            await form.getByRole("button", {name: "Apply named style", exact: true}).click();
            assertSaved("remove a specific role from a combined style", expected, await save(page));
            if (pdfPreview) {
                const xml = await pdfXml(page);
                const sizeOf = phrase => {
                    const line = xml.split("\n").find(line => line.includes(phrase));
                    const id = line?.match(/font="(\d+)"/)?.[1];
                    return Number(xml.split("\n").find(line => line.includes('<fontspec id="' + id + '"'))?.match(/size="([\d.]+)"/)?.[1]);
                };
                assert(sizeOf("larger text") > sizeOf("ordinary text"), "the pin must typeset the built-in size role");
                for (const text of ["opening words", "fragile phrase", "word-boundaries"]) assert(xml.includes(text));
            }
        },
    };
    if (!enabled && !fixed) return [standard];

    return [standard, {
        id: fixed ? "apply-fixed-publishing-named-styles" : "apply-template-named-styles",
        async run(page) {
            const heading = "Named production styles";
            const body = "[.editor-note]\nCheck pressure before opening the valve.\n\nRead [tagged]#GAUGE# before continuing.\n";
            const attrs = fixed ? "" : ":pdf-theme: named-writer-style-theme.yml\n:pdf-themesdir: _themes\n";
            const document = (attributes, text) => documentBytes(heading, attributes, text, "crlf");
            const frame = preview(page);
            const note = frame.getByText("Check pressure before opening the valve.", { exact: true });
            const phrase = frame.locator("span.tagged");
            const settings = page.getByRole("form", { name: "Document settings", exact: true });
            const style = page.getByRole("form", { name: "Named style", exact: true });
            const openStyle = async (label) => {
                if (label === "Phrase style…") await chooseCommand(page, "style", label);
                else await page.getByRole("button", { name: label, exact: true }).click();
                await style.waitFor();
            };
            const choose = async (label, value) => {
                await style.getByLabel(label, { exact: true }).selectOption(value);
                await style.getByRole("button", { name: "Apply named style", exact: true }).click();
                await style.waitFor({ state: "hidden" });
            };

            await open(page, "named-styles", document("", body), heading);
            if (!fixed) {
                await chooseCommand(page, "document", "Document settings");
                await settings.getByRole("combobox", { name: "Template", exact: true }).selectOption({ label: "Named Writer Style" });
                await settings.getByRole("button", { name: "Apply settings", exact: true }).click();
                await settings.waitFor({ state: "hidden" });
            }

            await note.click();
            await openStyle("Named paragraph style…");
            await choose("Paragraph style", "service-critical");
            const styledNote = frame.locator(".paragraph.editor-note.service-critical > p");
            await styledNote.waitFor();
            assert.equal(await styledNote.evaluate(element => getComputedStyle(element).color), "rgb(166, 27, 41)");
            assert.equal(await styledNote.evaluate(element => getComputedStyle(element).fontSize), "20px");

            await phrase.click();
            await openStyle("Phrase style…");
            await choose("Phrase style", "service-action");
            const styledPhrase = frame.locator("span.tagged.service-action");
            await styledPhrase.waitFor();
            assert.equal(await styledPhrase.evaluate(element => getComputedStyle(element).color), "rgb(20, 111, 74)");
            assert.equal(await styledPhrase.evaluate(element => getComputedStyle(element).fontWeight), "700");

            const styledBody = body.replace("[.editor-note]", '[role="editor-note service-critical"]').replace("[tagged]", "[.tagged.service-action]");
            const authored = await save(page);
            assertSaved("authored-template-roles", document(attrs, styledBody), authored);
            const published = await pdfXml(page);
            assertPdfColor(published, "Check pressure before opening the valve.", [166, 27, 41]);
            assertPdfColor(published, "<b>GAUGE</b>", [20, 111, 74]);

            await open(page, "named-styles-reopened", authored, heading);
            await phrase.click();
            await openStyle("Phrase style…");
            assert.equal(await style.getByLabel("Phrase style", { exact: true }).inputValue(), "service-action");
            await choose("Phrase style", "");
            await note.click();
            await openStyle("Named paragraph style…");
            assert.equal(await style.getByLabel("Paragraph style", { exact: true }).inputValue(), "service-critical");
            await choose("Paragraph style", "");
            const resetBody = body.replace("[.editor-note]", '[role="editor-note"]').replace("[tagged]", "[.tagged]");
            assertSaved("reset-roles-retains-unrelated-styles", document(attrs, resetBody), await save(page));

            await note.click();
            await note.evaluate((paragraph) => {
                const text = paragraph.firstChild;
                const start = text.textContent.indexOf("pressure");
                const selected = document.createRange();
                selected.setStart(text, start);
                selected.setEnd(text, start + "pressure".length);
                const selection = document.getSelection();
                selection.removeAllRanges();
                selection.addRange(selected);
            });
            await openStyle("Phrase style…");
            await choose("Phrase style", "service-action");
            const newPhrase = frame.locator("span.service-action").filter({ hasText: /^pressure$/ });
            await newPhrase.waitFor();
            await newPhrase.dblclick();
            await page.keyboard.insertText("torque");
            await frame.locator("span.service-action").filter({ hasText: /^torque$/ }).waitFor();
            assertSaved("edit-newly-styled-text-in-canvas", document(attrs, resetBody.replace("pressure", "[.service-action]##torque##")), await save(page));

            if (!fixed) {
                const aliases = ":theme-name: named-writer-style\n:theme-location: _themes\n:pdf-theme: {theme-name}\n:pdf-themesdir: {theme-location}/.\n";
                const referenced = document(aliases, styledBody);
                await open(page, "named-styles-by-theme-reference", referenced, heading);
                await note.click();
                await openStyle("Named paragraph style…");
                assert.equal(await style.getByLabel("Paragraph style", { exact: true }).inputValue(), "service-critical");
                await style.getByRole("button", { name: "Cancel", exact: true }).click();
                await chooseCommand(page, "document", "Document settings");
                assert.equal(await settings.getByRole("combobox", { name: "Template", exact: true }).locator("option:checked").textContent(), "Named Writer Style");
                await settings.getByRole("button", { name: "Apply settings", exact: true }).click();
                assertSaved("theme selection preserves the authored attributes and directory alias", referenced, await save(page));
            }
        },
    }];
}

async function pdfXml(page) {
    const [response] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
            && response.request().method() === "POST", { timeout: 90000 }),
        page.getByRole("button", { name: "PDF preview", exact: true }).click(),
    ]);
    assert(response.ok(), `PDF preview returned HTTP ${response.status()}`);
    const path = await mkdtemp(join(tmpdir(), "named-style-pdf-"));
    try {
        const pdf = join(path, "document.pdf");
        await writeFile(pdf, await response.body());
        return execFileSync(process.env.PDFTOHTML ?? "pdftohtml", ["-xml", "-stdout", "-i", pdf], { encoding: "utf8" });
    } finally {
        await rm(path, { recursive: true, force: true });
        await page.getByRole("button", { name: "Back to editor", exact: true }).click();
    }
}

function assertPdfColor(xml, content, expected) {
    const line = xml.split("\n").find(line => line.includes(content));
    assert(line, `the generated PDF must contain ${content}`);
    const id = line.match(/font="(\d+)"/)?.[1];
    const font = xml.split("\n").find(line => line.includes(`<fontspec id="${id}"`));
    const actual = font?.match(/color="#([\da-f]{2})([\da-f]{2})([\da-f]{2})"/i)?.slice(1).map(hex => parseInt(hex, 16));
    assert(actual?.every((channel, index) => Math.abs(channel - expected[index]) <= 2),
        `the PDF text ${content} should use ${expected}, found ${actual}`);
}
