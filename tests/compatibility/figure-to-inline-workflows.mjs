import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";

const preceding = "Move to end of previous paragraph";
const following = "Move to start of next paragraph";

async function openFigure(page, canvas, image) {
    await image.hover();
    await canvas.getByRole("button", { name: "Edit image", exact: true }).click();
    const form = page.getByRole("form", { name: "Edit image", exact: true });
    await form.waitFor();
    return form;
}

async function placeCaretAt(locator, offset) {
    await locator.scrollIntoViewIfNeeded();
    const point = await locator.evaluate((element, offset) => {
        const text = element.firstChild;
        const glyph = element.ownerDocument.createRange();
        glyph.setStart(text, offset);
        glyph.setEnd(text, offset + 1);
        const letter = glyph.getBoundingClientRect();
        const box = element.getBoundingClientRect();
        return { x: letter.left - box.left + letter.width / 4, y: letter.top - box.top + letter.height / 2 };
    }, offset);
    await locator.click({ position: point });
    assert.equal(await locator.evaluate((element) => {
        const selection = element.ownerDocument.getSelection();
        return selection?.focusNode === element.firstChild ? selection.focusOffset : null;
    }), offset);
}

export function imageGeometry(pdf, dimensions, textStart = "Compare ", anchorId = "") {
    const script = `
import io, json, sys
from pypdf import PdfReader
doc = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
width, height = map(int, sys.argv[1:3])
text_start = sys.argv[3]
anchor_id = sys.argv[4]
link_count = 0
images = []
words = []
def combine(parent, child):
    a, b, c, d, x, y = parent
    j, k, l, m, n, o = map(float, child)
    return (a*j+c*k, b*j+d*k, a*l+c*m, b*l+d*m, a*n+c*o+x, b*n+d*o+y)
for index, page in enumerate(doc.pages):
    link_count += sum(annotation.get_object().get('/Dest') == anchor_id for annotation in page.get('/Annots', []))
    resources = page.get("/Resources", {}).get("/XObject", {})
    transform = (1, 0, 0, 1, 0, 0)
    stack = []
    for operands, operator in page.get_contents().operations:
        if operator == b"q":
            stack.append(transform)
        elif operator == b"Q":
            transform = stack.pop()
        elif operator == b"cm":
            transform = combine(transform, operands)
        elif operator == b"Do":
            asset = resources[operands[0]].get_object()
            if asset.get("/Subtype") == "/Image" and (asset.get("/Width"), asset.get("/Height")) == (width, height):
                a, b, c, d, x, y = transform
                points = [(x, y), (x+a, y+b), (x+c, y+d), (x+a+c, y+b+d)]
                xs, ys = zip(*points)
                images.append((index, (min(xs), min(ys), max(xs), max(ys))))
    def collect_text(text, matrix, text_matrix, font, font_size):
        if text.strip().startswith(text_start):
            words.append((index, combine(matrix, text_matrix)[4:]))
    page.extract_text(visitor_text=collect_text)
target = doc.named_destinations.get(anchor_id)
anchor = [doc.get_destination_page_number(target), float(target.top)] if target else None
print(json.dumps({"images": images, "words": words, "anchor": anchor, "links": link_count}))
`;
    return JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", script, ...dimensions, textStart, anchorId], {input: pdf, encoding: "utf8"}));
}

