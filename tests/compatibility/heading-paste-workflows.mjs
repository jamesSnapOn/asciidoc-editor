import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";
import {extractPdfText} from "./pdf-text.mjs";

export function headingPasteWorkflows({open, preview, save, assertSaved, documentBytes, selectText, dispatchPaste, publishedPdf}) {
    return [{
        id: "press-enter-and-paste-headings-at-the-end-of-a-section",
        async run(page) {
            const title = "Keep the inspection outline";
            const lead = "Read the existing instructions.";
            const outline = "== Inspection\n\n" + lead + "  \n\n";
            const following = "[#closeout]\n== Closeout\n\nKeep the closing instructions.  \n\n";
            const html = "<h1>Check the gauge</h1><p>Confirm the unit.</p>"
                + "<h2>Record the pressure</h2><p>Use the inspection sheet.</p>";
            const plain = "Check the gauge\nConfirm the unit.\nRecord the pressure\nUse the inspection sheet.";
            const fragment = "=== Check the gauge\n\nConfirm the unit.\n\n==== Record the pressure\n\nUse the inspection sheet.\n\n";
            const bytes = body => documentBytes(title, ":outlinelevels: 3\n", body, "crlf");
            const initial = bytes(outline + following);
            const expected = bytes(outline + fragment + following);
            const canvas = preview(page);
            const heading = canvas.getByRole("heading", {level: 3, name: "Check the gauge", exact: true});
            const child = canvas.getByRole("heading", {level: 4, name: "Record the pressure", exact: true});
            const closeout = canvas.getByRole("heading", {level: 2, name: "Closeout", exact: true});
            const pasteIntoNewParagraph = async source => {
                await open(page, "paste-structure-after-pressing-enter", source, title);
                assert(await selectText(canvas.getByText(lead, {exact: true}), lead, false));
                await page.keyboard.press("Enter");
                const pending = canvas.locator("[data-edit-pending-paragraph]");
                await pending.waitFor();
                assert(await pending.evaluate(element => element === element.ownerDocument.activeElement && !element.textContent.trim()));
                assertSaved("press Enter into the pending paragraph without changing existing source", source, await save(page));
                await dispatchPaste(pending, html, plain);
                await canvas.getByText("Check the gauge", {exact: true}).waitFor();
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();

            await pasteIntoNewParagraph(initial);
            assert.equal(await heading.count(), 1);
            await child.waitFor();
            assert.equal(await closeout.getAttribute("id"), "closeout");
            assertSaved("insert native sections from the pending paragraph with exact neighboring bytes", expected, await save(page));
            await undo();
            assertSaved("undo the one native paste", initial, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo the appended relative sections", expected, await save(page));
            await open(page, "reopen-heading-paste-after-enter", expected, title);
            await child.waitFor();
            assertSaved("reopen the native structure and the original next section", expected, await save(page));
            if (publishedPdf) {
                const pdf = await publishedPdf(page);
                const printed = extractPdfText(pdf).replace(/\s+/g, " ");
                assert.match(printed, /Read the existing instructions\. Check the gauge Confirm the unit\. Record the pressure Use the inspection sheet\./);
                assert.match(printed, /Closeout Keep the closing instructions\./);
                if (process.env.PDF_GEOMETRY_PYTHON) {
                    const outline = reportOutline(pdf);
                    assert.deepEqual(findBranch(outline, "Inspection"), [["Check the gauge", [["Record the pressure", []]]]]);
                    assert.deepEqual(findBranch(outline, "Closeout"), []);
                }
            }

            const retained = "Keep the previously authored instructions in Inspection.";
            const needsFallback = bytes(outline + retained + "\n\n" + following);
            await pasteIntoNewParagraph(needsFallback);
            assert.equal(await heading.count(), 0);
            const owner = await canvas.getByText(retained, {exact: true}).evaluate(element =>
                element.closest(".sect1").querySelector(":scope > h2").textContent);
            assert.equal(owner, "Inspection");
            await page.getByRole("status").getByText("Paste at the end of a section to keep the heading structure.", {exact: true}).waitFor();
            const formatted = "Check the gauge\n\nConfirm the unit.\n\nRecord the pressure\n\nUse the inspection sheet.\n\n";
            assertSaved("keep the additional existing paragraph under its original heading", bytes(outline + formatted + retained + "\n\n" + following), await save(page));
            await undo();
            assertSaved("undo the protected formatted paste", needsFallback, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "paste-editable-sections-into-a-new-book",
        async run(page) {
            const title = "Calibration field guide";
            const author = "Alex Writer";
            const header = `= ${title}\n:author: ${author}\n:doctype: book\n`;
            const initial = Buffer.from(header);
            const html = "<h1>Check the <strong>dial</strong></h1><p>Confirm the equipment is ready.</p>"
                + "<h3>Read the value</h3><p>Use the calibrated gauge.</p>"
                + "<h1>Log the result</h1><p>Keep the original record.</p>";
            const plain = "Check the dial\nConfirm the equipment is ready.\nRead the value\nUse the calibrated gauge.\nLog the result\nKeep the original record.";
            const fragment = "== Check the **dial**\n\nConfirm the equipment is ready.\n\n=== Read the value\n\n"
                + "Use the calibrated gauge.\n\n== Log the result\n\nKeep the original record.\n";
            const expected = Buffer.from(header + "\n" + fragment);
            const canvas = preview(page);
            const documentTitle = canvas.getByRole("heading", {level: 1, name: title, exact: true});
            const chapter = canvas.getByRole("heading", {level: 2, name: "Check the dial", exact: true});
            const subsection = canvas.getByRole("heading", {level: 3, name: "Read the value", exact: true});
            await page.getByRole("button", {name: "New document", exact: true}).click();
            const settings = page.getByRole("form", {name: "Document settings", exact: true});
            await settings.getByRole("combobox", {name: "Template", exact: true}).selectOption({label: "Book"});
            await settings.getByRole("textbox", {name: "Title", exact: true}).fill(title);
            await settings.getByRole("textbox", {name: "Author", exact: true}).fill(author);
            await settings.getByRole("button", {name: "Create document", exact: true}).click();
            await documentTitle.waitFor();
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            const pending = canvas.locator("[data-edit-pending-paragraph]");
            await pending.waitFor();
            assert(await pending.evaluate(element => element === element.ownerDocument.activeElement));
            assertSaved("save the empty Book with its exact title and byline", initial, await save(page));
            await dispatchPaste(pending, html, plain);
            await canvas.getByText("Check the dial", {exact: true}).waitFor();
            assert.equal(await chapter.count(), 1);
            await subsection.waitFor();
            await canvas.getByRole("heading", {level: 2, name: "Log the result", exact: true}).waitFor();
            assert.equal(await chapter.locator("strong").textContent(), "dial");
            assertSaved("paste the first native book sections without changing its header", expected, await save(page, `${title}.adoc`));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the full native paste and keep the new Book settings", initial, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo the first book sections", expected, await save(page));
            await open(page, "reopen-an-initial-book-paste", expected, title);
            await subsection.waitFor();
            assert(await selectText(subsection, "value", true));
            await page.keyboard.insertText("pressure");
            await canvas.getByRole("heading", {level: 3, name: "Read the pressure", exact: true}).waitFor();
            assertSaved("edit the reopened subsection without changing the saved byline", Buffer.from(expected.toString().replace("Read the value", "Read the pressure")), await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (publishedPdf) {
                const pdf = await publishedPdf(page);
                const text = extractPdfText(pdf).replace(/\s+/g, " ");
                assert(text.includes(title));
                assert(text.includes(author));
                assert.match(text, /Check the dial Confirm the equipment is ready\. Read the pressure Use the calibrated gauge\./);
                assert.match(text, /Log the result Keep the original record\./);
                if (process.env.PDF_GEOMETRY_PYTHON) {
                    const outline = reportOutline(pdf);
                    assert.deepEqual(findBranch(outline, "Check the dial"), [["Read the pressure", []]]);
                    assert.deepEqual(findBranch(outline, "Log the result"), []);
                }
            }
        },
    }, {
        id: "paste-editable-headings-into-an-existing-section",
        async run(page) {
            const title = "Workshop procedure";
            const placeholder = "Paste the procedure here.";
            const body = "== Commissioning\n\nRead this before beginning.  \n\n" + placeholder
                + "\n\n[#safety]\n== Safety\n\nRetain this note.  \n\n";
            const html = '<article><h2 id="foreign-anchor">Calibrate the <strong>system</strong></h2><p>Set the digital gauge.</p>'
                + '<h4>Verify the response</h4><p>Record the <em>initial</em> value.</p>'
                + '<h2>Log the reading</h2><p>Complete the inspection.</p></article>';
            const text = "Calibrate the system\nSet the digital gauge.\nVerify the response\nRecord the initial value.\nLog the reading\nComplete the inspection.";
            const pasted = "=== Calibrate the **system**\n\nSet the digital gauge.\n\n==== Verify the response\n\n"
                + "Record the __initial__ value.\n\n=== Log the reading\n\nComplete the inspection.";
            const bytes = fragment => documentBytes(title, ":outlinelevels: 3\n", body.replace(placeholder, fragment), "crlf");
            const original = bytes(placeholder);
            const inserted = bytes(pasted);
            const canvas = preview(page);
            const heading = canvas.getByRole("heading", {level: 3, name: "Calibrate the system", exact: true});
            const child = canvas.getByRole("heading", {level: 4, name: "Verify the response", exact: true});
            const peer = canvas.getByRole("heading", {level: 3, name: "Log the reading", exact: true});

            await open(page, "paste-native-headings-under-section", original, title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            const destination = canvas.getByText(placeholder, {exact: true});
            assert(await selectText(destination, placeholder, true));
            await dispatchPaste(destination, html, text);
            await heading.waitFor({timeout: 5000});
            assert.equal(await heading.locator("strong").textContent(), "system");
            await child.waitFor();
            await peer.waitFor();
            assert.equal(await canvas.locator("#foreign-anchor").count(), 0);
            assert.equal(await canvas.getByRole("heading", {level: 2, name: "Safety", exact: true}).getAttribute("id"), "safety");
            assertSaved("paste a relative section outline and preserve the surrounding source", inserted, await save(page));

            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire outline paste in one operation", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo the relative section outline", inserted, await save(page));
            await open(page, "reopen-native-pasted-headings", inserted, title);
            await child.waitFor();
            assert(await selectText(child, "response", true));
            await page.keyboard.insertText("readings");
            await canvas.getByRole("heading", {level: 4, name: "Verify the readings", exact: true}).waitFor();
            assertSaved("edit a reopened native heading without changing its level", bytes(pasted.replace("response", "readings")), await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);

            if (publishedPdf) {
                const pdf = await publishedPdf(page);
                const text = extractPdfText(pdf).replace(/\s+/g, " ");
                assert.match(text, /Calibrate the system Set the digital gauge\. Verify the readings Record the initial value\. Log the reading Complete the inspection\. Safety Retain this note\./);
                if (process.env.PDF_GEOMETRY_PYTHON) {
                    const outline = reportOutline(pdf);
                    const commissioning = findBranch(outline, "Commissioning");
                    assert.deepEqual(commissioning, [
                        ["Calibrate the system", [["Verify the readings", []]]],
                        ["Log the reading", []],
                    ]);
                    assert(findBranch(outline, "Safety"));
                }
            }
        },
    }, {
        id: "avoid-moving-existing-content-into-pasted-headings",
        async run(page) {
            const title = "Retain inspection structure";
            const placeholder = "Paste the instructions here.";
            const body = "== Inspection\n\n" + placeholder + "\n\nKeep this existing paragraph in Inspection.\n\n== Closeout\n\nSave the record.  \n";
            const bytes = fragment => documentBytes(title, "", body.replace(placeholder, fragment), "crlf");
            const original = bytes(placeholder);
            const expected = bytes("Check **pressure**\n\nUse the gauge.");
            const canvas = preview(page);
            await open(page, "guard-existing-blocks-after-heading-paste", original, title);
            const destination = canvas.getByText(placeholder, {exact: true});
            assert(await selectText(destination, placeholder, true));
            await dispatchPaste(destination, "<h2>Check <strong>pressure</strong></h2><p>Use the gauge.</p>", "Check pressure\nUse the gauge.");
            await canvas.locator("p").filter({hasText: "Check pressure"}).waitFor();
            assert.equal(await canvas.getByRole("heading", {name: "Check pressure", exact: true}).count(), 0);
            await page.getByRole("status").getByText("Paste at the end of a section to keep the heading structure.", {exact: true}).waitFor();
            assertSaved("keep the pasted words without moving the following paragraph into a new section", expected, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the visible paste fallback", original, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "keep-conditional-content-in-its-section-on-heading-paste",
        async run(page) {
            const title = "Inspection with training notes";
            const placeholder = "Paste the procedure here.";
            const closeout = "Paste a closeout procedure here.";
            const optional = "Keep the training note in Inspection.";
            const body = "== Inspection\n\n" + placeholder + "\n\n"
                + "ifdef::training[]\n" + optional + "  \nendif::training[]\n\n"
                + "== Closeout\n\n" + closeout + "\n";
            const bytes = text => documentBytes(title, ":outlinelevels: 3\n", text, "crlf");
            const original = bytes(body);
            const fallback = bytes(body.replace(placeholder, "Check **pressure**\n\nUse the gauge."));
            const native = bytes(body.replace(closeout, "=== Check **pressure**\n\nUse the gauge."));
            const html = "<h2>Check <strong>pressure</strong></h2><p>Use the gauge.</p>";
            const plain = "Check pressure\nUse the gauge.";
            const canvas = preview(page);
            const training = canvas.getByText(optional, {exact: true});
            const heading = canvas.getByRole("heading", {name: "Check pressure", exact: true});
            const pasteAt = async label => {
                const paragraph = canvas.getByText(label, {exact: true});
                assert(await selectText(paragraph, label, true));
                await dispatchPaste(paragraph, html, plain);
            };
            const showTraining = async () => {
                await chooseCommand(page, "review", "Preview variant…");
                const variant = page.getByRole("form", {name: "Preview variant", exact: true});
                await variant.getByLabel("training preview setting").selectOption("set");
                await variant.getByRole("button", {name: "Apply preview settings", exact: true}).click();
                await training.waitFor();
                const owner = await training.evaluate(element =>
                    element.closest(".sect1").querySelector(":scope > h2").textContent);
                assert.equal(owner, "Inspection");
                assert.equal(await training.locator("xpath=ancestor::div[contains(@class, 'sect2')]").count(), 0);
            };

            await open(page, "heading-paste-before-hidden-training", original, title);
            await training.waitFor({state: "detached"});
            await pasteAt(placeholder);
            await canvas.getByText("Check pressure", {exact: true}).waitFor();
            assert.equal(await heading.count(), 0);
            await page.getByRole("status").getByText("Paste at the end of a section to keep the heading structure.", {exact: true}).waitFor();
            await showTraining();
            assertSaved("conditional directives and their authored body survive the paste", fallback, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the fallback without changing the branch", original, await save(page));

            await pasteAt(closeout);
            await heading.waitFor();
            assertSaved("paste the same structure at the independent section end", native, await save(page));
            await open(page, "heading-paste-previews-both-variants", native, title);
            await showTraining();
            assertSaved("changing preview variants leaves file bytes intact", native, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);

            if (publishedPdf) {
                const pdf = await publishedPdf(page);
                assert.match(extractPdfText(pdf).replace(/\s+/g, " "), /Inspection Paste the procedure here\. Keep the training note in Inspection\. Closeout Check pressure Use the gauge\./);
                if (process.env.PDF_GEOMETRY_PYTHON) {
                    const outline = reportOutline(pdf);
                    assert.deepEqual(findBranch(outline, "Inspection"), []);
                    assert.deepEqual(findBranch(outline, "Closeout"), [["Check pressure", []]]);
                }
            }
        },
    }];
}

function findBranch(nodes, title) {
    for (const [label, children] of nodes) {
        if (label === title) return children;
        const found = findBranch(children, title);
        if (found) return found;
    }
}

function reportOutline(pdf) {
    const script = `
import io, json, sys
from pypdf import PdfReader

def branches(outline):
    output = []
    for item in outline:
        if isinstance(item, list):
            output[-1][1] = branches(item)
        else:
            output.append([item.title, []])
    return output

pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
print(json.dumps(branches(pdf.outline)))`;
    return JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", script], {input: pdf, encoding: "utf8"}));
}
