import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {extractPdfText} from "./pdf-text.mjs";

export function structuredCutWorkflows({open, preview, save, assertSaved, documentBytes, selectText, dragBetweenText, testPng, publishedPdf, pdfLinkReport}) {
    const modifier = process.platform === "darwin" ? "Meta" : "Control";
    const heading = "Gauge instructions";
    const paragraph = "Move the gauge.";
    const list = "* Check the scale\n* Record the result";
    const quote = "[quote]\n____\nFinish the work.\n____";
    const listing = "[source,text]\n----\nrecord status\n----";
    const blocks = [paragraph, list, quote, listing].join("\n\n");
    const lead = "Keep *this* introduction.";
    const destination = "Paste here.";
    const bytes = text => documentBytes(heading, "", text, "crlf");
    const original = bytes([lead, blocks, destination].join("\n\n") + "\n");
    const cut = bytes([lead, destination].join("\n\n") + "\n");
    const selectedText = canvas => canvas.locator("body").evaluate(body => body.ownerDocument.getSelection().getRangeAt(0).toString());
    const footnotes = [
        ["copy-and-move-a-reused-footnote-marker", "footnote:reading[]"],
        ["copy-and-move-a-legacy-reused-footnote-marker", "footnoteref:[reading]"],
    ].map(([id, mark]) => ({
        id,
        async run(page) {
            const title = "Shared gauge notes";
            const beforeNote = "Begin with the instructions.";
            const definition = "Read the gauge.footnote:reading[Check the *calibrated* dial.]  ";
            const other = "Check the backup meter.footnote:[Keep the reference record.]";
            const source = `Check again.${mark} and log the value.`;
            const target = "Record the results. Keep the current status.";
            const makeDocument = (from, to) => documentBytes(title, "", [beforeNote, definition, other, from, to].join("\n\n") + "\n", "crlf");
            const original = makeDocument(source, target);
            const pasted = target.replace("results.", `results.${mark}`);
            const copied = makeDocument(source, pasted);
            const cut = makeDocument(source.replace(mark, ""), target);
            const moved = makeDocument(source.replace(mark, ""), pasted);
            const canvas = preview(page);
            const noteRefs = text => canvas.locator(".paragraph p").filter({hasText: text}).locator("sup.footnoteref");
            const selectMark = async (text, type = "reuse") => {
                const selector = type === "definition" ? "sup.footnote" : "sup.footnoteref";
                const marker = canvas.locator(".paragraph p").filter({hasText: text}).locator(selector);
                assert(await marker.evaluate((mark, partial) => {
                    const atom = mark.closest("[contenteditable=false][data-edit-inline-macro]");
                    const editor = mark.closest("[contenteditable=true]");
                    if (!atom || !editor) return false;
                    editor.focus();
                    const document = mark.ownerDocument;
                    const range = document.createRange();
                    range.selectNode(atom);
                    if (partial) range.setEndAfter(mark.querySelector("a"));
                    const selection = document.getSelection();
                    selection.removeAllRanges();
                    selection.addRange(range);
                    return !selection.isCollapsed;
                }, type === "partial"));
            };
            const pasteAfter = async (text, word) => {
                assert(await selectText(canvas.getByText(text, {exact: true}), word, false));
                await page.keyboard.press(`${modifier}+v`);
            };
            const guarded = page.getByText("Cut is unavailable for this selection. You can still copy it.", {exact: true});
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();

            await open(page, "copy-and-move-reused-footnote", original, title);
            await selectMark("Check again.");
            await page.keyboard.press(`${modifier}+c`);
            await pasteAfter(target, "results.");
            assertSaved("paste the authored shared note mark without duplicating its definition", copied, await save(page));
            const copiedHref = await noteRefs("Record").locator("a").getAttribute("href");
            assert.equal(copiedHref, await noteRefs("Check again.").locator("a").getAttribute("href"));
            await undo();
            assertSaved("undo the one pasted reference", original, await save(page));

            await pasteAfter(beforeNote, beforeNote);
            await page.getByText("Paste this footnote reference after its shared note.", {exact: true}).waitFor();
            assertSaved("do not paste a reference before its definition", original, await save(page));
            await selectMark("Check again.", "partial");
            await page.keyboard.press(`${modifier}+x`);
            await guarded.waitFor();
            assertSaved("keep a partially selected footnote marker in place", original, await save(page));
            await selectMark("Read the gauge.", "definition");
            await page.keyboard.press(`${modifier}+x`);
            await guarded.waitFor();
            assertSaved("retain the shared note definition and its surviving reference", original, await save(page));

            await selectMark("Check again.");
            await page.keyboard.press(`${modifier}+x`);
            assertSaved("cut the complete reuse without rewriting its neighbors", cut, await save(page));
            await pasteAfter(target, "results.");
            assertSaved("move the exact reused note to the new paragraph", moved, await save(page));
            await undo();
            assertSaved("undo the paste without restoring the cut", cut, await save(page));
            await undo();
            assertSaved("undo the cut and recover the original reuse", original, await save(page));
            await open(page, "reopen-moved-footnote-reference", moved, title);
            await noteRefs("Record").waitFor();
            assertSaved("reopen the exact moved reference", moved, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (publishedPdf) {
                const pdf = await publishedPdf(page);
                const text = extractPdfText(pdf).replace(/\s+/g, " ");
                assert.equal(text.split("Check the calibrated dial.").length - 1, 1);
                assert.equal(text.split("Keep the reference record.").length - 1, 1);
                assert.equal(text.split("[1]").length - 1, 3);
                assert.equal(text.split("[2]").length - 1, 2);
                if (process.env.PDF_GEOMETRY_PYTHON) {
                    const report = pdfLinkReport(pdf);
                    const first = report.links.filter(([, target]) => target === "_footnotedef_1");
                    assert.equal(first.length, 2);
                    assert.equal(new Set(first.map(([, , destinationPage]) => destinationPage)).size, 1);
                    assert.equal(report.links.filter(([, target]) => target === "_footnoteref_1").length, 1);
                    assert.equal(report.links.filter(([, target]) => target === "_footnotedef_2").length, 1);
                }
            }
        },
    }));
    const controls = [{
        name: "keyboard-shortcut",
        macro: "kbd:[Ctrl,Shift,P]",
        selector: "span.keyseq",
        field: "Keys (for example Ctrl+S)",
        value: "Ctrl,Shift,P",
        printed: /Ctrl\s*\+\s*Shift\s*\+\s*P/,
    }, {
        name: "button-label",
        macro: "btn:[Apply &amp; close]",
        selector: "b.button",
        field: "Button label",
        value: "Apply & close",
        printed: /\[\s*Apply & close\s*\]/,
    }, {
        name: "menu-path",
        macro: "menu:Tools[Display > Reset]",
        selector: "span.menuseq",
        field: "Items separated by > (optional)",
        value: "Display > Reset",
        printed: /Tools\s*›\s*Display\s*›\s*Reset/,
    }].map(control => ({
        id: `copy-and-move-a-native-${control.name}`,
        async run(page) {
            const title = "Control reference";
            const attrs = ":experimental:\n";
            const source = `The active control is ${control.macro}.`;
            const target = "Use this control here.";
            const unchanged = "Keep the *inspection record*.  \n\n";
            const bytes = (from, to, attributes = attrs) =>
                documentBytes(title, attributes, [from, to, unchanged].filter(Boolean).join("\n\n"), "crlf");
            const original = bytes(source, target);
            const inserted = target.replace("control", control.macro);
            const copied = bytes(source, inserted);
            const remaining = source.replace(control.macro, "");
            const cut = bytes(remaining, target);
            const moved = bytes(remaining, inserted);
            const canvas = preview(page);
            const first = canvas.locator(".paragraph p").filter({hasText: "The active control is"});
            const second = canvas.locator(".paragraph p").filter({hasText: "Use this"});
            const selectControl = async partial => {
                assert(await first.locator(control.selector).evaluate((rendered, partial) => {
                    const atom = rendered.closest("[contenteditable=false][data-edit-inline-macro]");
                    const editor = rendered.closest("[contenteditable=true]");
                    if (!atom || !editor) return false;
                    editor.focus();
                    const document = rendered.ownerDocument;
                    const range = document.createRange();
                    range.selectNode(atom);
                    if (partial) range.setEndAfter(rendered.firstChild);
                    const selection = document.getSelection();
                    selection.removeAllRanges();
                    selection.addRange(range);
                    return !selection.isCollapsed;
                }, partial));
            };
            const paste = async () => {
                assert(await selectText(second, "control", true));
                await page.keyboard.press(`${modifier}+v`);
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();

            await open(page, `clipboard-use-${control.name}`, original, title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await selectControl(false);
            await page.keyboard.press(`${modifier}+c`);
            await paste();
            assertSaved("paste the authored control without changing the original", copied, await save(page));
            await second.locator(control.selector).waitFor();
            await undo();
            assertSaved("undo the one copied control", original, await save(page));

            await selectControl(true);
            await page.keyboard.press(`${modifier}+x`);
            await page.getByText("Cut is unavailable for this selection. You can still copy it.", {exact: true}).waitFor();
            assertSaved("keep the entire control on a partial Cut", original, await save(page));
            await selectControl(false);
            await page.keyboard.press(`${modifier}+x`);
            assertSaved("cut the whole control and preserve the surrounding punctuation", cut, await save(page));
            await paste();
            assertSaved("move the exact authored macro with its original spelling", moved, await save(page));
            await undo();
            assertSaved("undo the paste independently", cut, await save(page));
            await undo();
            assertSaved("undo the cut independently", original, await save(page));
            await open(page, `reopen-moved-${control.name}`, moved, title);
            await second.locator(control.selector).waitFor();
            await second.locator("[data-edit-inline-macro]").press("Alt+Enter");
            const edit = page.getByRole("form", {name: "Edit inline element", exact: true});
            assert.equal(await edit.getByLabel(control.field, {exact: true}).inputValue(), control.value);
            await page.keyboard.press("Escape");
            await edit.waitFor({state: "hidden"});
            assertSaved("reopen the moved control in its normal editor", moved, await save(page));
            if (publishedPdf) {
                const printed = extractPdfText(await publishedPdf(page)).replace(/\s+/g, " ");
                assert.match(printed, control.printed);
                assert.match(printed, /Keep the inspection record\./);
            }

            const disabled = bytes(null, target, "");
            await open(page, `clipboard-disabled-${control.name}`, disabled, title);
            await paste();
            await page.getByText("Paste this control into a paragraph with keyboard and menu formatting enabled.", {exact: true}).waitFor();
            assertSaved("leave the disabled destination and its settings untouched", disabled, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }));
    const dialLink = "https://example.test/gauge-reference";
    const mixedPhrases = [{
        id: "copy-and-move-verbatim-text-with-entities-and-a-live-value",
        header: "",
        setup: ":part-name: Bench gauge",
        phrase: "{part-name} at 20&#176;C with 12&nbsp;mm and pass:specialchars[*A* <B>]",
        tokens: 2, // The live field and the literal have forms. The two character references do not.
        between: ":part-name: Test valve",
        async verify(paragraph) {
            assert.equal(await paragraph.textContent(), "Use Test valve at 20°C with 12\u00a0mm and *A* <B> here.");
            assert.equal(await paragraph.locator('[data-edit-inline-source="&#176;"]').textContent(), "°");
            assert.equal(await paragraph.locator('[data-edit-inline-source="&nbsp;"]').textContent(), "\u00a0");
            await paragraph.locator('[aria-label="Literal text"]').press("Alt+Enter");
            const form = paragraph.page().getByRole("form", {name: "Edit inline element", exact: true});
            assert.equal(await form.getByLabel("Literal text", {exact: true}).inputValue(), "*A* <B>");
            assert.equal(await form.getByLabel("Text handling", {exact: true}).inputValue(), "escape");
            await form.getByLabel("Literal text", {exact: true}).press("Escape");
            await form.waitFor({state: "hidden"});
        },
        verifyPdf(pdf) {
            const text = extractPdfText(pdf).replace(/\s+/gu, " ");
            assert.match(text, /Test valve at 20°C with 12 mm and \*A\* <B>/);
        },
    }, {
        id: "copy-and-move-measurements-with-live-symbols",
        header: "",
        setup: ":part-name: Bench gauge",
        phrase: "{part-name} at *20*{deg}C with 12{nbsp}mm clearance",
        tokens: 3,
        between: ":part-name: Test valve",
        async verify(paragraph) {
            assert.equal(await paragraph.textContent(), "Use Test valve at 20°C with 12\u00a0mm clearance here.");
            assert.equal(await paragraph.locator("strong").textContent(), "20");
            assert.equal(await paragraph.locator('[data-edit-inline-source="{deg}"]').textContent(), "°");
            assert.equal(await paragraph.locator('[data-edit-inline-source="{nbsp}"]').textContent(), "\u00a0");
        },
        verifyPdf(pdf) {
            const text = extractPdfText(pdf).replace(/\s+/gu, " ");
            assert.match(text, /Test valve at 20°C with 12 mm clearance/);
        },
    }, {
        id: "copy-and-move-repeated-controls-and-live-fields",
        header: ":experimental:\n",
        setup: ":part-name: Bench gauge",
        phrase: "btn:[Apply] for {part-name} *then* btn:[Apply] for {part-name}",
        tokens: 4,
        between: ":part-name: Test valve",
        async verify(paragraph) {
            assert.deepEqual(await paragraph.locator("b.button").allTextContents(), ["Apply", "Apply"]);
            assert.deepEqual(await paragraph.locator('[data-edit-inline-source="{part-name}"]').allTextContents(),
                ["Test valve", "Test valve"]);
            assert.equal(await paragraph.locator("strong").textContent(), "then");
        },
        verifyPdf(pdf) {
            const text = extractPdfText(pdf).replace(/\s+/gu, " ");
            assert.match(text, /\[\s*Apply\s*\] for Test valve then \[\s*Apply\s*\] for Test valve/);
        },
    }, {
        id: "copy-and-move-an-image-icon-and-a-shared-note",
        header: ":!icons:\n",
        setup: "Read the dial.footnote:reading[Check the *calibrated* dial.]",
        phrase: `image:data:image/png;base64,${testPng}[Dial,28,20,pdfwidth=17mm,link=${dialLink}] icon:check[alt=Verified] again.footnote:reading[]`,
        tokens: 3,
        between: "Keep *this* record.  ",
        async verify(paragraph) {
            assert.equal(await paragraph.getByRole("img", {name: "Dial", exact: true}).getAttribute("width"), "28");
            await paragraph.getByText("[Verified]", {exact: true}).waitFor();
            assert.equal(await paragraph.locator("sup.footnoteref a").getAttribute("href"), "#_footnotedef_1");
            await paragraph.locator('[data-edit-inline-source^="icon:"]').press("Alt+Enter");
            const panel = paragraph.page().getByRole("form", {name: "Edit icon", exact: true});
            assert.equal(await panel.getByLabel("Icon name", {exact: true}).inputValue(), "check");
            await panel.getByLabel("Icon name", {exact: true}).press("Escape");
            await panel.waitFor({state: "hidden"});
        },
        verifyPdf(pdf) {
            const text = extractPdfText(pdf).replace(/\s+/gu, " ");
            assert.match(text, /\[Verified\] again\./);
            assert.equal(text.split("Check the calibrated dial.").length - 1, 1);
            if (process.env.PDF_GEOMETRY_PYTHON) {
                const report = pdfLinkReport(pdf);
                assert.deepEqual(report.urls, [dialLink]);
                assert.equal(report.links.filter(([, target]) => target === "_footnotedef_1").length, 2);
            }
        },
    }].map(test => ({
        id: test.id,
        async run(page) {
            const title = "Calibration instructions";
            const earlier = "Review the example here.";
            const source = `Read ${test.phrase} carefully.`;
            const destination = "Use the example here.";
            const revised = destination.replace("the example", test.phrase);
            const bytes = (first, last) =>
                documentBytes(title, test.header, [earlier, test.setup, first, test.between, last].join("\n\n") + "\n", "crlf");
            const original = bytes(source, destination);
            const cut = bytes("Read carefully.", destination);
            const moved = bytes("Read carefully.", revised);
            const copied = bytes(source, revised);
            const paragraphs = preview(page).locator(".paragraph p");
            const first = paragraphs.filter({hasText: "carefully."});
            const last = paragraphs.filter({hasText: "Use "});
            const selectPhrase = async partial => {
                const count = await first.evaluate((paragraph, partial) => {
                    paragraph.focus();
                    const tokens = paragraph.querySelectorAll("[contenteditable=false][data-edit-inline-macro]");
                    if (!tokens.length) return 0;
                    const doc = paragraph.ownerDocument;
                    const range = doc.createRange();
                    range.setStartBefore(tokens[0]);
                    if (partial) range.setEndAfter(tokens[tokens.length - 1].firstChild);
                    else {
                        const tail = paragraph.lastChild;
                        if (!tail.data?.endsWith(" carefully.")) return 0;
                        range.setEnd(tail, tail.length - "carefully.".length);
                    }
                    const selection = doc.getSelection();
                    selection.removeAllRanges();
                    selection.addRange(range);
                    return tokens.length;
                }, partial);
                assert.equal(count, test.tokens);
            };
            const paste = async paragraph => {
                assert(await selectText(paragraph, "the example ", true));
                await page.keyboard.press(`${modifier}+v`);
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();

            await open(page, test.id, original, title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await selectPhrase(false);
            await page.keyboard.press(`${modifier}+c`);
            await paste(paragraphs.first());
            await page.getByText(/Some copied items are unavailable here/).waitFor();
            assertSaved("decline the entire paste before the field or note definition", original, await save(page));
            await paste(last);
            assertSaved("copy every token with its original spelling", copied, await save(page));
            await test.verify(last);
            await undo();
            assertSaved("undo the mixed paste in one operation", original, await save(page));

            await selectPhrase(true);
            await page.keyboard.press(`${modifier}+x`);
            await page.getByText("Cut is unavailable for this selection. You can still copy it.", {exact: true}).waitFor();
            assertSaved("protect all earlier tokens when the last is partially selected", original, await save(page));
            await selectPhrase(false);
            await page.keyboard.press(`${modifier}+x`);
            assertSaved("cut the complete phrase without changing surrounding data", cut, await save(page));
            await paste(last);
            const saved = await save(page);
            assertSaved("move all of the tokens", moved, saved);
            await undo();
            assertSaved("undo just the paste", cut, await save(page));
            await undo();
            assertSaved("undo just the cut", original, await save(page));
            await open(page, `reopen-${test.id}`, saved, title);
            await test.verify(last);
            assertSaved("reopen the moved phrase with the native controls", moved, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (publishedPdf) test.verifyPdf(await publishedPdf(page));
        },
    }));
    return [...footnotes, ...controls, ...mixedPhrases, {
        id: "cut-and-replace-a-whole-paragraph-of-live-controls",
        async run(page) {
            const title = "Operating a test bench";
            const header = ":experimental:\n:part-name: Bench gauge\n";
            const instruction = "Choose btn:[Apply] for {part-name} *twice*.";
            const previous = "Choose btn:[Reset] for the older model.";
            const note = "Read the dial.footnote:reading[Check the calibrated dial.]";
            const anchored = "[#maintenance]\nLeave btn:[Inspect] in place.";
            const content = (first, last) => documentBytes(title, header,
                [anchored, first, note, last, "Keep _this record_.  "].filter(Boolean).join("\n\n") + "\n", "crlf");
            const before = content(instruction, previous);
            const cut = content(null, previous);
            const replaced = content(null, instruction);
            const canvas = preview(page);
            const paragraph = text => canvas.locator(".paragraph p").filter({hasText: text});
            const selectParagraph = async (text, partial = false) => {
                assert(await paragraph(text).evaluate((element, partial) => {
                    element.focus();
                    const doc = element.ownerDocument;
                    const range = doc.createRange();
                    range.selectNodeContents(element);
                    if (partial) range.setEndAfter(element.querySelector("b.button"));
                    const selection = doc.getSelection();
                    selection.removeAllRanges();
                    selection.addRange(range);
                    return !selection.isCollapsed;
                }, partial));
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            await open(page, "replace-live-controls", before, title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await selectParagraph("in place.");
            await page.keyboard.press(`${modifier}+x`);
            await page.getByText("Cut is unavailable for this selection. You can still copy it.", {exact: true}).waitFor();
            assertSaved("keep the unselected anchor and its paragraph together", before, await save(page));
            await selectParagraph("twice.");
            await page.keyboard.press(`${modifier}+x`);
            assertSaved("cut the whole instruction with one separator", cut, await save(page));
            await selectParagraph("older model.", true);
            await page.keyboard.press(`${modifier}+v`);
            await page.getByText(/Some copied items are unavailable here/).waitFor();
            assertSaved("do not replace part of the old control", cut, await save(page));
            await selectParagraph("Read the dial.");
            await page.keyboard.press(`${modifier}+v`);
            assertSaved("do not overwrite the shared note definition", cut, await save(page));
            await selectParagraph("older model.");
            await page.keyboard.press(`${modifier}+v`);
            const saved = await save(page);
            assertSaved("replace the entire obsolete instruction in one paste", replaced, saved);
            await undo();
            assertSaved("restore the former control and paragraph", cut, await save(page));
            await undo();
            assertSaved("restore the original instruction independently", before, await save(page));
            await open(page, "reopen-replaced-live-controls", saved, title);
            const moved = paragraph("twice.");
            assert.equal(await moved.locator("b.button").textContent(), "Apply");
            assert.equal(await moved.locator('[data-edit-inline-source="{part-name}"]').textContent(), "Bench gauge");
            assert.equal(await moved.locator("strong").textContent(), "twice");
            assertSaved("retain the moved instruction and both neighbors", replaced, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (publishedPdf) {
                const text = extractPdfText(await publishedPdf(page)).replace(/\s+/gu, " ");
                assert.match(text, /Read the dial\..*Choose \[\s*Apply\s*\] for Bench gauge twice\./);
                assert.doesNotMatch(text, /older model/);
            }
        },
    }, {
        id: "copy-and-move-a-live-contextual-attribute-reference",
        async run(page) {
            const title = "Using the correct test component";
            const mark = "{part-name}";
            const source = `Read *the* ${mark} carefully.`;
            const target = "Use the replacement here.";
            const local = ":part-name: Test valve\n\n"
                + "ifdef::training[]\n:part-name: Training valve\nendif::training[]";
            const ending = "Keep the inspection record.  \n\n";
            const bytes = (from, to) => documentBytes(title, ":part-name: Bench gauge\n", [from, local, to, ending].join("\n\n"), "crlf");
            const original = bytes(source, target);
            const inserted = target.replace("replacement", mark);
            const copied = bytes(source, inserted);
            const remaining = source.replace(mark, "");
            const cut = bytes(remaining, target);
            const moved = bytes(remaining, inserted);
            const canvas = preview(page);
            const first = canvas.locator(".paragraph p").filter({hasText: "carefully."});
            const second = canvas.locator(".paragraph p").filter({hasText: "Use the"});
            const attribute = `[data-edit-inline-source="${mark}"]`;
            const selectReference = async partial => {
                assert(await first.locator(attribute).evaluate((reference, partial) => {
                    const editor = reference.closest("[contenteditable=true]");
                    if (!editor || reference.getAttribute("contenteditable") !== "false") return false;
                    editor.focus();
                    const document = reference.ownerDocument;
                    const range = document.createRange();
                    range.selectNode(reference);
                    if (partial) range.setEnd(reference.firstChild, 3);
                    const selection = document.getSelection();
                    selection.removeAllRanges();
                    selection.addRange(range);
                    return !selection.isCollapsed;
                }, partial));
            };
            const paste = async () => {
                assert(await selectText(second, "replacement", true));
                await page.keyboard.press(`${modifier}+v`);
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const variant = page.getByRole("form", {name: "Preview variant", exact: true});
            const training = async enabled => {
                await chooseCommand(page, "review", "Preview variant…");
                if (enabled) {
                    await variant.getByLabel("training preview setting").selectOption("set");
                    await variant.getByRole("button", {name: "Apply preview settings", exact: true}).click();
                } else {
                    await variant.getByRole("button", {name: "Use document values", exact: true}).click();
                }
                await variant.waitFor({state: "hidden"});
            };

            await open(page, "clipboard-live-attribute-reference", original, title);
            assert.equal(await first.locator(attribute).textContent(), "Bench gauge");
            await selectReference(false);
            await page.keyboard.press(`${modifier}+c`);
            await paste();
            assertSaved("paste the authored reference without baking in its old value", copied, await save(page));
            await second.getByText("Test valve", {exact: true}).waitFor();
            await training(true);
            await second.getByText("Training valve", {exact: true}).waitFor();
            assertSaved("switch the displayed value without changing the saved attribute references", copied, await save(page));
            await training(false);
            await undo();
            assertSaved("undo the one copied attribute reference", original, await save(page));

            await selectReference(true);
            await page.keyboard.press(`${modifier}+x`);
            await page.getByText("Cut is unavailable for this selection. You can still copy it.", {exact: true}).waitFor();
            assertSaved("retain the macro when only part of its displayed value is selected", original, await save(page));
            await selectReference(false);
            await page.keyboard.press(`${modifier}+x`);
            assertSaved("cut the whole source reference without touching either attribute declaration", cut, await save(page));
            await paste();
            assertSaved("move the exact live reference and preserve its new scope", moved, await save(page));
            await undo();
            assertSaved("undo the paste without restoring the cut", cut, await save(page));
            await undo();
            assertSaved("undo the cut and recover the original macro", original, await save(page));
            await open(page, "reopen-contextual-clipboard-attribute", moved, title);
            await second.getByText("Test valve", {exact: true}).waitFor();
            await second.locator(attribute).press("Alt+Enter");
            const edit = page.getByRole("form", {name: "Edit inline element", exact: true});
            assert.equal(await edit.getByLabel("Attribute name", {exact: true}).inputValue(), "part-name");
            await page.keyboard.press("Escape");
            await edit.waitFor({state: "hidden"});
            await training(true);
            await second.getByText("Training valve", {exact: true}).waitFor();
            assertSaved("reopen the moved reference and change its preview independently", moved, await save(page));
            if (publishedPdf) {
                const printed = extractPdfText(await publishedPdf(page)).replace(/\s+/g, " ");
                assert.match(printed, /Use the Training valve here\./);
                assert.match(printed, /Keep the inspection record\./);
            }

            const disabled = documentBytes(title, ":part-name: Test valve\n", `[subs="normal,-attributes"]\n${target}\n`, "crlf");
            await open(page, "clipboard-attributes-disabled", disabled, title);
            await paste();
            await page.getByText("Paste this attribute reference where the value is defined and text processing applies it.", {exact: true}).waitFor();
            assertSaved("preserve a paragraph whose substitutions explicitly skip attribute expansion", disabled, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "cut-and-paste-a-protected-inline-image",
        async run(page) {
            const url = "https://example.test/gauge-guide";
            const macro = `image:data:image/png;base64,${testPng}["Gauge, close-up",28,20,pdfwidth=17mm,link=${url}]`;
            const initial = `Read *the dial* ${macro}. Keep _the label_.`;
            const remaining = "Read *the dial*. Keep _the label_.";
            const destination = "Paste result here.";
            const original = bytes([initial, destination].join("\n\n") + "\n");
            const removed = bytes([remaining, destination].join("\n\n") + "\n");
            const pasted = destination.replace("result", macro);
            const moved = bytes([remaining, pasted].join("\n\n") + "\n");
            const duplicated = bytes([initial, pasted].join("\n\n") + "\n");
            const canvas = preview(page);
            const image = canvas.getByRole("img", {name: "Gauge, close-up", exact: true});
            const body = canvas.locator(".paragraph p");
            const hidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
            const selectImage = async partial => image.evaluate((img, partial) => {
                const atom = img.closest("[contenteditable=false][data-edit-inline-macro]");
                const editor = img.closest("[contenteditable=true]");
                if (!atom || !editor) return false;
                editor.focus();
                const document = img.ownerDocument;
                const range = document.createRange();
                range.selectNode(atom);
                if (partial) range.setEndAfter(img);
                const selection = document.getSelection();
                selection.removeAllRanges();
                selection.addRange(range);
                return !selection.isCollapsed;
            }, partial);
            await open(page, "cut-native-inline-image", original, heading);
            await image.waitFor();
            await hidden();
            assert.equal(await selectImage(false), true);
            await page.keyboard.press(`${modifier}+x`);
            assertSaved("cut the complete inline image and retain untouched neighboring prose", removed, await save(page));
            await canvas.getByText("Read the dial. Keep the label.", {exact: true}).waitFor();
            assert.equal(await image.count(), 0);
            if (publishedPdf) assert.deepEqual(pdfLinkReport(await publishedPdf(page)).urls, []);
            assert(await selectText(body.nth(1), "result", true));
            await page.keyboard.press(`${modifier}+v`);
            assertSaved("paste the original inline image with every authored field", moved, await save(page));
            await image.waitFor({timeout: 5000});
            assert.equal(await image.getAttribute("width"), "28");
            assert.equal(await image.getAttribute("height"), "20");
            assert.equal(await image.evaluate(image => image.closest("a")?.getAttribute("href")), url);
            if (publishedPdf) assert.deepEqual(pdfLinkReport(await publishedPdf(page)).urls, [url]);

            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire paste", removed, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire cut", original, await save(page));
            await image.waitFor();

            assert.equal(await selectImage(true), true);
            await page.keyboard.press(`${modifier}+x`);
            await page.getByText("Cut is unavailable for this selection. You can still copy it.", {exact: true}).waitFor({timeout: 5000});
            assertSaved("keep an inline image with a partially selected wrapper", original, await save(page));

            assert.equal(await selectImage(false), true);
            await page.keyboard.press(`${modifier}+c`);
            assert(await selectText(body.nth(1), "result", true));
            await page.keyboard.press(`${modifier}+v`);
            assertSaved("copy and paste the full native image without editing its original", duplicated, await save(page));

            await open(page, "cut-inline-image-reopened", moved, heading);
            await body.nth(1).getByRole("img", {name: "Gauge, close-up", exact: true}).waitFor();
            assertSaved("reopen the moved inline asset and source exactly", moved, await save(page));
            await hidden();
        },
    }, {
        id: "cut-and-paste-a-protected-inline-image-with-text",
        async run(page) {
            const url = "https://example.test/gauge-settings";
            const image = `image:data:image/png;base64,${testPng}[Dial,28,20,pdfwidth=17mm,link=${url}]`;
            const selection = `*Move this* ${image} _carefully_ `;
            const first = `Before ${selection}and finish.`;
            const destination = "Use here today.";
            const original = bytes([first, destination].join("\n\n") + "\n");
            const removed = bytes(["Before and finish.", destination].join("\n\n") + "\n");
            const pasted = `Use ${selection}today.`;
            const moved = bytes(["Before and finish.", pasted].join("\n\n") + "\n");
            const duplicated = bytes([first, pasted].join("\n\n") + "\n");
            const canvas = preview(page);
            const paragraphs = canvas.locator(".paragraph p");
            const selectPhrase = partial => paragraphs.first().evaluate((paragraph, partial) => {
                paragraph.focus();
                const document = paragraph.ownerDocument;
                const range = document.createRange();
                const start = partial ? paragraph.querySelector("strong").firstChild : paragraph.firstChild;
                range.setStart(start, partial ? 2 : start.length);
                range.setEnd(paragraph.lastChild, 1);
                const selection = document.getSelection();
                selection.removeAllRanges();
                selection.addRange(range);
                return range.cloneContents().querySelectorAll("img").length;
            }, partial);
            await open(page, "cut-inline-image-with-marked-text", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            assert.equal(await selectPhrase(true), 1);
            await page.keyboard.press(`${modifier}+x`);
            const guarded = page.getByText("Cut is unavailable for this selection. You can still copy it.", {exact: true});
            await guarded.waitFor();
            assertSaved("preserve a marked span bisected by the selection", original, await save(page));

            assert.equal(await selectPhrase(false), 1);
            await page.keyboard.press(`${modifier}+x`);
            assertSaved("cut the exact image and both selected marks", removed, await save(page));
            await guarded.waitFor({state: "hidden"});
            assert(await selectText(paragraphs.nth(1), "here ", true));
            await page.keyboard.press(`${modifier}+v`);
            assertSaved("paste the full image and the exact marked phrases", moved, await save(page));
            assert.equal(await paragraphs.nth(1).locator("strong").textContent(), "Move this");
            assert.equal(await paragraphs.nth(1).locator("em").textContent(), "carefully");
            assert.equal(await paragraphs.nth(1).getByRole("img", {name: "Dial"}).getAttribute("width"), "28");
            if (publishedPdf) assert.deepEqual(pdfLinkReport(await publishedPdf(page)).urls, [url]);

            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("one Undo restores the cut state", removed, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("one Undo restores the full original marked fragment", original, await save(page));

            assert.equal(await selectPhrase(false), 1);
            await page.keyboard.press(`${modifier}+c`);
            assert(await selectText(paragraphs.nth(1), "here ", true));
            await page.keyboard.press(`${modifier}+v`);
            assertSaved("copy the image and marked text without altering the original paragraph", duplicated, await save(page));

            await open(page, "cut-image-with-marked-text-reopened", moved, heading);
            await paragraphs.nth(1).getByRole("img", {name: "Dial"}).waitFor();
            assertSaved("reopen the moved phrase exactly", moved, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "cut-and-paste-complete-sibling-blocks",
        async run(page) {
            await open(page, "cut-complete-blocks", original, heading);
            const canvas = preview(page);
            await dragBetweenText(page,
                canvas.getByText(paragraph, {exact: true}), 0,
                canvas.locator(".listingblock pre code"), "record status".length);
            assert.match(await selectedText(canvas), /Move the gauge\.[\s\S]*record status/);
            await page.keyboard.press(`${modifier}+x`);
            await canvas.locator(".listingblock").waitFor({state: "detached"});
            assertSaved("cut a complete paragraph, list, quote, and listing", cut, await save(page));

            const pasteAt = canvas.getByText(destination, {exact: true});
            assert(await selectText(pasteAt, destination, true));
            await page.keyboard.press(`${modifier}+v`);
            await canvas.locator(".listingblock pre").getByText("record status", {exact: true}).waitFor();
            const pasted = bytes([lead, blocks].join("\n\n") + "\n");
            assertSaved("paste the intact block structures as editable AsciiDoc", pasted, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the paste", cut, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the full cut as one edit", original, await save(page));

            await open(page, "cut-blocks-reopened", pasted, heading);
            assert.equal(await canvas.locator(".ulist li").count(), 2);
            await canvas.locator(".quoteblock blockquote").getByText("Finish the work.", {exact: true}).waitFor();
            assert.equal(await canvas.locator(".listingblock pre").getAttribute("contenteditable"), "true");
            assertSaved("reopen the moved list, quote and listing exactly", pasted, await save(page));
        },
    }, {
        id: "cut-entire-adjacent-paragraphs-with-mixed-line-endings",
        async run(page) {
            const first = "Move the first paragraph.";
            const middle = "Move the middle paragraph.";
            const last = "Move the last paragraph.";
            const before = `= ${heading}\r\n\r\nKeep this introduction.  \r\n\r\n`;
            const after = "Keep this closing paragraph.\n\n// Keep this comment exactly.  \r\n\r\nKeep the final paragraph.";
            const selection = [first, middle, last].join("\r\n\r\n");
            const source = Buffer.from(before + selection + "\r\n\r\n" + after);
            const remaining = Buffer.from(before + after);
            await open(page, "cut-whole-paragraphs", source, heading);
            const canvas = preview(page);
            const find = text => canvas.getByText(text, {exact: true});
            await dragBetweenText(page, find(first), 0, find(last), last.length);
            assert.equal((await selectedText(canvas)).replace(/\s/g, ""), selection.replace(/\s/g, ""));
            await page.keyboard.press(`${modifier}+x`);
            await find(middle).waitFor({state: "detached"});
            const saved = await save(page);
            assertSaved("cut all three paragraphs and leave one blank separator with neighboring bytes intact", remaining, saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            await find(middle).waitFor();
            assertSaved("one Undo restores every paragraph and its original separators", source, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await find(middle).waitFor({state: "detached"});
            assertSaved("redo the cut without changing the last line or comment", remaining, await save(page));
            await open(page, "cut-whole-paragraphs-reopened", saved, heading);
            await find("Keep this closing paragraph.").waitFor();
            assert.equal(await canvas.locator(".paragraph p").count(), 3);
            assertSaved("reopen the exact surviving paragraph bytes", remaining, await save(page));
        },
    }, {
        id: "cut-structured-blocks-between-partial-paragraphs",
        async run(page) {
            const first = "Keep this start. Move *this* text.";
            const last = "Move the finish. Keep this end.";
            const middle = [list, quote, listing].join("\n\n");
            const source = bytes([lead, first, middle, last, destination].join("\n\n") + "\n");
            const joined = "Keep this start. Keep this end.";
            const remaining = bytes([lead, joined, destination].join("\n\n") + "\n");
            const moved = bytes([lead, joined, "Move **this** text.", middle, "Move the finish."].join("\n\n") + "\n");
            await open(page, "cut-between-partial-paragraphs", source, heading);
            const canvas = preview(page);
            await dragBetweenText(page,
                canvas.getByText("Keep this start. Move this text.", { exact: true }), "Keep this start. ".length,
                canvas.getByText(last, { exact: true }), "Move the finish. ".length);
            assert.match((await selectedText(canvas)).trim(), /^Move this text\.[\s\S]*Move the finish\.$/);
            await page.keyboard.press(`${modifier}+x`);
            assertSaved("cut nested formats between the two paragraph edges", remaining, await save(page));
            await canvas.getByText(joined, { exact: true }).waitFor({ timeout: 3500 });

            assert(await selectText(canvas.getByText(destination, { exact: true }), destination, true));
            await page.keyboard.press(`${modifier}+v`);
            await canvas.getByText("Move the finish.", { exact: true }).waitFor();
            assertSaved("paste the crossing selection with its surviving styles intact", moved, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the paste", remaining, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the mixed cut in one step", source, await save(page));
            await open(page, "cut-partial-paragraphs-reopened", moved, heading);
            assert.equal(await canvas.getByText("Move this text.", { exact: true }).locator("strong").textContent(), "this");
            assertSaved("reopen the moved content", moved, await save(page));
        },
    }, {
        id: "protect-partial-blocks-and-referenced-anchors-from-cut",
        async run(page) {
            const canvas = preview(page);
            const message = page.getByText("Cut is unavailable for this selection. You can still copy it.", {exact: true});
            await open(page, "cut-protected-partial-list", original, heading);
            await dragBetweenText(page,
                canvas.getByText(paragraph, {exact: true}), 0,
                canvas.locator(".ulist li p").first(), "Check the".length);
            assert.match(await selectedText(canvas), /Move the gauge\.[\s\S]*Check the/);
            await page.keyboard.press(`${modifier}+x`);
            await message.waitFor();
            assertSaved("keep a partially selected list and its siblings", original, await save(page));

            await open(page, "cut-protected-partial-listing", original, heading);
            await dragBetweenText(page,
                canvas.getByText(paragraph, {exact: true}), 0,
                canvas.locator(".listingblock pre code"), "record".length);
            assert.match(await selectedText(canvas), /Move the gauge\.[\s\S]*record$/);
            await page.keyboard.press(`${modifier}+x`);
            await message.waitFor();
            assertSaved("keep a partially selected source listing", original, await save(page));

            const reference = "Keep link:#gauge-process[the process].";
            const anchored = bytes([reference, "[[gauge-process]]\n" + paragraph, list, destination].join("\n\n") + "\n");
            await open(page, "cut-protected-anchor", anchored, heading);
            await dragBetweenText(page,
                canvas.getByText(paragraph, {exact: true}), 0,
                canvas.locator(".ulist li p").last(), "Record the result".length);
            assert.match(await selectedText(canvas), /Move the gauge\.[\s\S]*Record the result/);
            await page.keyboard.press(`${modifier}+x`);
            await message.waitFor();
            assertSaved("keep a selection whose removal would break an incoming reference", anchored, await save(page));
            assert.equal(await canvas.getByRole("link", {name: "the process", exact: true}).getAttribute("href"), "#gauge-process");
        },
    }];
}