export function figureToInlineWorkflows({open, preview, save, documentBytes, assertSaved, testPng, publishedPages, publishedPdf}) {
    return [{
        id: "named-figure-caption-canvas-parity",
        async run(page) {
            const title = "Figure caption positions";
            const asset = `data:image/png;base64,${testPng}`;
            const caption = "Finished *calibration*, approved.";
            const revisedCaption = "Revised *calibration*, approved.";
            const figureFields = "Dial,32,24,pdfwidth=9mm,role=detail";
            const heading = "[[gauge]]";
            const figure = `${heading}\nimage::${asset}[${figureFields}, title = "${caption}"]`;
            const next = `[[dial]]\n.Second display\nimage::${asset}[Other,32,24]`;
            const body = `Read <<gauge>> and <<dial>>.\n\n${figure}\n\n${next}\n\n:xrefstyle: short\n\nAgain <<gauge>> and <<dial>>.\n`;
            const bytes = (text) => documentBytes(title, ":xrefstyle: full\n:figure-caption: Plate\n", text, "crlf");
            const original = bytes(body);
            const alternate = bytes(body.replace("[Dial,32,24", "[Primary dial,32,24"));
            const revised = bytes(body.replace(figure, `.${revisedCaption}\n${heading}\nimage::${asset}[${figureFields}]`));
            const canvas = preview(page);
            const gauge = canvas.locator('.imageblock[id="gauge"]');
            const figureCaption = gauge.locator(".title");
            const image = gauge.getByRole("img");
            const first = canvas.locator('.paragraph a[href="#gauge"]').first();
            const second = canvas.locator('.paragraph a[href="#dial"]').first();
            const compare = async (label) => {
                await first.getByText("calibration", {exact: true}).waitFor();
                assert.equal(await first.textContent(), `Plate 1, “${label} calibration, approved.”`);
                assert.equal(await second.textContent(), "Plate 2, “Second display”");
                assert.equal(await canvas.locator('.paragraph a[href="#gauge"]').last().textContent(), "Plate 1");
                assert.equal(await canvas.locator('.paragraph a[href="#dial"]').last().textContent(), "Plate 2");
                assert.equal(await figureCaption.textContent(), `Plate 1. ${label} calibration, approved.`);
                await figureCaption.locator("strong").getByText("calibration", {exact: true}).waitFor();
                assert.equal(await canvas.locator('.imageblock[id="dial"] .title').textContent(), "Plate 2. Second display");
                if (publishedPages) {
                    const printed = (await publishedPages(page)).join("\n");
                    for (const text of [
                        `Read Plate 1, “${label} calibration, approved.” and Plate 2, “Second display”.`,
                        `Plate 1. ${label} calibration, approved.`,
                        "Plate 2. Second display",
                        "Again Plate 1 and Plate 2.",
                    ]) {
                        assert(printed.replaceAll(/\s+/g, " ").includes(text), printed);
                    }
                }
            };
            await open(page, "macro-figure-caption-parity", original, title);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await compare("Finished");
            const expectedLine = original.toString().split("\r\n").findIndex((line) => line === heading) + 1;
            assert.equal(await gauge.getAttribute("data-source-line"), String(expectedLine));
            assertSaved("the projected title never changes untouched source", original, await save(page));
            let form = await openFigure(page, canvas, image);
            assert.equal(await form.getByLabel("Caption", {exact: true}).inputValue(), caption);
            await form.getByLabel("Description", {exact: true}).fill("Primary dial");
            await form.getByRole("button", {name: "Apply image changes", exact: true}).click();
            await form.waitFor({state: "hidden"});
            await gauge.getByRole("img", {name: "Primary dial", exact: true}).waitFor();
            assertSaved("edit the original macro's alt text and retain its named title spelling", alternate, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("one Undo restores the original named figure", original, await save(page));
            form = await openFigure(page, canvas, image);
            await form.getByText("Size, alignment, and caption", {exact: true}).click();

            await form.getByLabel("Caption", {exact: true}).fill(revisedCaption);
            await form.getByRole("button", {name: "Apply image changes", exact: true}).click();
            await form.waitFor({state: "hidden"});
            await compare("Revised");
            assertSaved("save a caption edit and retain original anchor and image fields", revised, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            await compare("Finished");
            assertSaved("undo the caption edit to exact CRLF and original title spelling", original, await save(page));
            await open(page, "macro-figure-caption-reopened", original, title);
            await compare("Finished");
        },
    }, {
        id: "move-figure-to-a-paragraph-caret",
        async run(page) {
            const title = "Gauge setup";
            const asset = `data:image/png;base64,${testPng}`;
            const figure = `image::${asset}[Dial,32,24,pdfwidth=9mm]`;
            const inline = `image:${asset}[Dial,32,24,pdfwidth=9mm]`;
            const body = `Retain the introduction.\n\n${figure}\n\n== Inspection\n\nCheck the *blue indicator* against the _reference_.\n\nRetain this note.\n`;
            const expected = body.replace(`${figure}\n\n`, "").replace("*blue indicator*", `*blue ${inline} indicator*`);
            const original = documentBytes(title, "", body, "crlf");
            const converted = documentBytes(title, "", expected, "crlf");
            const canvas = preview(page);
            const blockImage = canvas.locator(".imageblock").getByRole("img", { name: "Dial" });
            const paragraph = canvas.locator(".paragraph p").filter({ hasText: "Check the" });
            const bold = paragraph.locator("strong");
            const choose = (form) => form.getByRole("button", { name: "Choose position in text", exact: true });
            const move = (form) => form.getByRole("button", { name: "Move image here", exact: true });
            const placeCaret = () => placeCaretAt(bold, "blue ".length);
            await open(page, "figure-caret-source", original, title);
            let form = await openFigure(page, canvas, blockImage);
            await choose(form).click();
            await form.getByRole("button", { name: "Cancel", exact: true }).click();
            assertSaved("cancel the figure caret placement", original, await save(page));

            form = await openFigure(page, canvas, blockImage);
            await choose(form).click();
            await move(form).click();
            assert.match(await form.getByRole("alert").textContent(), /place the cursor/i);
            await placeCaret();
            await move(form).click();
            await form.waitFor({ state: "hidden" });
            await bold.getByRole("img", { name: "Dial" }).waitFor();
            assert.match(await bold.textContent(), /blue\s+indicator/);
            await paragraph.locator("em").getByText("reference", { exact: true }).waitFor();
            assert.equal(await blockImage.count(), 0);
            assertSaved("move the figure inside the strong phrase", converted, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the complete caret move", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("redo the complete caret move", converted, await save(page));
            await open(page, "figure-caret-reopened", converted, title);
            await bold.getByRole("img", { name: "Dial" }).waitFor();
            assert.equal(await paragraph.evaluate((element) => element.isContentEditable), true);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Check the blue\s+indicator against the reference\./);
                assert.doesNotMatch(text, /image:|\[Dial/);
            }
            if (publishedPdf && process.env.PDF_GEOMETRY_PYTHON) {
                const png = Buffer.from(testPng, "base64");
                const dimensions = [png.readUInt32BE(16), png.readUInt32BE(20)].map(String);
                const geometry = imageGeometry(await publishedPdf(page), dimensions, "blue");
                assert.equal(geometry.images.length, 1);
                const [[imagePage, bounds]] = geometry.images;
                const [[wordPage, word]] = geometry.words;
                assert.equal(imagePage, wordPage);
                assert(Math.abs(bounds[2] - bounds[0] - 25.512) < 0.1);
                assert(bounds[0] > word[0] && bounds[3] >= word[1] && bounds[1] <= word[1]);
            }

            const noIntroduction = (source) => Buffer.from(source.toString().replace("Retain the introduction.\r\n\r\n", ""));
            await open(page, "sole-preamble-figure", noIntroduction(original), title);
            form = await openFigure(page, canvas, blockImage);
            await choose(form).click();
            await placeCaret();
            await move(form).click();
            await form.waitFor({ state: "hidden" });
            assertSaved("move the figure when it was the only preamble content", noIntroduction(converted), await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "move-figure-into-adjacent-text",
        async run(page) {
            const title = "Gauge setup";
            const asset = `data:image/png;base64,${testPng}`;
            const fields = '"Dial, detail",32,24,pdfwidth=9mm,link=https://example.com/guide,window=_blank';
            const figure = `image::${asset}[${fields}]`;
            const inline = `image:${asset}[${fields}]`;
            const body = `Inspect the *housing*.\n\n${figure}\n\nCompare the *result* with the reference.\n\nRetain this note.\n`;
            const original = documentBytes(title, "", body, "crlf");
            const next = documentBytes(title, "", body.replace(`${figure}\n\nCompare`, `${inline} Compare`), "crlf");
            const previous = documentBytes(title, "", body.replace(`*housing*.\n\n${figure}\n\n`, `*housing*. ${inline}\n\n`), "crlf");
            const canvas = preview(page);
            await open(page, "figure-before-inline-move", original, title);
            const blockImage = canvas.locator(".imageblock").getByRole("img", {name: "Dial, detail"});
            const png = Buffer.from(testPng, "base64");
            const dimensions = [png.readUInt32BE(16), png.readUInt32BE(20)].map(String);
            const measure = async () => publishedPdf && process.env.PDF_GEOMETRY_PYTHON
                ? imageGeometry(await publishedPdf(page), dimensions) : undefined;
            const before = await measure();
            let form = await openFigure(page, canvas, blockImage);
            await form.getByLabel("Description", {exact: true}).press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel the figure form without relocating its image", original, await save(page));
            form = await openFigure(page, canvas, blockImage);
            await form.getByRole("button", {name: following, exact: true}).click();
            await form.waitFor({state: "hidden"});
            const destination = canvas.locator(".paragraph p").filter({hasText: "Compare"});
            const moved = destination.getByRole("img", {name: "Dial, detail"});
            await moved.waitFor();
            assert.equal(await blockImage.count(), 0);
            assert(await destination.evaluate(element => element.isContentEditable && element.ownerDocument.activeElement === element));
            await destination.locator("strong").getByText("result", {exact: true}).waitFor();
            assert.equal(await moved.getAttribute("width"), "32");
            assert.equal(await moved.getAttribute("height"), "24");
            assert.equal(await moved.evaluate(img => img.closest("a")?.getAttribute("href")), "https://example.com/guide");
            assertSaved("move the figure to the start of the chosen paragraph", next, await save(page));
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Inspect the housing\.[\s\S]*Compare the result with the reference\.[\s\S]*Retain this note\./);
                assert.doesNotMatch(text, /\[Dial, detail\]/);
            }
            const after = await measure();
            if (after) {
                assert.equal(before.images.length, 1);
                assert.equal(after.images.length, 1);
                const [[oldPage, oldBox]] = before.images;
                const [[, oldWord]] = before.words;
                const [[newPage, newBox]] = after.images;
                const [[wordPage, word]] = after.words;
                assert.equal(oldPage, newPage);
                assert.equal(newPage, wordPage);
                assert(Math.abs(newBox[2] - newBox[0] - 25.512) < 0.1);
                assert(Math.abs((oldBox[2] - oldBox[0]) - (newBox[2] - newBox[0])) < 0.1);
                assert(oldBox[1] > oldWord[1] + 1);
                assert(newBox[2] <= word[0] + 1);
                assert(newBox[3] >= word[1] && newBox[1] <= word[1]);
            }
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo figure relocation in one step", original, await save(page));
            form = await openFigure(page, canvas, blockImage);
            await form.getByRole("button", {name: preceding, exact: true}).click();
            await form.waitFor({state: "hidden"});
            await canvas.locator(".paragraph p").filter({hasText: "Inspect"}).getByRole("img", {name: "Dial, detail"}).waitFor();
            assertSaved("move the figure to the other visual destination", previous, await save(page));
            await open(page, "relocated-inline-image-reopened", next, title);
            await moved.hover();
            await canvas.getByRole("button", {name: "Edit inline element", exact: true}).click();
            const editing = page.getByRole("form", {name: "Edit inline element", exact: true});
            assert.equal(await editing.getByLabel("Description (optional)", {exact: true}).inputValue(), "Dial, detail");
            await editing.getByRole("button", {name: "Cancel", exact: true}).click();
            assertSaved("reopen the moved inline asset and its paragraph", next, await save(page));
        },
    }, {
        id: "keep-a-local-figure-anchor-when-moving-into-text",
        async run(page) {
            const title = "Gauge setup";
            const id = "calibrated-gauge";
            const asset = `data:image/png;base64,${testPng}`;
            const figure = `[[${id},Gauge reference]]\nimage::${asset}[Dial,32,24,pdfwidth=9mm]`;
            const inline = `anchor:${id}[Gauge reference]image:${asset}[Dial,32,24,pdfwidth=9mm]`;
            const body = `Read <<${id}>> and <<${id},manual label>>.\n\n<<<\n\n${figure}\n\nRetain this page's note.\n\n<<<\n\n== Inspection\n\nCheck the *blue indicator* against the _reference_.\n`;
            const updated = body.replace(`${figure}\n\n`, "").replace("*blue indicator*", `*blue ${inline} indicator*`);
            const original = documentBytes(title, ":reproducible:\n", body, "crlf");
            const expected = documentBytes(title, ":reproducible:\n", updated, "crlf");
            const canvas = preview(page);
            const blockImage = canvas.locator(".imageblock").getByRole("img", { name: "Dial" });
            const bold = canvas.locator(".paragraph p").filter({ hasText: "Check the" }).locator("strong");
            const png = Buffer.from(testPng, "base64");
            const dimensions = [png.readUInt32BE(16), png.readUInt32BE(20)].map(String);
            const measure = async () => publishedPdf && process.env.PDF_GEOMETRY_PYTHON
                ? imageGeometry(await publishedPdf(page), dimensions, "blue", id) : undefined;
            const checkLabels = async () => {
                for (const name of ["Gauge reference", "manual label"]) {
                    assert.equal(await canvas.getByRole("link", { name, exact: true }).getAttribute("href"), `#${id}`);
                }
            };

            await open(page, "anchored-block-figure", original, title);
            await checkLabels();
            const before = await measure();
            let form = await openFigure(page, canvas, blockImage);
            await form.getByRole("button", { name: "Choose position in text", exact: true }).click();
            await placeCaretAt(bold, "blue ".length);
            await form.getByRole("button", { name: "Move image here", exact: true }).click();
            await form.waitFor({ state: "hidden" });
            assertSaved("move the figure and its single target together", expected, await save(page));
            await bold.getByRole("img", { name: "Dial" }).waitFor();
            const anchor = bold.locator(`[id="${id}"]`);
            await anchor.waitFor({ state: "attached" });
            assert(await anchor.evaluate((element) => {
                const image = element.closest("strong").querySelector("img");
                return Boolean(element.compareDocumentPosition(image) & Node.DOCUMENT_POSITION_FOLLOWING);
            }));
            assert.equal(await canvas.locator(`[id="${id}"]`).count(), 1);
            await checkLabels();
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("restore the exact block anchor and original figure", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("restore the exact adjacent inline anchor", expected, await save(page));
            await open(page, "reopened-inline-figure-anchor", expected, title);
            await checkLabels();
            assert.equal(await page.locator("textarea.source").isVisible(), false);

            const after = await measure();
            if (after) {
                assert.equal(before.anchor[0], 1);
                assert.equal(after.anchor[0], 2);
                assert.equal(before.links, 2);
                assert.equal(after.links, 2);
                const [[page, bounds]] = after.images;
                assert.equal(page, after.anchor[0]);
                assert(after.anchor[1] >= bounds[1] - 2 && after.anchor[1] <= bounds[3] + 2);
            }

            const withoutAnchor = Buffer.from(original.toString().replace(`[[${id},Gauge reference]]\r\n`, ""));
            await open(page, "create-figure-anchor-visually", withoutAnchor, title);
            form = await openFigure(page, canvas, blockImage);
            await form.getByText("Size, alignment, and caption", { exact: true }).click();
            await form.getByLabel("Figure anchor", { exact: true }).fill(id);
            await form.getByRole("button", { name: "Apply image changes", exact: true }).click();
            await form.waitFor({ state: "hidden" });
            const writerAnchor = Buffer.from(original.toString().replace(`[[${id},Gauge reference]]`, `[id="${id}"]`));
            assertSaved("create the anchor in Edit image", writerAnchor, await save(page));
            form = await openFigure(page, canvas, blockImage);
            await form.getByRole("button", { name: "Choose position in text", exact: true }).click();
            await placeCaretAt(bold, "blue ".length);
            await form.getByRole("button", { name: "Move image here", exact: true }).click();
            await form.waitFor({ state: "hidden" });
            const writerMove = Buffer.from(expected.toString().replace(`anchor:${id}[Gauge reference]`, `anchor:${id}[]`));
            assertSaved("keep the editor-generated anchor", writerMove, await save(page));
            assert.equal(await canvas.getByRole("link", { name: `[${id}]`, exact: true }).getAttribute("href"), `#${id}`);
            assert.equal(await canvas.locator(`[id="${id}"]`).count(), 1);
        },
    }, {
        id: "move-captioned-figure-and-keep-editable-caption",
        async run(page) {
            const title = "Calibration guide";
            const asset = `data:image/png;base64,${testPng}`;
            const label = "Calibration point";
            const id = "calibrated-dial";
            const signature = `[[${id},${label}]]`;
            const caption = "Live *calibration* detail.  ";
            const macro = `image::${asset}[Dial,32,24,pdfwidth=9mm]`;
            const inline = `anchor:${id}[${label}]image:${asset}[Dial,32,24,pdfwidth=9mm]`;
            const body = `See <<${id}>> or xref:${id}[this dial].\n\n${signature}\n.${caption}\n${macro}\n\n<<<\n\nInspect the *blue indicator*.\n\n.Second display\nimage::${asset}[Other,32,24,pdfwidth=12mm]\n`;
            const original = documentBytes(title, ":xrefstyle: full\n", body, "crlf");
            const expected = documentBytes(title, ":xrefstyle: full\n", body
                .replace(`${signature}\n.${caption}\n${macro}`, caption)
                .replace("*blue indicator*", `*blue ${inline} indicator*`), "crlf");
            const canvas = preview(page);
            const figure = canvas.locator(".imageblock").getByRole("img", { name: "Dial", exact: true });
            const destination = canvas.locator(".paragraph p").filter({ hasText: "Inspect the" });
            const text = canvas.locator(".paragraph p").filter({ hasText: /Live cali\w+ detail\./ });
            const keep = form => form.getByRole("checkbox", { name: "Keep caption as paragraph", exact: true });
            const verifyLinks = async () => {
                for (const name of [label, "this dial"]) {
                    assert.equal(await canvas.getByRole("link", { name, exact: true }).getAttribute("href"), `#${id}`);
                }
                assert.equal(await canvas.locator(`[id="${id}"]`).count(), 1);
                assert.equal(await destination.locator(`[id="${id}"]`).count(), 1);
            };
            const verifyPdf = async (before) => {
                if (publishedPages) {
                    const pages = await publishedPages(page);
                    assert.match(pages[0], /See Calibration point or this dial\./);
                    assert.match(pages[0], /Live calibration detail\./);
                    assert.equal(pages[0].includes("Figure 1. Live calibration detail."), before);
                    assert.match(pages[1], before ? /Figure 2\. Second display/ : /Figure 1\. Second display/);
                }
                if (publishedPdf && process.env.PDF_GEOMETRY_PYTHON) {
                    const png = Buffer.from(testPng, "base64");
                    const dims = [png.readUInt32BE(16), png.readUInt32BE(20)].map(String);
                    const geometry = imageGeometry(await publishedPdf(page), dims, "blue", id);
                    assert.equal(geometry.links, 2);
                    assert.equal(geometry.anchor[0], before ? 0 : 1);
                    assert.equal(geometry.images.length, 2);
                    const [imagePage, bounds] = geometry.images.find(([, bounds]) =>
                        Math.abs(bounds[2] - bounds[0] - 25.512) < .1);
                    assert.equal(imagePage, geometry.anchor[0]);
                    if (!before) {
                        const [[wordPage, word]] = geometry.words;
                        assert.equal(imagePage, wordPage);
                        assert.ok(bounds[0] > word[0] && bounds[3] >= word[1] && bounds[1] <= word[1]);
                    }
                }
            };

            await open(page, "captioned-figure", original, title);
            await verifyPdf(true);
            let form = await openFigure(page, canvas, figure);
            assert.equal(await keep(form).isChecked(), false);
            await keep(form).check();
            await form.getByText(/other figures may be renumbered/i).waitFor();
            await keep(form).press("Escape");
            await form.waitFor({ state: "hidden" });
            assertSaved("cancel captioned image conversion", original, await save(page));

            form = await openFigure(page, canvas, figure);
            assert.equal(await keep(form).isChecked(), false);
            await keep(form).check();
            await form.getByRole("button", { name: "Choose position in text", exact: true }).click();
            await placeCaretAt(destination.locator("strong"), "blue ".length);
            await form.getByRole("button", { name: "Move image here", exact: true }).click();
            try {
                await form.waitFor({ state: "hidden" });
            } catch (error) {
                const details = await form.getByRole("alert").allTextContents();
                if (details.length) throw new Error(details.join("\n"), { cause: error });
                throw error;
            }
            await destination.locator("strong").getByRole("img", { name: "Dial", exact: true }).waitFor();
            assert.equal(await text.evaluate(el => el.isContentEditable), true);
            await text.locator("strong").getByText("calibration", { exact: true }).waitFor();
            await verifyLinks();
            assertSaved("keep caption, formatting, and fixed references when moving inline", expected, await save(page));
            await verifyPdf(false);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the image move and paragraph conversion together", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("redo caption and image placement", expected, await save(page));
            await open(page, "captioned-figure-move-reopened", expected, title);
            await placeCaretAt(text.locator("strong"), "cali".length);
            await page.keyboard.insertText("X");
            assertSaved("edit the rescued caption directly",
                Buffer.from(expected.toString().replace("*calibration*", "*caliXbration*")), await save(page));
            assert.equal(await text.evaluate(element => {
                const selection = element.ownerDocument.getSelection();
                return element.ownerDocument.hasFocus()
                    && selection?.focusNode === element.querySelector("strong").firstChild
                    && selection.focusOffset === "caliX".length;
            }), true, "Saving preserves the caption's active caret");
            await page.keyboard.insertText("Y");
            assertSaved("preserve the same caption padding across another edit",
                Buffer.from(expected.toString().replace("*calibration*", "*caliXYbration*")), await save(page));
            if (publishedPages) {
                assert.match((await publishedPages(page))[0], /Live caliXYbration detail\./);
            }
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "edit-and-preserve-shared-figure-numbering",
        async run(page) {
            const title = "Illustration numbering";
            const asset = `data:image/png;base64,${testPng}`;
            const prefix = 'caption="Plate {counter:plate}. "';
            const start = `.First figure\nimage::${asset}[Top,32,24,${prefix}]`;
            const middle = `.Gauge detail\nimage::${asset}[Dial,32,24]`;
            const end = `.Last figure\nimage::${asset}[Bottom,32,24,${prefix}]`;
            const body = `${start}\n\n${middle}\n\nReview it.\n\n${end}\n`;
            const bytes = text => documentBytes(title, "", text, "crlf");
            const original = bytes(body);
            const numbered = bytes(body.replace(middle, middle.replace("24]", `24,${prefix}]`)));
            const moved = bytes(body.replace(middle, `[${prefix}]\nGauge detail`)
                .replace("Review it.", `image:${asset}[Dial,32,24] Review it.`));
            const canvas = preview(page);
            const image = canvas.locator(".imageblock").getByRole("img", {name: "Dial", exact: true});
            const form = page.getByRole("form", {name: "Edit image", exact: true});
            const field = name => form.getByLabel(name, {exact: true});
            const begin = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await openFigure(page, canvas, image);
                await form.getByText("Size, alignment, and caption", {exact: true}).click();
            };
            const number = async () => {
                await begin();
                await field("Custom caption prefix").check();
                await field("Caption prefix").fill("Plate ");
                await field("Number this caption").check();
                await field("Caption sequence").fill("plate");
            };
            const close = async () => {
                await page.keyboard.press("Escape");
                await form.waitFor({state: "hidden"});
            };
            const verify = async kept => {
                for (const [position, label] of [[0, "Plate 1. First figure"], [kept ? 2 : 1, "Plate 3. Last figure"]]) {
                    assert.equal(await canvas.locator(".imageblock .title").nth(position).innerText(), label);
                }
                if (publishedPages) {
                    const print = (await publishedPages(page)).join(" ");
                    assert.match(print, /Plate 1\. First figure/);
                    assert.match(print, /Plate 3\. Last figure/);
                    assert.equal(print.includes("Plate 2. Gauge detail"), kept);
                }
            };

            await open(page, "shared-caption-counter", original, title);
            await number();
            await field("Starting number or letter").fill("A");
            await close();
            assertSaved("cancel creating a numbered caption", original, await save(page));
            await number();
            await form.getByRole("button", {name: "Apply image changes", exact: true}).click();
            await form.waitFor({state: "hidden"});
            assertSaved("join the existing live illustration sequence", numbered, await save(page));
            await verify(true);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo numbering only one caption", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo the live numbering", numbered, await save(page));
            await open(page, "shared-caption-counter-reopened", numbered, title);
            await begin();
            assert.equal(await field("Caption prefix").inputValue(), "Plate ");
            assert.equal(await field("Caption sequence").inputValue(), "plate");
            assert.equal(await field("After the number").inputValue(), ". ");
            await form.getByRole("checkbox", {name: "Keep caption as paragraph", exact: true}).check();
            await form.getByText(/shared numbering continues/i).waitFor();
            await form.getByRole("button", {name: following, exact: true}).click();
            await form.waitFor({state: "hidden"});
            assertSaved("keep the counter in metadata while moving the image into text", moved, await save(page));
            await verify(false);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("restore the figure with the same counter", numbered, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("restore the caption paragraph", moved, await save(page));
            await open(page, "moved-counter-reopened", moved, title);
            await verify(false);
            const caption = canvas.locator(".paragraph p").filter({hasText: "Gauge detail"});
            await placeCaretAt(caption, "Gauge ".length);
            await page.keyboard.insertText("face ");
            assertSaved("edit the preserved paragraph without losing its sequence",
                Buffer.from(moved.toString().replace("Gauge detail", "Gauge face detail")), await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "move-figure-with-custom-caption-prefix-into-text",
        async run(page) {
            const title = "Custom figure label";
            const asset = `data:image/png;base64,${testPng}`;
            const caption = "Compare the *first dial*.  ";
            const destination = "Check the colored indicator.";
            const common = `image::${asset}[Dial,32,24,pdfwidth=9mm`;
            const next = `.Second gauge\nimage::${asset}[Other,32,24]`;
            const canvas = preview(page);
            for (const [prefix, labeled] of [
                ['[caption="Plate: "]\n', `${common}]`],
                ["", `${common}, caption = 'Plate: ']`],
            ]) {
                const original = documentBytes(title, "", `.${caption}\n${prefix}${labeled}\n\n${destination}\n\n${next}\n`, "crlf");
                const revised = documentBytes(title, "", `${caption}\n\nimage:${asset}[Dial,32,24,pdfwidth=9mm] ${destination}\n\n${next}\n`, "crlf");
                await open(page, "move-custom-caption", original, title);
                if (publishedPages) {
                    assert.match((await publishedPages(page))[0], /Plate: Compare the first dial\./);
                }
                let form = await openFigure(page, canvas, canvas.locator(".imageblock").getByRole("img", { name: "Dial", exact: true }));
                const keep = form.getByRole("checkbox", { name: "Keep caption as paragraph", exact: true });
                await keep.check();
                await keep.press("Escape");
                assertSaved("cancel the figure move without changing its custom caption", original, await save(page));

                form = await openFigure(page, canvas, canvas.locator(".imageblock").getByRole("img", { name: "Dial", exact: true }));
                await form.getByRole("checkbox", { name: "Keep caption as paragraph", exact: true }).check();
                await form.getByRole("button", { name: following, exact: true }).click();
                try {
                    await form.waitFor({ state: "hidden", timeout: 3500 });
                } catch (error) {
                    throw new Error((await form.getByRole("alert").allTextContents()).join("\n") || error.message, { cause: error });
                }
                const kept = canvas.locator(".paragraph p").getByText("first dial", { exact: true });
                assert.equal(await kept.evaluate(element => element.isContentEditable), true);
                await canvas.locator(".paragraph p").getByRole("img", { name: "Dial", exact: true }).waitFor();
                assertSaved("keep the caption text and remove only its figure formatting", revised, await save(page));
                if (publishedPages) {
                    const [printed] = await publishedPages(page);
                    assert.match(printed, /Compare the first dial\.[\s\S]*Check the colored indicator\.[\s\S]*Figure 1\. Second gauge/);
                    assert.doesNotMatch(printed, /Plate:/);
                }
                await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
                assertSaved("undo the image move and restore its custom caption", original, await save(page));
                await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
                await open(page, "custom-caption-move-reopened", revised, title);
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assertSaved("reopen the inline figure and the editable caption", revised, await save(page));
            }
        },
    }, {
        id: "move-figure-with-a-named-caption-into-text",
        async run(page) {
            const title = "Named gauge caption";
            const asset = `data:image/png;base64,${testPng}`;
            const caption = "Finished *calibration*, approved.";
            const destination = "Review the reading.";
            const id = "accepted-gauge";
            const label = "Accepted gauge";
            const common = "Dial,32,24,pdfwidth=9mm,role=detail";
            const next = `.Second display\nimage::${asset}[Other,32,24]`;
            const canvas = preview(page);
            const figure = canvas.locator(".imageblock").getByRole("img", {name: "Dial", exact: true});
            const paragraph = canvas.locator(".paragraph p").filter({hasText: "Review the reading."});
            const keep = (form) => form.getByRole("checkbox", {name: "Keep caption as paragraph", exact: true});
            for (const [type, block] of [
                ["macro", `image::${asset}[${common}, title = "${caption}"]`],
                ["block", `[title = '${caption}']\nimage::${asset}[${common}]`],
            ]) {
                const recorded = `[[${id},${label}]]\n${block}`;
                const body = `See <<${id}>> or xref:${id}[this dial].\n\n${recorded}\n\n${destination}\n\n${next}\n`;
                const document = (text) => documentBytes(title, ":xrefstyle: full\n", text, "crlf");
                const original = document(body);
                const inline = `anchor:${id}[${label}]image:${asset}[${common}]`;
                const expected = document(body.replace(recorded, caption).replace(destination, `${inline} ${destination}`));
                await open(page, `named-figure-caption-${type}`, original, title);
                if (publishedPages) {
                    const [printed] = await publishedPages(page);
                    assert.match(printed, /Figure 1\. Finished calibration, approved\./);
                    assert.match(printed, /Figure 2\. Second display/);
                }
                let form = await openFigure(page, canvas, figure);
                assert.equal(await form.getByLabel("Caption", {exact: true}).inputValue(), caption);
                assert.equal(await keep(form).isChecked(), false);
                await keep(form).check();
                await keep(form).press("Escape");
                await form.waitFor({state: "hidden"});
                assertSaved("cancel the named caption move", original, await save(page));
                form = await openFigure(page, canvas, figure);
                await keep(form).check();
                await form.getByRole("button", {name: following, exact: true}).click();
                try {
                    await form.waitFor({state: "hidden", timeout: 3500});
                } catch (error) {
                    throw new Error((await form.getByRole("alert").allTextContents()).join("\n") || error.message, {cause: error});
                }
                await paragraph.getByRole("img", {name: "Dial", exact: true}).waitFor();
                const retained = canvas.locator(".paragraph p").filter({hasText: "Finished calibration, approved."});
                await retained.locator("strong").getByText("calibration", {exact: true}).waitFor();
                assert(await retained.evaluate((element) => element.isContentEditable));
                assert.equal(await paragraph.locator(`[id="${id}"]`).count(), 1);
                assert.equal(await canvas.getByRole("link", {name: label, exact: true}).getAttribute("href"), `#${id}`);
                assertSaved("keep the exact named caption and the remaining image fields", expected, await save(page));
                if (publishedPages) {
                    const [printed] = await publishedPages(page);
                    assert.match(printed, /See Accepted gauge or this dial\./);
                    assert.match(printed, /Finished calibration, approved\.[\s\S]*Review the reading\.[\s\S]*Figure 1\. Second display/);
                    assert.doesNotMatch(printed, /Figure \d+\. Finished calibration/);
                }
                if (publishedPdf && process.env.PDF_GEOMETRY_PYTHON) {
                    const png = Buffer.from(testPng, "base64");
                    const dims = [png.readUInt32BE(16), png.readUInt32BE(20)].map(String);
                    const geometry = imageGeometry(await publishedPdf(page), dims, "Review", id);
                    assert.equal(geometry.links, 2);
                    assert.equal(geometry.anchor[0], 0);
                    assert.equal(geometry.images.length, 2);
                }
                await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
                assertSaved("undo restores the exact authored title attribute", original, await save(page));
                await open(page, `named-figure-caption-${type}-reopened`, expected, title);
                await placeCaretAt(retained.locator("strong"), "cali".length);
                await page.keyboard.insertText("X");
                assertSaved("reopen and edit the preserved caption in Rich text",
                    Buffer.from(expected.toString().replace("*calibration*", "*caliXbration*")), await save(page));
            }
        },
    }, {
        id: "move-a-figure-with-a-formatted-anchor-and-inherited-prefix",
        async run(page) {
            const title = "Figure labels";
            const attrs = ":device: Gauge\n:prefix: Plate\n";
            const label = "*{device}* _reference_";
            const asset = `data:image/png;base64,${testPng}[Dial,32,24]`;
            const figure = `[[dial,${label}]]\n.Live reading\n[caption="{prefix}: "]\nimage::${asset}`;
            const body = `Read <<dial>>.\n\n${figure}\n\nReview it.\n`;
            const original = documentBytes(title, attrs, body, "crlf");
            const revised = documentBytes(title, attrs, body.replace(figure, "Live reading")
                .replace("Review it.", `anchor:dial[${label}]image:${asset} Review it.`), "crlf");
            const canvas = preview(page);
            const image = canvas.locator(".imageblock").getByRole("img", {name: "Dial", exact: true});
            const checkLink = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                const link = canvas.locator('a[href="#dial"]');
                assert.equal(await link.locator("strong").innerText(), "Gauge");
                assert.equal(await link.locator("em").innerText(), "reference");
                assert.equal(await canvas.locator("#dial").count(), 1);
            };
            const edit = async () => {
                const form = await openFigure(page, canvas, image);
                await form.getByRole("checkbox", {name: "Keep caption as paragraph", exact: true}).check();
                return form;
            };
            await open(page, "formatted-anchor-with-attribute", original, title);
            await checkLink();
            if (publishedPages) {
                const pdf = (await publishedPages(page)).join(" ");
                assert.match(pdf, /Read Gauge reference\./);
                assert.match(pdf, /Plate: Live reading/);
            }
            let form = await edit();
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel without replacing inherited fields", original, await save(page));
            form = await edit();
            await form.getByRole("button", {name: following, exact: true}).click();
            await form.waitFor({state: "hidden"});
            await checkLink();
            assertSaved("keep the exact formatted anchor and remove only the label", revised, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("restore the figure with the inherited prefix", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("move only the original figure", revised, await save(page));
            await open(page, "inline-formatted-anchor-reopened", revised, title);
            await checkLink();
            await canvas.locator(".paragraph").getByRole("img", {name: "Dial", exact: true}).waitFor();
            if (publishedPages) {
                const pdf = (await publishedPages(page)).join(" ");
                assert.match(pdf, /Read Gauge reference\./);
                assert.match(pdf, /Live reading/);
                assert.doesNotMatch(pdf, /Plate: Live reading/);
            }
        },
    }, {
        id: "refuse-figure-move-that-would-discard-a-caption-or-anchor",
        async run(page) {
            const title = "Gauge setup";
            const canvas = preview(page);
            const asset = `data:image/png;base64,${testPng}`;
            for (const [metadata, message] of [
                [".Gauge scale\n", /caption/i],
                ["[#calibrated-gauge.highlight]\n", /anchor/i],
            ]) {
                const body = `Read the notes.\n\n${metadata}image::${asset}[Dial]\n\nCompare the result.\n`;
                const original = documentBytes(title, "", body, "crlf");
                await open(page, "protected-figure", original, title);
                const blockImage = canvas.locator(".imageblock").getByRole("img", {name: "Dial"});
                const form = await openFigure(page, canvas, blockImage);
                await form.getByRole("button", {name: following, exact: true}).click();
                assert.match(await form.getByRole("alert").innerText(), message);
                await form.getByRole("button", {name: "Cancel", exact: true}).click();
                await blockImage.waitFor();
                assertSaved("keep the figure and the existing publication semantics", original, await save(page));
            }
            const numbered = documentBytes(title, ":xrefstyle: short\n",
                `See <<later-figure>>.\n\n.First gauge\nimage::${asset}[Dial]\n\nCompare the result.\n\n[[later-figure]]\n.Second gauge\nimage::${asset}[Other]\n`, "crlf");
            await open(page, "caption-move-with-dependent-numbered-link", numbered, title);
            const numberedFigure = canvas.locator(".imageblock").getByRole("img", { name: "Dial", exact: true });
            const numberedForm = await openFigure(page, canvas, numberedFigure);
            await numberedForm.getByRole("checkbox", { name: "Keep caption as paragraph", exact: true }).check();
            await numberedForm.getByRole("button", { name: following, exact: true }).click();
            assert.match(await numberedForm.getByRole("alert").innerText(), /automatic figure reference text/i);
            await numberedForm.getByRole("button", { name: "Cancel", exact: true }).click();
            await numberedFigure.waitFor();
            assertSaved("preserve a dependent numbered figure link", numbered, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);

            for (const [first, second, message] of [
                ["calibrated-gauge", "calibrated-gauge", /unique destination/i],
                ["calibrated-gauge,Calibration", "other-gauge,Calibration", /reference text/i],
            ]) {
                const duplicate = documentBytes(title, "", `Read the notes.\n\n[[${first}]]\nimage::${asset}[Dial]\n\nCompare the result.\n\n[[${second}]]\n== Existing target\n\nMore notes.\n`, "crlf");
                await open(page, `duplicate-figure-anchor-${second.split(",")[0]}`, duplicate, title);
                const figure = canvas.locator(".imageblock").getByRole("img", { name: "Dial" });
                const form = await openFigure(page, canvas, figure);
                await form.getByRole("button", { name: following, exact: true }).click();
                assert.match(await form.getByRole("alert").innerText(), message);
                await form.getByRole("button", { name: "Cancel", exact: true }).click();
                assertSaved("preserve source with a colliding anchor", duplicate, await save(page));
            }
        },
    }];
}
