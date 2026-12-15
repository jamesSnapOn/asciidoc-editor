import assert from "node:assert/strict";
import {extractPdfText} from "./pdf-text.mjs";
import { execFileSync } from "node:child_process";
import {readFileSync} from "node:fs";

const coverFixture = new URL("../fixtures/artwork-placement/cover-pages.pdf", import.meta.url);

const exactText = (text) => new RegExp(`^${text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}$`);

function coverPdfPages(pdf) {
    return JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pages = PdfReader(io.BytesIO(sys.stdin.buffer.read())).pages
print(json.dumps([[pages[i].extract_text().strip(), float(pages[i].mediabox.width),
                   float(pages[i].mediabox.height)] for i in [0, -1]]))
`], {input: pdf, encoding: "utf8"}));
}

function publishedIconArtwork(pdf) {
    return JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pages = PdfReader(io.BytesIO(sys.stdin.buffer.read())).pages
print(json.dumps({
    "images": [image.image.size for page in pages for image in page.images],
    "svgFill": any(b"0.83137 0.15294 0.21569 scn" in page.get_contents().get_data() for page in pages),
}))
`], {input: pdf, encoding: "utf8"}));
}

function publishedFontGlyphs(pdf) {
    return JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pages = PdfReader(io.BytesIO(sys.stdin.buffer.read())).pages
output = []
faces = {'Brands': 'fab', 'Solid': 'fas', 'Regular': 'far', 'fontcustom': 'fi', 'paymentfont-webfont': 'pf'}
def visit(text, current, matrix, font, size):
    family = next((face for name, face in faces.items() if font and name in str(font.get('/BaseFont'))), None)
    output.extend((family, ord(char)) for char in text if family and 0xe000 <= ord(char) <= 0xf8ff)
for page in pages:
    page.extract_text(visitor_text=visit)
print(json.dumps(output))
`], {input: pdf, encoding: "utf8"}));
}

export function publishingRunningWorkflows({open, save, assertSaved, documentBytes, testPng, publishedPdf, pdfPreview}) {
    return [{
        id: "choose-front-and-back-cover-pdf-pages",
        async run(page) {
            const heading = "Covered inspection guide";
            const path = process.env.PDF_TEST_COVER_FILE || "covers/alternate-cover.pdf";
            const front = (number) => `image:${path}[Cover art, keep="a,b", page='${number}', format=pdf]`;
            const back = (number) => `image:${path}[page=${number}, keep=metadata]`;
            const document = (first, last) => documentBytes(heading,
                `:front-cover-image: ${first}\n:back-cover-image: ${last}\n:imagesdir: unrelated\n`,
                "Record the inspection.  \n", "crlf");
            const original = document(front(1), back(2));
            const expected = document(front(2), back(3));
            const reset = document(front(2).replace(", page='2'", ""), back(3));
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const first = form.getByLabel("Front cover PDF page", {exact: true});
            const last = form.getByLabel("Back cover PDF page", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const measureCovers = async () => {
                if (!pdfPreview || !process.env.PDF_TEST_COVER_FILE || !process.env.PDF_GEOMETRY_PYTHON) return null;
                return coverPdfPages(await publishedPdf(page));
            };

            await open(page, "cover-pages", original, heading);
            await openLayout();
            assert.equal(await form.getByLabel("Front cover file", {exact: true}).inputValue(), path);
            assert.equal(await form.getByLabel("Back cover file", {exact: true}).inputValue(), path);
            assert.equal(await first.inputValue(), "1");
            assert.equal(await last.inputValue(), "2");
            await apply();
            assertSaved("the two imported selections survive a no-op apply", original, await save(page));
            const before = await measureCovers();
            if (before) assert.deepEqual(before, [["FRONT LAYOUT ONE", 420, 300], ["FRONT LAYOUT TWO", 580, 360]]);

            await openLayout();
            await first.fill("2");
            await last.fill("3");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps both imported page options", original, await save(page));
            await openLayout();
            await first.fill("0");
            assert.equal(await first.evaluate((input) => input.validity.rangeUnderflow), true);
            await first.fill("2");
            await last.fill("3");
            await apply();
            const saved = await save(page);
            assertSaved("the two page options change independently of the rest of the cover attributes", expected, saved);
            const changed = await measureCovers();
            if (changed) assert.deepEqual(changed, [["FRONT LAYOUT TWO", 580, 360], ["BACK LAYOUT THREE", 460, 315]]);
            await undo();
            assertSaved("Undo restores both exact cover attributes", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies both cover pages", expected, await save(page));

            await open(page, "cover-pages-reopened", saved, heading);
            await openLayout();
            assert.equal(await first.inputValue(), "2");
            assert.equal(await last.inputValue(), "3");
            await first.fill("");
            await apply();
            assertSaved("clearing the page number keeps the cover and its other options", reset, await save(page));
            const restored = await measureCovers();
            if (restored) assert.deepEqual(restored, [["FRONT LAYOUT ONE", 420, 300], ["BACK LAYOUT THREE", 460, 315]]);
            await undo();
            assertSaved("Undo restores the chosen front page", expected, await save(page));

            const imported = document(front(0), back(2));
            await open(page, "cover-pages-legacy-number", imported, heading);
            await openLayout();
            assert.equal(await first.inputValue(), "");
            assert.equal(await first.getAttribute("placeholder"), "Use saved page");
            await apply();
            assertSaved("an existing nonstandard option cannot block the form or be rewritten on open", imported, await save(page));
        },
    }, {
        id: "upload-embedded-front-and-back-cover-pdfs",
        async run(page) {
            const heading = "Portable inspection guide";
            const ordinary = readFileSync(coverFixture);
            const frontBytes = process.env.PDF_TEST_EMBED_COVER_FILE ? readFileSync(process.env.PDF_TEST_EMBED_COVER_FILE) : ordinary;
            if (process.env.PDF_TEST_EMBED_COVER_FILE) page.setDefaultTimeout(20000);
            const file = (buffer) => ({name: "cover-pages.pdf", mimeType: "application/pdf", buffer});
            const cover = (buffer, number) => `image:data:image/pdf;base64,${buffer.toString("base64")}[page=${number}]`;
            const document = (attrs = "") => documentBytes(heading, attrs, "Record the inspection.  \n", "crlf");
            const expected = (frontPage) => document(`:front-cover-image: ${cover(frontBytes, frontPage)}\n:back-cover-image: ${cover(ordinary, 3)}\n`);
            const original = document();
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const frontChoice = form.getByLabel("Front cover", {exact: true});
            const backChoice = form.getByLabel("Back cover", {exact: true});
            const frontUpload = form.getByRole("button", {name: "Choose front cover file…", exact: true});
            const backUpload = form.getByRole("button", {name: "Choose back cover file…", exact: true});
            const first = form.getByLabel("Front cover PDF page", {exact: true});
            const last = form.getByLabel("Back cover PDF page", {exact: true});
            const embedded = form.getByText("Embedded cover PDF", {exact: true});
            const upload = async (control, buffer) => {
                const [chooser] = await Promise.all([page.waitForEvent("filechooser"), control.click()]);
                await chooser.setFiles(file(buffer));
            };
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const close = async () => {
                await page.keyboard.press("Escape");
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const print = async () => pdfPreview && process.env.PDF_GEOMETRY_PYTHON
                ? coverPdfPages(await publishedPdf(page)) : null;

            await open(page, "upload-cover-pdfs", original, heading);
            await openLayout();
            await frontChoice.selectOption("image");
            await upload(frontUpload, Buffer.from("Text with a PDF filename"));
            await form.getByText("Choose a PDF file for the cover.", {exact: true}).waitFor();
            await upload(frontUpload, frontBytes);
            await embedded.waitFor();
            await first.fill("2");
            await close();
            assertSaved("Escape discards the cover and page selection", original, await save(page));

            await openLayout();
            await frontChoice.selectOption("image");
            await backChoice.selectOption("image");
            await upload(frontUpload, frontBytes);
            await upload(backUpload, ordinary);
            await embedded.nth(1).waitFor();
            assert.equal(await form.getByLabel("Front cover file", {exact: true}).inputValue(), "");
            assert.equal(await form.getByLabel("Back cover file", {exact: true}).inputValue(), "");
            await first.fill("2");
            await last.fill("3");
            await apply();
            const saved = await save(page);
            assertSaved("both chosen covers are embedded as portable AsciiDoc with their pages", expected(2), saved);
            const published = await print();
            if (published) assert.deepEqual(published, [["FRONT LAYOUT TWO", 580, 360], ["BACK LAYOUT THREE", 460, 315]]);
            await undo();
            assertSaved("Undo removes both added cover images", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies both cover images and numbers", expected(2), await save(page));

            await open(page, "embedded-covers-reopened", saved, heading);
            await openLayout();
            assert.equal(await embedded.count(), 2);
            assert.equal(await first.inputValue(), "2");
            assert.equal(await last.inputValue(), "3");
            await first.fill("1");
            await apply();
            assertSaved("changing one page keeps the embedded file bytes", expected(1), await save(page));
            const changed = await print();
            if (changed) assert.deepEqual(changed, [["FRONT LAYOUT ONE", 420, 300], ["BACK LAYOUT THREE", 460, 315]]);
        },
    }, {
        id: "format-raster-front-and-back-covers",
        async run(page) {
            const heading = "Artwork cover layout";
            const artwork = `image:data:image/png;base64,${testPng}`;
            const front = `${artwork}[Front art, keep="a,b", fit='none', position='top left', pdfwidth=80pt]`;
            const back = `${artwork}[Back art, fit=none, position=right bottom, pdfwidth=64pt]`;
            const document = (first, last) => documentBytes(heading,
                `:front-cover-image: ${first}\n:back-cover-image: ${last}\n`,
                "Record the cover inspection.  \n", "crlf");
            const original = document(front, back);
            const placed = front.replace("'top left'", "'right bottom'").replace("80pt", "160pt");
            const stretched = back.replace("fit=none", "fit=fill");
            const expected = document(placed, stretched);
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const position = form.getByRole("combobox", {name: "Front cover position", exact: true});
            const width = form.getByLabel("Front cover PDF width", {exact: true});
            const backFit = form.getByRole("combobox", {name: "Back cover fit", exact: true});
            const backWidth = form.getByLabel("Back cover PDF width", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
                const frontLayout = form.getByText("Front cover placement and size", {exact: true});
                assert.equal(await frontLayout.isVisible(), true, "a raster cover has a placement and size control");
                await frontLayout.click();
                await form.getByText("Back cover placement and size", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const print = async () => {
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return null;
                return JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
import pdfplumber
with pdfplumber.open(io.BytesIO(sys.stdin.buffer.read())) as pdf:
    result = []
    for page in [pdf.pages[0], pdf.pages[-1]]:
        assert len(page.images) == 1
        image = page.images[0]
        result.append([round(image[key], 2) for key in ['x0', 'top', 'width', 'height']]
                      + [round(page.width, 2), round(page.height, 2)])
print(json.dumps(result))
`], {input: await publishedPdf(page), encoding: "utf8"}));
            };
            const bottomRight = (image, width, height) => [
                Number((image[4] - width).toFixed(2)), Number((image[5] - height).toFixed(2)), width, height,
            ];

            await open(page, "raster-cover-layout", original, heading);
            await openLayout();
            assert.equal(await position.inputValue(), "left top");
            assert.equal(await width.inputValue(), "80");
            assert.equal(await backFit.inputValue(), "none");
            assert.equal(await form.getByLabel("Front cover PDF page", {exact: true}).isVisible(), false);
            await apply();
            assertSaved("the two imported settings survive a no-op apply", original, await save(page));
            const before = await print();
            if (before) {
                assert.deepEqual(before[0].slice(0, 4), [0, 0, 80, 60]);
                assert.deepEqual(before[1].slice(0, 4), bottomRight(before[1], 64, 48));
            }

            await openLayout();
            await position.selectOption("right bottom");
            await width.fill("160");
            await backFit.selectOption("fill");
            assert.equal(await backWidth.isVisible(), false);
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps both raster cover macros", original, await save(page));
            await openLayout();
            await position.selectOption("right bottom");
            await width.fill("160");
            await backFit.selectOption("fill");
            await apply();
            const saved = await save(page);
            assertSaved("front placement and back fit preserve each cover's unrelated options", expected, saved);
            const after = await print();
            if (after) {
                assert.deepEqual(after[0].slice(0, 4), bottomRight(after[0], 160, 120));
                assert.deepEqual(after[1].slice(0, 4), [0, 0, after[1][4], after[1][5]]);
            }
            await undo();
            assertSaved("Undo recovers both original image layouts", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies only the requested raster settings", expected, await save(page));

            await open(page, "raster-cover-layout-reopened", saved, heading);
            await openLayout();
            assert.equal(await position.inputValue(), "right bottom");
            assert.equal(await width.inputValue(), "160");
            assert.equal(await backFit.inputValue(), "fill");
            await backFit.selectOption("none");
            assert.equal(await backWidth.inputValue(), "64");
            await apply();
            assertSaved("restoring the back fit keeps its independent width", document(placed, back), await save(page));
        },
    }, {
        id: "choose-default-pdf-text-alignment",
        async run(page) {
            const heading = "Inspection alignment";
            const attributes = ":house-alignment: right\n:pdf-page-size: [540pt,700pt]\n:pdf-page-margin: [1in,1in]\n";
            const body = "General alignment sample.\n\n[.text-left]\nLocally aligned note.\n\n"
                + "Calibration starts with checking the valve, controller, pressure gauge, safety latch, and cable connections. "
                + "Record the observed range and compare it with the approved settings before continuing to the next inspection step.  \n";
            const document = (value) => documentBytes(heading,
                attributes + (value ? `:text-align: ${value}\n` : ""), body, "crlf");
            const original = document("{house-alignment}");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const alignment = form.getByRole("combobox", {name: "PDF text alignment", exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const measure = async () => {
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return null;
                return JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
import pdfplumber
with pdfplumber.open(io.BytesIO(sys.stdin.buffer.read())) as pdf:
    words = pdf.pages[0].extract_words()
    result = {}
    for token in ['General', 'Locally', 'Calibration']:
        anchor = next(word for word in words if word['text'] == token)
        result[token] = [anchor['x0'], max(word['x1'] for word in words if abs(word['top'] - anchor['top']) < 0.2)]
print(json.dumps(result))
`], {input: await publishedPdf(page), encoding: "utf8"}));
            };
            const near = (value, wanted) => assert(Math.abs(value - wanted) < 0.2);

            await open(page, "pdf-text-alignment-reference", original, heading);
            await openLayout();
            assert.equal(await alignment.inputValue(), "saved");
            await apply();
            assertSaved("no-op keeps the authored alignment reference", original, await save(page));
            const inherited = await measure();
            if (inherited) {
                near(inherited.General[1], 468);
                near(inherited.Locally[0], 72);
            }
            await openLayout();
            await alignment.selectOption("center");
            await alignment.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape preserves the reference", original, await save(page));

            await openLayout();
            await alignment.selectOption("center");
            await apply();
            const centered = await save(page);
            assertSaved("only the default PDF text alignment changes", document("center"), centered);
            if (inherited) {
                const current = await measure();
                near((current.General[0] + current.General[1]) / 2, 270);
                assert.deepEqual(current.Locally, inherited.Locally);
            }
            await undo();
            assertSaved("Undo restores the exact source reference", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the explicit alignment", document("center"), await save(page));

            await open(page, "pdf-text-alignment-reopened", centered, heading);
            await openLayout();
            assert.equal(await alignment.inputValue(), "center");
            await alignment.selectOption("left");
            await apply();
            const left = await measure();
            assertSaved("explicit left alignment writes a native attribute", document("left"), await save(page));
            await openLayout();
            await alignment.selectOption("justify");
            await apply();
            assertSaved("explicit justification writes a native attribute", document("justify"), await save(page));
            if (left) {
                const current = await measure();
                near(left.General[0], 72);
                assert(current.Calibration[1] > left.Calibration[1] + 8);
                near(current.Calibration[1], 468);
                assert.deepEqual(current.Locally, inherited.Locally);
            }
            await openLayout();
            await alignment.selectOption("");
            await apply();
            assertSaved("restoring the template removes only the alignment declaration", document(), await save(page));
            await undo();
            assertSaved("Undo restores the saved justification", document("justify"), await save(page));
        },
    }, {
        id: "choose-screen-pdf-index-page-references",
        async run(page) {
            const heading = "Inspection index";
            const body = [
                "== Inspect valve", "", "First occurrence. indexterm:[Valve calibration]", "",
                "Second occurrence on this page. indexterm:[Valve calibration]", "", "<<<", "",
                "Third occurrence on the next page. indexterm:[Valve calibration]", "", "<<<", "",
                "Fourth occurrence on the following page. indexterm:[Valve calibration]", "",
                "[index]", "== Subject index", "",
            ].join("\n");
            const document = (media, style) => documentBytes(heading,
                `:doctype: book\n:media: ${media}\n:house-index: term\n:title-page-background-image: none\n:back-cover-image: none\n` +
                (style ? `:index-pagenum-sequence-style: ${style}\n` : ""), body, "crlf");
            const original = document("screen", "{house-index}");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const sequence = form.getByRole("combobox", {name: "Screen PDF index references", exact: true});
            const output = form.getByRole("combobox", {name: "PDF output mode", exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const examine = async () => {
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return null;
                return JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
page = next(page for page in pdf.pages if 'Valve calibration,' in page.extract_text())
entry = next(line.strip() for line in page.extract_text().splitlines() if 'Valve calibration,' in line)
references = []
for reference in page.get('/Annots', []):
    annotation = reference.get_object()
    if annotation.get('/Subtype') != '/Link':
        continue
    name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
    destination = pdf.named_destinations[name]
    references.append([name, pdf.get_destination_page_number(destination), float(destination.top)])
print(json.dumps({'entry': entry, 'references': references}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
            };

            await open(page, "screen-index-reference-style", original, heading);
            await openLayout();
            assert.equal(await sequence.inputValue(), "saved");
            await apply();
            assertSaved("no-op keeps the authored index style reference", original, await save(page));
            const term = await examine();
            if (term) {
                assert.equal(term.entry, "Valve calibration, 1, 1, 2, 3");
                assert.equal(term.references.length, 4);
                assert.equal(term.references[0][1], term.references[1][1]);
                assert(term.references[0][2] > term.references[1][2]);
                assert.equal(term.references[2][1], term.references[0][1] + 1);
                assert.equal(term.references[3][1], term.references[0][1] + 2);
            }
            await openLayout();
            await sequence.selectOption("page");
            await sequence.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported reference style", original, await save(page));

            await openLayout();
            await sequence.selectOption("page");
            await apply();
            const perPage = await save(page);
            assertSaved("one link per page writes only the selected index attribute", document("screen", "page"), perPage);
            const pages = await examine();
            if (pages) assert.deepEqual(pages, {entry: "Valve calibration, 1, 2, 3", references: [term.references[0], ...term.references.slice(2)]});
            await undo();
            assertSaved("Undo restores the original declaration", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies one link per page", document("screen", "page"), await save(page));

            await open(page, "screen-index-reference-style-reopened", perPage, heading);
            await openLayout();
            assert.equal(await sequence.inputValue(), "page");
            await sequence.selectOption("range");
            await apply();
            assertSaved("linked ranges are a portable screen preference", document("screen", "range"), await save(page));
            const range = await examine();
            if (range) assert.deepEqual(range, {entry: "Valve calibration, 1-3", references: [term.references[0]]});

            for (const media of ["print", "prepress"]) {
                await openLayout();
                await output.selectOption(media);
                await sequence.selectOption("page");
                await apply();
                assertSaved("the screen preference survives changing the PDF output mode", document(media, "page"), await save(page));
                const printed = await examine();
                if (printed) assert.deepEqual(printed, {entry: "Valve calibration, 1-3", references: []});
            }
            await openLayout();
            await sequence.selectOption("");
            await apply();
            assertSaved("reset removes only the screen index preference", document("prepress"), await save(page));
            await undo();
            assertSaved("Undo restores the saved screen preference in prepress mode", document("prepress", "page"), await save(page));

            await openLayout();
            await output.selectOption("screen");
            await sequence.selectOption("term");
            await apply();
            assertSaved("one link per occurrence can be selected explicitly", document("screen", "term"), await save(page));
            const occurrences = await examine();
            if (occurrences) assert.deepEqual(occurrences, term);
        },
    }, {
        id: "reserve-pdf-contents-page-number-space",
        async run(page) {
            const heading = "Local inspection guide";
            const attributes = ":doctype: book\n:toc:\n:toc-title: Contents\n:pdf-page-size: [533pt,840pt]\n:pdf-page-margin: [1in,1in]\n:title-page-background-image: none\n:back-cover-image: none\n:reserve: 3\n";
            const body = [
                "[#startup-checks]", "== Verify electrical connections and valve settings before startup inspection", "",
                "Record the equipment controls.", "",
                "[#calibration-follow-up]", "== Calibration follow-up", "",
                "Record the verification results.  ", "",
            ].join("\n");
            const document = (digits) => documentBytes(heading,
                attributes + (digits === undefined ? "" : `:toc-max-pagenum-digits: ${digits}\n`), body, "crlf");
            const original = document("{reserve}");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const digits = form.getByLabel("PDF contents page-number digits", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const examine = async () => {
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return null;
                return JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
import pdfplumber
from pypdf import PdfReader
data = sys.stdin.buffer.read()
with pdfplumber.open(io.BytesIO(data)) as doc:
    page_index, page = next((index, page) for index, page in enumerate(doc.pages)
                            if 'Contents' in page.extract_text() and 'Verify electrical' in page.extract_text())
    words = page.extract_words()
    positions = {word['text']: round(word['top'], 2) for word in words
                 if word['text'] in {'Verify', 'before', 'startup', 'inspection'}}
    numbers = [word['text'] for word in words if word['text'].isdecimal()]
pdf = PdfReader(io.BytesIO(data))
links = {}
for reference in pdf.pages[page_index].get('/Annots', []):
    annotation = reference.get_object()
    if annotation.get('/Subtype') != '/Link':
        continue
    name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
    if name in {'startup-checks', 'calibration-follow-up'}:
        links[name] = pdf.get_destination_page_number(pdf.named_destinations[name])
print(json.dumps({'positions': positions, 'numbers': numbers, 'links': links}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
            };

            await open(page, "contents-number-reserve", original, heading);
            await openLayout();
            assert.equal(await digits.inputValue(), "");
            assert.equal(await digits.getAttribute("placeholder"), "Use saved setting");
            await apply();
            assertSaved("the saved attribute reference survives a no-op apply", original, await save(page));
            const before = await examine();
            if (before) {
                assert.deepEqual(before.numbers, ["1", "2"]);
                assert.deepEqual(before.links, {"startup-checks": 2, "calibration-follow-up": 3});
            }
            await openLayout();
            await digits.fill("8");
            await digits.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported reserve", original, await save(page));

            await openLayout();
            await digits.fill("8");
            await apply();
            const saved = await save(page);
            assertSaved("the wider space for page numbers changes only the native attribute", document("8"), saved);
            const after = await examine();
            if (after) {
                assert(["before", "startup", "inspection"].some(word =>
                    before.positions[word] === before.positions.Verify && after.positions[word] > after.positions.Verify));
                assert.deepEqual(after.numbers, before.numbers);
                assert.deepEqual(after.links, before.links);
            }
            await undo();
            assertSaved("Undo restores the exact source reference", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the explicit reserve", document("8"), await save(page));

            await open(page, "contents-number-reserve-reopened", saved, heading);
            await openLayout();
            assert.equal(await digits.inputValue(), "8");
            await form.getByRole("button", {name: "Reset PDF contents page-number digits", exact: true}).click();
            await apply();
            assertSaved("restore only the publishing default", document(), await save(page));
            const restored = await examine();
            if (restored) assert.deepEqual(restored, before);
        },
    }, {
        id: "choose-lossless-pdf-content-compression",
        async run(page) {
            const heading = "Inspection record";
            const attributes = ":back-cover-image: none\n:title-page-background-image: none\n";
            const body = "== Inspection\n\nRecord <<follow-up,the follow-up observation>> before leaving the station.\n\n" +
                "Inspect every fastener and record the control panel status before starting the next cycle.\n\n".repeat(24) +
                "[#follow-up]\n== Follow-up\n\n" +
                "Carry the inspection record to the next station and repeat the same confirmation.  \n\n".repeat(24);
            const document = (flag = "") => documentBytes(heading, attributes + flag, body, "crlf");
            const original = document(":compress!:  \n");
            const compressed = document(":compress:  \n");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const compression = form.getByLabel("PDF content compression", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const examine = async () => {
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return null;
                const bytes = await publishedPdf(page);
                const measured = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import hashlib, io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
pages, filters, links = [], [], []
for index, page in enumerate(pdf.pages):
    contents = page['/Contents'].get_object()
    pages.append([hashlib.sha256(page.get_contents().get_data()).hexdigest(),
                  page.extract_text(), [float(coordinate) for coordinate in page.mediabox]])
    filters.append(list(contents.get('/Filter', [])))
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if name == 'follow-up':
            links.append([index, pdf.get_destination_page_number(pdf.named_destinations[name])])
print(json.dumps({'pages': pages, 'filters': filters, 'links': links}))
`], {input: bytes, encoding: "utf8"}));
                return {...measured, bytes: bytes.length};
            };

            await open(page, "pdf-content-compression", original, heading);
            await openLayout();
            assert.equal(await compression.inputValue(), "off");
            await apply();
            assertSaved("the imported flag spelling and whitespace are preserved", original, await save(page));
            const before = await examine();
            if (before) {
                assert(before.pages.length > 1);
                assert(before.filters.every(filter => filter.length === 0));
                assert.equal(before.links.length, 1);
            }
            await openLayout();
            await compression.selectOption("on");
            await compression.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported flag", original, await save(page));

            await openLayout();
            await compression.selectOption("on");
            await apply();
            const saved = await save(page);
            assertSaved("enable compression using the standard document attribute", compressed, saved);
            const after = await examine();
            if (after) {
                assert(after.filters.every(filter => filter.includes("/FlateDecode")));
                assert(after.bytes < before.bytes);
                assert.deepEqual(after.pages, before.pages);
                assert.deepEqual(after.links, before.links);
            }
            await undo();
            assertSaved("Undo restores the imported spelling and bytes", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the explicit flag", compressed, await save(page));

            await open(page, "pdf-content-compression-reopened", saved, heading);
            await openLayout();
            assert.equal(await compression.inputValue(), "on");
            await compression.selectOption("off");
            await apply();
            assertSaved("disable compression explicitly", document(":!compress:  \n"), await save(page));
            await openLayout();
            await compression.selectOption("");
            await apply();
            assertSaved("restore only the publishing default", document(), await save(page));
            const restored = await examine();
            if (restored) {
                assert.deepEqual(restored.pages, before.pages);
                assert.deepEqual(restored.links, before.links);
                assert.deepEqual(restored.filters, before.filters);
            }
        },
    }, {
        id: "edit-published-pdf-metadata",
        async run(page) {
            const heading = "Inspection metadata";
            const attributes = "Harper Jones\n:back-cover-image: none\n:title-page-background-image: none\n:equipment: lifting arms\n";
            const body = "Record the equipment controls.  \n";
            const document = (metadata = "") => documentBytes(heading, attributes + metadata, body, "crlf");
            const original = document(":subject: Maintenance for {equipment}  \n:keywords: seals, hydraulic fluid  \n:publisher: Field Service\n:!producer:\n");
            const subjectText = "Inspection <12> & {seals}";
            const changed = document(":subject: Inspection &#60;12&#62; &#38; &#123;seals&#125;  \n:keywords: valves, calibration  \n:publisher: Operations\n:producer: Service Desk\n");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const subject = form.getByLabel("PDF subject", {exact: true});
            const keywords = form.getByLabel("PDF keywords", {exact: true});
            const publisher = form.getByLabel("PDF publisher", {exact: true});
            const producer = form.getByLabel("PDF producer", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
                await form.getByText("PDF metadata", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const examine = async () => {
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return null;
                return JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import hashlib, io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
fields = ['Title', 'Author', 'Subject', 'Keywords', 'Creator', 'Producer']
print(json.dumps({'metadata': [pdf.metadata.get('/' + field) for field in fields],
                  'page_content': [hashlib.sha256(page.get_contents().get_data()).hexdigest()
                                   for page in pdf.pages]}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
            };

            await open(page, "pdf-metadata", original, heading);
            await openLayout();
            assert.equal(await subject.inputValue(), "Maintenance for lifting arms");
            assert.equal(await keywords.inputValue(), "seals, hydraulic fluid");
            assert.equal(await publisher.inputValue(), "Field Service");
            assert.equal(await producer.inputValue(), "");
            await apply();
            assertSaved("the original reference, explicit unset and byline are preserved", original, await save(page));
            const before = await examine();
            if (before) {
                assert.deepEqual(before.metadata.slice(0, 5), [heading, "Harper Jones", "Maintenance for lifting arms", "seals, hydraulic fluid", "Field Service"]);
                assert.match(before.metadata[5], /^Asciidoctor PDF /);
            }
            await openLayout();
            await subject.fill(subjectText);
            await subject.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported metadata", original, await save(page));

            await openLayout();
            await subject.fill(subjectText);
            await keywords.fill("valves, calibration");
            await publisher.fill("Operations");
            await producer.fill("Service Desk");
            await apply();
            const saved = await save(page);
            assertSaved("metadata uses standard header declarations and keeps unrelated bytes", changed, saved);
            const after = await examine();
            if (after) {
                assert.deepEqual(after.metadata, [heading, "Harper Jones", subjectText, "valves, calibration", "Operations", "Service Desk"]);
                assert.deepEqual(after.page_content, before.page_content);
            }
            await undo();
            assertSaved("Undo restores all imported metadata", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the metadata edit", changed, await save(page));

            await open(page, "pdf-metadata-reopened", saved, heading);
            await openLayout();
            assert.equal(await subject.inputValue(), subjectText);
            assert.equal(await keywords.inputValue(), "valves, calibration");
            assert.equal(await publisher.inputValue(), "Operations");
            assert.equal(await producer.inputValue(), "Service Desk");
            await subject.fill("");
            for (const label of ["keywords", "publisher", "producer"]) {
                await form.getByRole("button", {name: `Reset PDF ${label}`, exact: true}).click();
            }
            await apply();
            assertSaved("reset removes only the chosen metadata overrides", document(), await save(page));
            const reset = await examine();
            if (reset) {
                assert.deepEqual(reset.metadata, [heading, "Harper Jones", null, null, "Harper Jones", before.metadata[5]]);
                assert.deepEqual(reset.page_content, before.page_content);
            }
        },
    }, {
        id: "choose-minimum-pdf-version",
        async run(page) {
            const heading = "Inspection PDF version";
            const attributes = ":back-cover-image: none\n:title-page-background-image: none\n:version: 1.5\n";
            const body = "== Inspection\n\nRead <<follow-up,the follow-up observation>> before leaving the station.\n\n" +
                "[#follow-up]\n== Follow-up\n\nRecord the equipment controls.  \n";
            const document = (version) => documentBytes(heading,
                attributes + (version === undefined ? "" : `:pdf-version: ${version}  \n`), body, "crlf");
            const original = document("{version}");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const minimum = form.getByLabel("Minimum PDF version", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const examine = async () => {
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return null;
                const bytes = await publishedPdf(page);
                const version = bytes.subarray(0, 8).toString("ascii");
                const measured = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import hashlib, io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
pages, links = [], []
for index, page in enumerate(pdf.pages):
    pages.append(hashlib.sha256(page.get_contents().get_data()).hexdigest())
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if name == 'follow-up':
            links.append([index, pdf.get_destination_page_number(pdf.named_destinations[name])])
print(json.dumps({'pages': pages, 'links': links}))
`], {input: bytes, encoding: "utf8"}));
                return {version, ...measured};
            };

            await open(page, "minimum-pdf-version", original, heading);
            await openLayout();
            assert.equal(await minimum.inputValue(), "saved");
            assert.equal(await minimum.locator("option:checked").textContent(), "Use saved setting (1.5)");
            await apply();
            assertSaved("the imported version reference survives opening the form", original, await save(page));
            const before = await examine();
            if (before) {
                assert.equal(before.version, "%PDF-1.5");
                assert.equal(before.links.length, 1);
            }
            await openLayout();
            await minimum.selectOption("1.7");
            await minimum.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported PDF version", original, await save(page));

            await openLayout();
            await minimum.selectOption("1.7");
            await apply();
            const saved = await save(page);
            assertSaved("change only the native PDF version declaration", document("1.7"), saved);
            const after = await examine();
            if (after) assert.deepEqual(after, {...before, version: "%PDF-1.7"});
            await undo();
            assertSaved("Undo restores the exact source reference", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the explicit minimum", document("1.7"), await save(page));

            await open(page, "minimum-pdf-version-reopened", saved, heading);
            await openLayout();
            assert.equal(await minimum.inputValue(), "1.7");
            await minimum.selectOption("1.3");
            await apply();
            assertSaved("a supported lower minimum is also portable", document("1.3"), await save(page));
            const lower = await examine();
            if (lower) assert.deepEqual(lower, {...before, version: "%PDF-1.3"});
            await openLayout();
            await minimum.selectOption("");
            await apply();
            assertSaved("reset removes only the minimum version declaration", document(), await save(page));
            const reset = await examine();
            if (reset) assert.deepEqual(reset, {...before, version: "%PDF-1.4"});
        },
    }, {
        id: "title-printed-footnote-groups",
        async run(page) {
            const heading = "Inspection guide";
            const attributes = ":back-cover-image: none\n:title-page-background-image: none\n:note-heading: Maintenance notes\n";
            const body = "== Inspection\n\nRead the notice.footnote:station[Lock the control panel.]\n\n" +
                "== Follow-up\n\nRecord the equipment controls.footnote:call[Call the duty technician.]  \n";
            const document = (doctype, label, padding = "  ") => documentBytes(heading,
                attributes + `:doctype: ${doctype}\n` + (label === undefined ? "" : `:footnotes-title: ${label}${padding}\n`), body, "crlf");
            const importedLabel = "Maintenance notes";
            const chosenLabel = "Inspection <12> & {verification}";
            const literalLabel = `pass:specialcharacters[${chosenLabel}]`;
            const original = document("book", "{note-heading}");
            const changed = document("book", literalLabel);
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const label = form.getByLabel("PDF footnotes heading", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const examine = async (labelText) => {
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return null;
                return JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
pages, links, notes = [], [], []
for index, page in enumerate(pdf.pages):
    text = page.extract_text()
    if sys.argv[1] in text:
        pages.append(index)
    for note in ['Lock the control panel.', 'Call the duty technician.']:
        if note in text:
            notes.append(index)
            if sys.argv[1] in text:
                assert text.index(sys.argv[1]) < text.index(note)
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if isinstance(name, str) and name.startswith('_footnote'):
            links.append([index, name, pdf.get_destination_page_number(pdf.named_destinations[name])])
print(json.dumps({'heading_pages': pages, 'note_pages': notes, 'links': links}))
`, labelText], {input: await publishedPdf(page), encoding: "utf8"}));
            };

            await open(page, "book-footnote-heading", original, heading);
            await openLayout();
            assert.equal(await label.inputValue(), importedLabel);
            await apply();
            assertSaved("the original heading reference survives a no-op apply", original, await save(page));
            const before = await examine(importedLabel);
            if (before) {
                assert.deepEqual(before.heading_pages, [1, 2]);
                assert.deepEqual(before.note_pages, before.heading_pages);
                assert.deepEqual(before.links.map(([, target]) => target).sort(),
                    ["_footnotedef_1", "_footnotedef_2", "_footnoteref_1", "_footnoteref_2"]);
            }
            await openLayout();
            await label.fill(chosenLabel);
            await label.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported heading", original, await save(page));

            await openLayout();
            await label.fill(chosenLabel);
            await apply();
            const saved = await save(page);
            assertSaved("changing the footnote heading preserves the chapter and note source", changed, saved);
            const after = await examine(chosenLabel);
            if (after) assert.deepEqual(after, before);
            await undo();
            assertSaved("Undo restores the exact original heading reference", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the explicit footnote heading", changed, await save(page));

            await open(page, "book-footnote-heading-reopened", saved, heading);
            await openLayout();
            assert.equal(await label.inputValue(), chosenLabel);
            await form.getByRole("button", {name: "Reset PDF footnotes heading", exact: true}).click();
            await apply();
            assertSaved("reset removes just the PDF footnote heading", document("book"), await save(page));
            const restored = await examine(chosenLabel);
            if (restored) assert.deepEqual(restored, {...before, heading_pages: []});

            await open(page, "article-footnote-heading", document("article"), heading);
            await openLayout();
            await label.fill(chosenLabel);
            await apply();
            assertSaved("a new article writes the same portable heading declaration", document("article", literalLabel, ""), await save(page));
            const article = await examine(chosenLabel);
            if (article) {
                assert.equal(article.heading_pages.length, 1);
                assert.deepEqual(article.note_pages, article.heading_pages.concat(article.heading_pages));
                assert.deepEqual(article.links.map(([, target]) => target).sort(),
                    ["_footnotedef_1", "_footnotedef_2", "_footnoteref_1", "_footnoteref_2"]);
            }
        },
    }, {
        id: "publish-reproducible-pdf",
        async run(page) {
            const heading = "Repeatable inspection record";
            const attributes = ":back-cover-image: none\n:title-page-background-image: none\n:build-policy: retained\n:subject: Equipment inspection\n";
            const body = "== Inspection\n\nRead <<follow-up,the follow-up observation>> before leaving the station.\n\n" +
                "[#follow-up]\n== Follow-up\n\nRecord the equipment controls.  \n";
            const document = (flag = "") => documentBytes(heading, attributes + flag, body, "crlf");
            const original = document(":reproducible: {build-policy}  \n");
            const disabled = document(":!reproducible:  \n");
            const enabled = document(":reproducible:  \n");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const setting = form.getByLabel("Reproducible PDF", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const examine = async () => {
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return null;
                const bytes = await publishedPdf(page);
                const measured = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import hashlib, io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
pages, links = [], []
for index, page in enumerate(pdf.pages):
    pages.append(hashlib.sha256(page.get_contents().get_data()).hexdigest())
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if name == 'follow-up':
            links.append([index, pdf.get_destination_page_number(pdf.named_destinations[name])])
fields = ['Title', 'Subject', 'Producer', 'CreationDate', 'ModDate']
print(json.dumps({'metadata': [pdf.metadata.get('/' + field) for field in fields],
                  'pages': pages, 'links': links}))
`], {input: bytes, encoding: "utf8"}));
                return {...measured, bytes};
            };

            await open(page, "reproducible-pdf", original, heading);
            await openLayout();
            assert.equal(await setting.inputValue(), "on");
            await apply();
            assertSaved("the original flag expression and padding are preserved", original, await save(page));
            const before = await examine();
            if (before) {
                assert.deepEqual(before.metadata, [heading, "Equipment inspection", "Asciidoctor PDF, based on Prawn", null, null]);
                assert.equal(before.links.length, 1);
            }
            await openLayout();
            await setting.selectOption("off");
            await setting.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported reproducibility flag", original, await save(page));

            await openLayout();
            await setting.selectOption("off");
            await apply();
            const saved = await save(page);
            assertSaved("include publishing timestamps using the native unset", disabled, saved);
            const withDates = await examine();
            if (withDates) {
                assert.deepEqual(withDates.metadata.slice(0, 2), before.metadata.slice(0, 2));
                assert.match(withDates.metadata[2], /^Asciidoctor PDF \d/);
                assert(withDates.metadata[3] && withDates.metadata[4]);
                assert.deepEqual(withDates.pages, before.pages);
                assert.deepEqual(withDates.links, before.links);
            }
            await undo();
            assertSaved("Undo restores the exact source reference", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the explicit unset", disabled, await save(page));

            await open(page, "reproducible-pdf-reopened", saved, heading);
            await openLayout();
            assert.equal(await setting.inputValue(), "off");
            await setting.selectOption("on");
            await apply();
            assertSaved("enable portable repeatable rendering", enabled, await save(page));
            const after = await examine();
            if (after) {
                await new Promise(resolve => setTimeout(resolve, 1100));
                const next = await examine();
                assert.equal(after.bytes.compare(next.bytes), 0);
                assert.equal(after.bytes.compare(before.bytes), 0);
            }
            await openLayout();
            await setting.selectOption("");
            await apply();
            assertSaved("reset removes only the reproducible flag", document(), await save(page));
            const reset = await examine();
            if (reset) {
                assert.deepEqual(reset.metadata.slice(0, 3), withDates.metadata.slice(0, 3));
                assert(reset.metadata[3] && reset.metadata[4]);
            }
        },
    }, {
        id: "choose-first-footnote-number",
        async run(page) {
            const heading = "Numbered inspection notes";
            const attributes = ":back-cover-image: none\n:title-page-background-image: none\n:note-seed: 4\n";
            const body = "== Inspection\n\nRead the notice.footnote:station[Lock the control panel.]\n\n" +
                "Confirm that procedure.footnote:station[]\n\n== Follow-up\n\n" +
                "Record the equipment controls.footnote:call[Call the duty technician.]  \n";
            const document = (seed) => documentBytes(heading,
                attributes + (seed === undefined ? "" : `:footnote-number: ${seed}  \n`), body, "crlf");
            const original = document("{note-seed}");
            const changed = document("8");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const number = form.getByLabel("First footnote number", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const checkCanvas = async (start) => {
                const frame = page.frameLocator(".preview > iframe");
                const notes = frame.locator("sup:is(.footnote, .footnoteref) a");
                await frame.locator(`sup.footnote a[href="#_footnotedef_${start + 1}"]`).waitFor();
                assert.deepEqual(await notes.allTextContents(), [String(start), String(start), String(start + 1)]);
            };
            const checkPdf = async (start) => {
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const measured = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, re, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
text = '\\n'.join(page.extract_text() for page in pdf.pages)
links = []
for index, page in enumerate(pdf.pages):
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if isinstance(name, str) and name.startswith('_footnote'):
            links.append([name, pdf.get_destination_page_number(pdf.named_destinations[name])])
print(json.dumps({'labels': re.findall(r'\\[(\\d+)\\]', text), 'links': links}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
                assert.deepEqual(measured.labels, [start, start, start + 1, start, start + 1].map(String));
                assert.deepEqual(measured.links, [
                    [`_footnotedef_${start}`, 0], [`_footnotedef_${start}`, 0], [`_footnotedef_${start + 1}`, 0],
                    [`_footnoteref_${start}`, 0], [`_footnoteref_${start + 1}`, 0],
                ]);
            };

            await open(page, "numbered-footnotes", original, heading);
            await openLayout();
            assert.equal(await number.inputValue(), "5");
            await apply();
            assertSaved("the original seed reference and note definitions are preserved", original, await save(page));
            await checkCanvas(5);
            await checkPdf(5);
            await openLayout();
            await number.fill("9");
            await number.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported numbering", original, await save(page));

            await openLayout();
            await number.fill("0");
            await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
            await form.getByText("Enter a positive whole number for the first footnote.", {exact: true}).waitFor();
            await number.fill("9");
            await apply();
            const saved = await save(page);
            assertSaved("write the equivalent portable seed and no unrelated content", changed, saved);
            await checkCanvas(9);
            await checkPdf(9);
            await undo();
            assertSaved("Undo restores the exact seed reference", original, await save(page));
            await checkCanvas(5);
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the first footnote number", changed, await save(page));

            await open(page, "numbered-footnotes-reopened", saved, heading);
            await openLayout();
            assert.equal(await number.inputValue(), "9");
            await form.getByRole("button", {name: "Reset first footnote number", exact: true}).click();
            await apply();
            assertSaved("reset restores the standard sequence", document(), await save(page));
            await checkCanvas(1);
            await checkPdf(1);
        },
    }, {
        id: "choose-first-caption-numbers",
        async run(page) {
            const heading = "Equipment captions";
            const attributes = ":back-cover-image: none\n:title-page-background-image: none\n:xrefstyle: short\n:caption-seed: 4\n";
            const body = [
                "Reread <<position>>, <<checks>> and <<pattern>>.", "",
                "[#position]", ".Orientation", `image::data:image/png;base64,${testPng}[Gauge,pdfwidth=24pt]`, "",
                "[#checks]", ".Procedure", "|===", "|Valve |Lock", "|===", "",
                "[#pattern]", ".Record sample", "====", "Record the equipment controls.  ", "====", "",
            ].join("\n");
            const document = (numbers = []) => documentBytes(heading,
                attributes + numbers.map(([kind, value]) => `:${kind}-number: ${value}  \n`).join(""), body, "crlf");
            const original = document([["figure", "{caption-seed}"], ["table", "6"], ["example", "10"]]);
            const changed = document([["figure", "8"], ["table", "12"], ["example", "2"]]);
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const figure = form.getByLabel("First figure number", {exact: true});
            const table = form.getByLabel("First table number", {exact: true});
            const example = form.getByLabel("First example number", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
                await form.getByText("Caption numbering", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const checkLabels = async (firstFigure, firstTable, firstExample) => {
                const frame = page.frameLocator(".preview > iframe");
                const links = [`Figure ${firstFigure}`, `Table ${firstTable}`, `Example ${firstExample}`];
                const captions = [`${links[0]}. Orientation`, `${links[1]}. Procedure`, `${links[2]}. Record sample`];
                for (const [i, selector] of [".imageblock > .title", "caption.title", ".exampleblock > .title"].entries()) {
                    await frame.locator(selector).filter({hasText: captions[i]}).waitFor();
                }
                const targets = ["position", "checks", "pattern"];
                for (const [i, target] of targets.entries()) {
                    const link = frame.locator(`a[href="#${target}"]`).filter({hasText: links[i]});
                    await link.waitFor();
                }
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const measured = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
text = '\\n'.join(page.extract_text() for page in pdf.pages)
links = []
for page in pdf.pages:
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if name in ('position', 'checks', 'pattern'):
            links.append([name, pdf.get_destination_page_number(pdf.named_destinations[name])])
print(json.dumps({'text': text, 'links': links}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
                assert(measured.text.includes(`Reread ${links[0]}, ${links[1]} and ${links[2]}.`));
                for (const caption of captions) assert(measured.text.includes(caption));
                assert.deepEqual(measured.links, targets.map(target => [target, 0]));
            };

            await open(page, "caption-numbers", original, heading);
            await openLayout();
            assert.deepEqual(await Promise.all([figure.inputValue(), table.inputValue(), example.inputValue()]), ["5", "7", "11"]);
            await apply();
            assertSaved("the original seeds and their reference survive a no-op apply", original, await save(page));
            await checkLabels(5, 7, 11);
            await openLayout();
            await figure.fill("9");
            await figure.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps all caption seeds", original, await save(page));

            await openLayout();
            await figure.fill("9");
            await table.fill("13");
            await example.fill("3");
            await apply();
            const saved = await save(page);
            assertSaved("only the three caption seeds change", changed, saved);
            await checkLabels(9, 13, 3);
            await undo();
            assertSaved("one Undo restores all original caption seeds", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the explicit caption seeds", changed, await save(page));

            await open(page, "caption-numbers-reopened", saved, heading);
            await openLayout();
            assert.deepEqual(await Promise.all([figure.inputValue(), table.inputValue(), example.inputValue()]), ["9", "13", "3"]);
            for (const kind of ["figure", "table", "example"]) {
                await form.getByRole("button", {name: `Reset first ${kind} number`, exact: true}).click();
            }
            await apply();
            assertSaved("reset restores the standard new-document caption sequences", document(), await save(page));
            await checkLabels(1, 1, 1);
        },
    }, {
        id: "set-native-listing-caption-numbering",
        async run(page) {
            const heading = "Equipment listings";
            const attributes = ":back-cover-image: none\n:title-page-background-image: none\n:xrefstyle: short\n:code-label: Procedure\n:code-seed: 4\n";
            const body = [
                "See <<reset>> and <<follow-up>>.", "",
                "[#reset]", ".Reset valve", "[source,shell]", "----", "confirm valve", "----", "",
                "[#follow-up]", ".Verify position", "[listing]", "....", "Verify the pressure.  ", "....", "",
            ].join("\n");
            const document = (declarations = "") => documentBytes(heading, attributes + declarations, body, "crlf");
            const original = document(":listing-caption: {code-label}  \n:listing-number: {code-seed}  \n");
            const caption = "Checklist <12> & {review}";
            const changed = document(`:listing-caption: pass:specialcharacters[${caption}]  \n:listing-number: 8  \n`);
            const disabled = document(":!listing-caption:  \n:listing-number: 8  \n");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const enable = form.getByLabel("Number listing captions", {exact: true});
            const label = form.getByLabel("Listing caption label", {exact: true});
            const first = form.getByLabel("First listing number", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
                await form.getByText("Caption numbering", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const checkLabels = async (prefix, number) => {
                const frame = page.frameLocator(".preview > iframe");
                const links = prefix ? [`${prefix} ${number}`, `${prefix} ${number + 1}`] : ["Reset valve", "Verify position"];
                const captions = prefix ? [`${links[0]}. Reset valve`, `${links[1]}. Verify position`] : links;
                const targets = ["reset", "follow-up"];
                for (const [i, target] of targets.entries()) {
                    await frame.locator(`#${target} > .title`).filter({hasText: captions[i]}).waitFor();
                    await frame.locator(`a[href="#${target}"]`).filter({hasText: links[i]}).waitFor();
                }
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const measured = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
text = '\\n'.join(page.extract_text() for page in pdf.pages)
links = []
for page in pdf.pages:
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if name in ('reset', 'follow-up'):
            links.append([name, pdf.get_destination_page_number(pdf.named_destinations[name])])
print(json.dumps({'text': text, 'links': links}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
                assert(measured.text.includes(`See ${links[0]} and ${links[1]}.`));
                for (const title of captions) assert(measured.text.includes(`\n${title}\n`));
                assert.deepEqual(measured.links, targets.map(target => [target, 0]));
            };

            await open(page, "listing-caption-numbers", original, heading);
            await openLayout();
            assert.equal(await enable.isChecked(), true);
            assert.equal(await label.inputValue(), "Procedure");
            assert.equal(await first.inputValue(), "5");
            await apply();
            assertSaved("the two imported listing caption references survive a no-op apply", original, await save(page));
            await checkLabels("Procedure", 5);
            await openLayout();
            await label.fill(caption);
            await label.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the listing caption label and seed", original, await save(page));

            await openLayout();
            await label.fill(caption);
            await first.fill("9");
            await apply();
            const saved = await save(page);
            assertSaved("only the listing label and seed change", changed, saved);
            await checkLabels(caption, 9);
            await undo();
            assertSaved("one Undo restores both imported references", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the explicit label and seed", changed, await save(page));

            await open(page, "listing-caption-numbers-reopened", saved, heading);
            await openLayout();
            assert.equal(await label.inputValue(), caption);
            assert.equal(await first.inputValue(), "9");
            await enable.uncheck();
            await apply();
            assertSaved("disable listing captions while keeping the saved starting number", disabled, await save(page));
            await checkLabels(null);
            await openLayout();
            await form.getByRole("button", {name: "Reset listing caption label", exact: true}).click();
            await form.getByRole("button", {name: "Reset first listing number", exact: true}).click();
            await apply();
            assertSaved("reset removes only the listing overrides", document(), await save(page));
        },
    }, {
        id: "write-number-only-listing-captions",
        async run(page) {
            const heading = "Number-only captions";
            const attributes = ":back-cover-image: none\n:title-page-background-image: none\n:xrefstyle: short\n:empty-label:\n" +
                ":figure-caption:\n:figure-number: 4\n:table-caption: {empty-label}\n:table-number: 6\n:example-caption:\n:example-number: 8\n:listing-number: 10\n";
            const body = [
                "Review <<position>>, <<checks>>, <<pattern>>, and <<reset>>.", "",
                "[#position]", ".Orientation", `image::data:image/png;base64,${testPng}[Gauge,pdfwidth=24pt]`, "",
                "[#checks]", ".Procedure", "|===", "|Valve |Lock", "|===", "",
                "[#pattern]", ".Record sample", "====", "Record the equipment controls.", "====", "",
                "[caption=]", ".Unnumbered listing", "----", "Keep this source text.  ", "----", "",
                "[#reset]", ".Check pressure", "----", "Read the gauge.", "----", "",
            ].join("\n");
            const document = (flag) => documentBytes(heading, attributes + flag, body, "crlf");
            const original = document(":listing-caption: Procedure  \n");
            const numberOnly = document(":listing-caption:   \n");
            const disabled = document(":!listing-caption:   \n");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const enable = form.getByLabel("Number listing captions", {exact: true});
            const label = form.getByLabel("Listing caption label", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
                await form.getByText("Caption numbering", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const checkLabels = async (lastCaption, lastReference) => {
                const frame = page.frameLocator(".preview > iframe");
                const captions = ["5. Orientation", "7. Procedure", "9. Record sample", lastCaption];
                const targets = ["position", "checks", "pattern", "reset"];
                const links = ["5", "7", "9", lastReference];
                for (const [i, selector] of [".imageblock > .title", "caption.title", ".exampleblock > .title", "#reset > .title"].entries()) {
                    await frame.locator(selector).filter({hasText: captions[i]}).waitFor();
                    assert.equal((await frame.locator(`a[href="#${targets[i]}"]`).textContent()).trim(), links[i]);
                }
                const explicitlyUnnumbered = frame.locator(".listingblock > .title").filter({hasText: "Unnumbered listing"});
                assert.equal((await explicitlyUnnumbered.textContent()).trim(), "Unnumbered listing");
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const measured = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
text = '\\n'.join(page.extract_text() for page in pdf.pages)
links = []
for page in pdf.pages:
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if name in ('position', 'checks', 'pattern', 'reset'):
            links.append([name, pdf.get_destination_page_number(pdf.named_destinations[name])])
print(json.dumps({'text': text, 'links': links}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
                assert(measured.text.replace(/ {2,}/g, " ").includes(`Review ${links[0]}, ${links[1]}, ${links[2]}, and ${links[3]}.`));
                for (const title of captions.concat("Unnumbered listing")) assert(measured.text.includes(`\n${title}\n`));
                assert.deepEqual(measured.links, targets.map(target => [target, 0]));
            };

            await open(page, "number-only-captions", original, heading);
            await openLayout();
            assert.equal(await enable.isChecked(), true);
            await label.fill("");
            await label.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel clearing the label", original, await save(page));
            await checkLabels("Procedure 11. Check pressure", "Procedure 11");

            await openLayout();
            await label.fill("");
            await apply();
            const saved = await save(page);
            assertSaved("keep numbering with a standard empty caption label", numberOnly, saved);
            await checkLabels("11. Check pressure", "11");
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the exact original label", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies number-only captions", numberOnly, await save(page));

            await open(page, "number-only-captions-reopened", saved, heading);
            await openLayout();
            assert.equal(await enable.isChecked(), true);
            assert.equal(await label.inputValue(), "");
            await enable.uncheck();
            await apply();
            assertSaved("disable listing numbering without changing any other caption", disabled, await save(page));
            await checkLabels("Check pressure", "Check pressure");
        },
    }, {
        id: "choose-first-book-chapter-number",
        async run(page) {
            const heading = "Equipment chapters";
            const attributes = ":doctype: book\n:sectnums:\n:toc:\n:xrefstyle: short\n:chapter-seed: 4\n:!chapter-signifier:\n:back-cover-image: none\n:title-page-background-image: none\n";
            const body = [
                "[#inspection]", "== Inspection", "", "See <<follow-up>> and <<prepare>>.", "",
                "[#prepare]", "=== Prepare", "", "Lock the control panel.", "",
                "[#follow-up]", "== Follow-up", "", "Record the equipment controls.  ", "",
            ].join("\n");
            const document = (seed) => documentBytes(heading,
                attributes + (seed === undefined ? "" : `:chapter-number: ${seed}  \n`), body, "crlf");
            const original = document("{chapter-seed}");
            const changed = document("12");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const number = form.getByLabel("First chapter number", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const checkLabels = async (start) => {
                const frame = page.frameLocator(".preview > iframe");
                const headings = [`${start}. Inspection`, `${start}.1. Prepare`, `${start + 1}. Follow-up`];
                const links = [`Chapter ${start + 1}`, `Section ${start}.1`];
                const targets = ["inspection", "prepare", "follow-up"];
                for (const [i, target] of targets.entries()) {
                    await frame.locator(`h${i === 1 ? 3 : 2}#${target}`).filter({hasText: headings[i]}).waitFor();
                    await frame.locator(`#toc a[href="#${target}"]`).filter({hasText: headings[i]}).waitFor();
                }
                await frame.locator('a[href="#follow-up"]').filter({hasText: links[0]}).waitFor();
                await frame.locator('a[href="#prepare"]').filter({hasText: links[1]}).waitFor();
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const measured = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
text = '\\n'.join(page.extract_text() for page in pdf.pages)
links = {}
for page in pdf.pages:
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if name in ('inspection', 'prepare', 'follow-up'):
            links[name] = pdf.get_destination_page_number(pdf.named_destinations[name])
print(json.dumps({'text': text, 'links': links}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
                for (const title of headings.concat(links)) assert(measured.text.includes(title));
                assert.deepEqual(measured.links, {inspection: 2, prepare: 2, "follow-up": 3});
            };

            await open(page, "first-book-chapter", original, heading);
            await openLayout();
            assert.equal(await number.inputValue(), "5");
            await apply();
            assertSaved("the original seed, heading IDs and contents settings are preserved", original, await save(page));
            await checkLabels(5);
            await openLayout();
            await number.fill("13");
            await number.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported chapter sequence", original, await save(page));

            await openLayout();
            await number.fill("13");
            await apply();
            const saved = await save(page);
            assertSaved("write only the standard chapter sequence seed", changed, saved);
            await checkLabels(13);
            await undo();
            assertSaved("Undo restores the exact seed reference", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the explicit seed", changed, await save(page));

            await open(page, "first-book-chapter-reopened", saved, heading);
            await openLayout();
            assert.equal(await number.inputValue(), "13");
            await form.getByRole("button", {name: "Reset first chapter number", exact: true}).click();
            await apply();
            assertSaved("reset restores the standard chapter sequence", document(), await save(page));
            await checkLabels(1);
        },
    }, {
        id: "choose-first-appendix-letter",
        async run(page) {
            const heading = "Equipment appendices";
            const attributes = ":doctype: book\n:sectnums:\n:toc:\n:xrefstyle: short\n:appendix-seed: Y\n:!chapter-signifier:\n:back-cover-image: none\n:title-page-background-image: none\n";
            const body = [
                "[#guide]", "== Service", "", "See <<electrical>>, <<thresholds>>, and <<hydraulics>>.", "",
                "[appendix]", "[#electrical]", "== Electrical", "", "Review the power settings.", "",
                "[#thresholds]", "=== Thresholds", "", "Record the limits.", "",
                "[appendix]", "[#hydraulics]", "== Hydraulics", "", "Check the pressure.  ", "",
            ].join("\n");
            const document = (seed) => documentBytes(heading,
                attributes + (seed === undefined ? "" : `:appendix-number: ${seed}  \n`), body, "crlf");
            const original = document("{appendix-seed}");
            const changed = document("AA");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const letter = form.getByLabel("First appendix letter", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const checkLabels = async (first, next) => {
                const frame = page.frameLocator(".preview > iframe");
                const headings = [`Appendix ${first}: Electrical`, `${first}.1. Thresholds`, `Appendix ${next}: Hydraulics`];
                const labels = [`Appendix ${first}`, `Section ${first}.1`, `Appendix ${next}`];
                const targets = ["electrical", "thresholds", "hydraulics"];
                for (const [i, target] of targets.entries()) {
                    await frame.locator(`h${i === 1 ? 3 : 2}#${target}`).filter({hasText: headings[i]}).waitFor();
                    await frame.locator(`#toc a[href="#${target}"]`).filter({hasText: headings[i]}).waitFor();
                    await frame.locator(`.paragraph a[href="#${target}"]`).filter({hasText: labels[i]}).waitFor();
                }
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const measured = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
text = '\\n'.join(page.extract_text() for page in pdf.pages)
links = {}
for page in pdf.pages:
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if name in ('electrical', 'thresholds', 'hydraulics'):
            links[name] = pdf.get_destination_page_number(pdf.named_destinations[name])
print(json.dumps({'text': text, 'links': links}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
                for (const title of headings.concat(labels)) assert(measured.text.includes(title));
                assert.deepEqual(measured.links, {electrical: 3, thresholds: 3, hydraulics: 4});
            };

            await open(page, "first-appendix-letter", original, heading);
            await openLayout();
            assert.equal(await letter.inputValue(), "Z");
            await apply();
            assertSaved("the original seed, heading IDs and contents settings are preserved", original, await save(page));
            await checkLabels("Z", "AA");
            await openLayout();
            await letter.fill("AB");
            await letter.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported appendix sequence", original, await save(page));

            await openLayout();
            await letter.fill("AB");
            await apply();
            const saved = await save(page);
            assertSaved("write only the standard appendix sequence seed", changed, saved);
            await checkLabels("AB", "AC");
            await undo();
            assertSaved("Undo restores the exact seed reference", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the explicit seed", changed, await save(page));

            await open(page, "first-appendix-letter-reopened", saved, heading);
            await openLayout();
            assert.equal(await letter.inputValue(), "AB");
            await form.getByRole("button", {name: "Reset first appendix letter", exact: true}).click();
            await apply();
            assertSaved("reset restores the standard appendix sequence", document(), await save(page));
            await checkLabels("A", "B");
        },
    }, {
        id: "choose-document-admonition-captions",
        async run(page) {
            const heading = "Equipment reference";
            const attributes = ":back-cover-image: none\n:!icons:\n:advisory-name: Advisory\n:note-caption: {advisory-name}  \n:tip-caption: Shortcut\n";
            const body = "NOTE: Record the pressure.\n\nTIP: Reverse the shutter.\n\nIMPORTANT: Verify that the stop control is active.\n\nCAUTION: A warm cover requires a glove.\n\nWARNING: The isolation handle could move.\n\n:warning-caption: Local warning\n\nWARNING: Apply the local procedure.  \n";
            const update = attributes.replace("{advisory-name}", "pass:specialcharacters[Service]")
                .replace(":tip-caption: Shortcut", ":tip-caption: pass:specialcharacters[Reminder]")
                + ":important-caption: pass:specialcharacters[Required]\n:caution-caption: pass:specialcharacters[Handling]\n:warning-caption: pass:specialcharacters[Care <12> & {review}]\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const changed = documentBytes(heading, update, body, "crlf");
            const reset = documentBytes(heading, update
                .replace(":note-caption: pass:specialcharacters[Service]  \n", "")
                .replace(":warning-caption: pass:specialcharacters[Care <12> & {review}]\n", ""), body, "crlf");
            const form = page.getByRole("form", { name: "PDF publishing layout", exact: true });
            const canvas = page.frameLocator(".preview > iframe");
            const kinds = ["Note", "Tip", "Important", "Caution", "Warning"];
            const captions = kinds.map(kind => form.getByLabel(`${kind} caption`, { exact: true }));
            const values = ["Service", "Reminder", "Required", "Handling", "Care <12> & {review}"];
            const openCaptions = async () => {
                await page.getByRole("button", { name: "PDF publishing layout…", exact: true }).click();
                await form.getByText("Admonition captions", { exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply publishing layout", exact: true }).click();
                try {
                    await form.waitFor({ state: "hidden" });
                } catch (error) {
                    const alerts = await form.getByRole("alert").allTextContents();
                    if (alerts.length) throw new Error(alerts.join("\n"), { cause: error });
                    throw error;
                }
            };
            const verify = async (expected, published = true) => {
                const messages = ["Record the pressure.", "Reverse the shutter.", "Verify that the stop control is active.",
                    "A warm cover requires a glove.", "The isolation handle could move.", "Apply the local procedure."];
                const labels = canvas.locator(".admonitionblock td.icon .title");
                await labels.first().filter({ hasText: exactText(expected[0]) }).waitFor();
                assert.deepEqual(await labels.allTextContents(), [...expected, "Local warning"]);
                if (!pdfPreview || !published) return;
                const text = extractPdfText(await publishedPdf(page)).replace(/\s+/g, " ");
                [...expected, "Local warning"].forEach((caption, index) => {
                    assert(text.includes(`${caption.toUpperCase()} ${messages[index]}`), text);
                });
            };

            await open(page, "preserve-imported-admonition-captions", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await verify(["Advisory", "Shortcut", "Important", "Caution", "Warning"]);
            await openCaptions();
            assert.deepEqual(await Promise.all(captions.map(input => input.inputValue())), ["Advisory", "Shortcut", "", "", ""]);
            await apply();
            assertSaved("preserve the original caption reference and unset icons", original, await save(page));

            await openCaptions();
            await captions[0].fill("Discarded label");
            await page.keyboard.press("Escape");
            await form.waitFor({ state: "hidden" });
            assertSaved("Escape keeps all caption values", original, await save(page));

            await openCaptions();
            for (const [index, input] of captions.entries()) await input.fill(values[index]);
            await apply();
            assertSaved("set only the five native admonition captions", changed, await save(page));
            await verify(values);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the grouped caption change", original, await save(page));
            await verify(["Advisory", "Shortcut", "Important", "Caution", "Warning"], false);
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            const saved = await save(page);
            assertSaved("redo the grouped caption change", changed, saved);

            await open(page, "reopened-admonition-captions", saved, heading);
            await openCaptions();
            assert.deepEqual(await Promise.all(captions.map(input => input.inputValue())), values);
            await form.getByRole("button", { name: "Reset Note caption", exact: true }).click();
            await captions[4].fill("");
            await apply();
            assertSaved("restore only the selected captions and retain the body-local override", reset, await save(page));
            await verify(["Note", "Reminder", "Required", "Handling", "Warning"]);

            const withFont = update.replace(":!icons:", ":icons: font");
            await open(page, "caption-edits-keep-font-icons", documentBytes(heading, withFont, body, "crlf"), heading);
            await openCaptions();
            assert.equal(await captions[0].inputValue(), "Service");
            await captions[0].fill("Report");
            await apply();
            const iconSource = documentBytes(heading, withFont.replace("pass:specialcharacters[Service]", "pass:specialcharacters[Report]"), body, "crlf");
            assertSaved("set the caption while retaining document font icons", iconSource, await save(page));
            assert.equal(await canvas.locator(".admonitionblock.note td.icon .fa.icon-note").getAttribute("title"), "Report");
            assert.equal(await canvas.locator(".admonitionblock td.icon .title").count(), 0);
            if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                const printed = execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, sys
from pypdf import PdfReader
print(PdfReader(io.BytesIO(sys.stdin.buffer.read())).pages[0].extract_text())
`], { input: await publishedPdf(page), encoding: "utf8" });
                assert.match(printed, /\uf05a Record the pressure\./);
                assert.match(printed, /\uf071 The isolation handle could move\./);
            }
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "hide-and-restore-an-admonition-caption",
        async run(page) {
            const heading = "Equipment reference";
            const attributes = ":back-cover-image: none\n:!icons:\n:warning-word: Alert\n:warning-caption: {warning-word}  \n";
            const body = "WARNING: Use the fixture.\n\nNOTE: Check the result.\n\n:warning-caption: Local alert\n\nWARNING: Inspect the fixture.  \n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const hidden = documentBytes(heading, attributes.replace("{warning-word}", ""), body, "crlf");
            const restored = documentBytes(heading, attributes.replace(":warning-caption: {warning-word}  \n", ""), body, "crlf");
            const form = page.getByRole("form", { name: "PDF publishing layout", exact: true });
            const check = form.getByLabel("Hide Warning caption", { exact: true });
            const caption = form.getByLabel("Warning caption", { exact: true });
            const canvas = page.frameLocator(".preview > iframe");
            const openCaptions = async () => {
                await page.getByRole("button", { name: "PDF publishing layout…", exact: true }).click();
                await form.getByText("Admonition captions", { exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply publishing layout", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            const verify = async (label, checkPdf) => {
                const warnings = canvas.locator(".admonitionblock.warning td.icon .title");
                await page.waitForFunction(expected => document.querySelector(".preview > iframe")?.contentDocument
                    ?.querySelector(".admonitionblock.warning td.icon .title")?.textContent === expected, label);
                assert.deepEqual(await warnings.allTextContents(), [label, "Local alert"]);
                assert.equal(await canvas.locator(".admonitionblock.note td.icon .title").textContent(), "Note");
                if (!pdfPreview || !checkPdf) return;
                const text = extractPdfText(await publishedPdf(page)).replace(/\s+/g, " ");
                assert(text.includes("NOTE Check the result."), text);
                assert(text.includes("LOCAL ALERT Inspect the fixture."), text);
                if (label) assert(text.includes(`${label.toUpperCase()} Use the fixture.`), text);
                else {
                    assert(text.includes("Use the fixture."), text);
                    assert.doesNotMatch(text, /(?:\bALERT|\bWARNING) Use the fixture\./);
                }
            };

            await open(page, "hide-a-native-admonition-caption", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await verify("Alert", true);
            await openCaptions();
            assert.equal(await caption.inputValue(), "Alert");
            await check.check();
            await check.uncheck();
            assert.equal(await caption.inputValue(), "Alert");
            await check.check();
            assert.equal(await caption.isDisabled(), true);
            await page.keyboard.press("Escape");
            await form.waitFor({ state: "hidden" });
            assertSaved("Escape preserves the imported label reference", original, await save(page));

            await openCaptions();
            await check.check();
            await apply();
            assertSaved("hide one caption with a portable empty declaration", hidden, await save(page));
            await verify("", true);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("Undo restores the original caption reference", original, await save(page));
            await verify("Alert", false);
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            const saved = await save(page);
            assertSaved("Redo reapplies only the blank warning caption", hidden, saved);

            await open(page, "reopened-hidden-native-admonition-caption", saved, heading);
            await openCaptions();
            assert.equal(await check.isChecked(), true);
            await form.getByRole("button", { name: "Reset Warning caption", exact: true }).click();
            await apply();
            assertSaved("restore only the warning caption default", restored, await save(page));
            await verify("Warning", true);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "set-document-icon-display-mode",
        async run(page) {
            const heading = "Equipment symbols";
            const body = "WARNING: Use the fixture.  \n";
            const document = (display) => documentBytes(heading,
                ":back-cover-image: none\n:title-page-background-image: none\n:icon-style: font\n" +
                (display ? `${display}\n` : "") +
                ":iconsdir: assets/symbols\n:icontype: png\n:warning-caption: Alert\n", body, "crlf");
            const original = document(":icons: {icon-style}  ");
            const text = document(":!icons:  ");
            const images = document(":icons: image  ");
            const fallback = document("");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const display = form.getByRole("combobox", {name: "Icon display", exact: true});
            const canvas = page.frameLocator(".preview > iframe");
            const label = canvas.locator(".admonitionblock.warning td.icon");
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
                await form.getByText("Document icons", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const redo = () => page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            const pdfContent = async mode => {
                if (!pdfPreview) return;
                const pdf = await publishedPdf(page);
                const content = extractPdfText(pdf);
                assert.match(content, /Use the fixture\./);
                if (mode === "font") assert.match(content, /\uf071/);
                if (mode === "text") assert.match(content, /\bALERT\b/);
                if (mode === "image" && process.env.PDF_TEST_ICON_ASSET && process.env.PDF_GEOMETRY_PYTHON) {
                    assert.doesNotMatch(content, /\bALERT\b|\uf071/);
                    assert(publishedIconArtwork(pdf).images.some(([width, height]) => width === 19 && height === 13));
                }
            };

            await open(page, "preserve-imported-icon-display", original, heading);
            await openLayout();
            assert.equal(await display.inputValue(), "font");
            await apply();
            assertSaved("the icon display attribute reference survives a no-op apply", original, await save(page));
            await label.locator("i.fa.icon-warning").waitFor();
            await pdfContent("font");

            await openLayout();
            await display.selectOption("text");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported icon setting", original, await save(page));
            await openLayout();
            await display.selectOption("text");
            await apply();
            assertSaved("use text while keeping the imported icon folder and file type", text, await save(page));
            assert.match(await label.locator(".title").ariaSnapshot(), /Alert/);
            await pdfContent("text");

            await openLayout();
            await display.selectOption("image");
            await apply();
            const saved = await save(page);
            assertSaved("change only the native icon setting to image files", images, saved);
            const image = label.getByRole("img", {name: "Alert", exact: true});
            assert.equal(await image.getAttribute("src"), "assets/symbols/warning.png");
            if (process.env.PDF_TEST_ICON_ASSET) {
                await image.evaluate(element => element.decode());
                assert.deepEqual(await image.evaluate(element => [element.naturalWidth, element.naturalHeight]), [19, 13]);
            }
            await pdfContent("image");
            await undo();
            assertSaved("Undo restores explicit text labels", text, await save(page));
            await redo();
            assertSaved("Redo restores image files", images, await save(page));

            await open(page, "reopened-icon-display", saved, heading);
            await openLayout();
            assert.equal(await display.inputValue(), "image");
            await display.selectOption("");
            await apply();
            assertSaved("restore the publishing default without removing any icon assets", fallback, await save(page));
            assert.match(await label.locator(".title").ariaSnapshot(), /Alert/);
            await pdfContent("text");
        },
    }, ...(process.env.PDF_TEST_INLINE_IMAGE_ICONS ? [{
        id: "edit-a-local-image-icon",
        async run(page) {
            const heading = "Equipment symbols in the manual";
            const attributes = ":icons: image\n:iconsdir: assets/symbols\n:icontype: png\n" +
                ":back-cover-image: none\n:title-page-background-image: none\n";
            const body = "Inspect *this* icon:warning[alt='Original alert',title=Machine marker,custom='keep,exact'] with _care_.  \n\n" +
                "Missing icon:not-present[alt='Unavailable marker',title=Missing marker].\n\n" +
                "ifdef::backend-html5[]\nExternal icon:https://example.test/off-site-icon[alt='Off-site marker'].\nendif::[]\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const expected = documentBytes(heading, attributes,
                body.replace("icon:warning[alt='Original alert'", "icon:gauge[alt='Gauge target'"), "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const form = page.getByRole("form", {name: "Edit icon", exact: true});
            const target = canvas.locator('[aria-label="Icon Machine marker"][data-edit-inline-macro]');
            const name = form.getByLabel("Icon name", {exact: true});
            const alt = form.getByRole("textbox", {name: "Alternative text", exact: true});
            const offSite = [];
            page.on("request", request => {
                if (new URL(request.url()).hostname === "example.test") offSite.push(request.url());
            });
            const verify = async (targetAlt, imageName, width) => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                const image = target.getByRole("img", {name: targetAlt, exact: true});
                await image.waitFor();
                assert.deepEqual(await image.evaluate(async element => {
                    await element.decode();
                    return [element.naturalWidth, element.naturalHeight, new URL(element.src).pathname];
                }), [width, 13, `/_ade-project/Documents/assets/symbols/${imageName}.png`]);
                await canvas.getByText("[Unavailable marker]", {exact: true}).waitFor();
                await canvas.getByText("[Off-site marker]", {exact: true}).waitFor();
                assert.deepEqual(offSite, []);
                assert.equal(await canvas.locator(".paragraph strong").textContent(), "this");
                assert.equal(await canvas.locator(".paragraph em").textContent(), "care");
                if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                    const pdf = await publishedPdf(page);
                    assert(publishedIconArtwork(pdf).images.some(([pixels, height]) => pixels === width && height === 13));
                    assert.match(extractPdfText(pdf), /Missing\s*\[not-present\]/);
                }
            };

            await open(page, "edit-project-image-icon", original, heading);
            await verify("Original alert", "warning", 19);
            await target.press("Alt+Enter");
            assert.equal(await name.inputValue(), "warning");
            assert.equal(await alt.inputValue(), "Original alert");
            await alt.fill("Discarded image text");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel file icon changes", original, await save(page));

            await target.press("Alt+Enter");
            await name.fill("gauge");
            await alt.fill("Gauge target");
            await form.getByRole("button", {name: "Apply icon", exact: true}).click();
            await form.waitFor({state: "hidden"});
            const saved = await save(page);
            assertSaved("change only the file icon name and alternative text", expected, saved);
            await verify("Gauge target", "gauge", 23);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the original file icon and text", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies only the file icon changes", expected, await save(page));

            await open(page, "reopen-project-image-icon", saved, heading);
            await verify("Gauge target", "gauge", 23);
            await target.press("Alt+Enter");
            assert.equal(await name.inputValue(), "gauge");
            assert.equal(await alt.inputValue(), "Gauge target");
            await page.keyboard.press("Escape");
            assertSaved("reopen the exact file icon attributes", expected, await save(page));
        },
    }, {
        id: "choose-a-project-image-icon",
        async run(page) {
            const heading = "Equipment symbols in the manual";
            const attributes = ":icons: image\n:iconsdir: assets/symbols\n:icon-format: png\n:icontype: jpg\n" +
                ":back-cover-image: none\n:title-page-background-image: none\n";
            const body = "Project equipment labels.\n\n:icontype: {icon-format}\n\n" +
                "Keep icon:warning[alt='Original alert'] near icon:not-present[alt='Replacement marker',title=Machine marker,custom='keep,exact'].  \n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const changed = documentBytes(heading, attributes, body.replace("icon:not-present[", "icon:gauge["), "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const form = page.getByRole("form", {name: "Edit icon", exact: true});
            const target = canvas.locator('[aria-label="Icon Machine marker"][data-edit-inline-macro]');
            const chooser = form.getByRole("group", {name: "Project file chooser", exact: true});
            const filter = chooser.getByRole("searchbox", {name: "Filter files in this folder", exact: true});
            const name = form.getByLabel("Icon name", {exact: true});
            const alt = form.getByRole("textbox", {name: "Alternative text", exact: true});
            const openPicker = async () => {
                await form.getByRole("button", {name: "Choose project icon file…", exact: true}).click();
                for (const folder of ["Documents", "assets", "symbols"]) {
                    await chooser.getByRole("button", {name: `Open ${folder}`, exact: true}).click();
                }
                await chooser.getByRole("button", {name: "Choose warning.png", exact: true}).waitFor();
            };
            const selectFile = async filename => {
                await openPicker();
                await filter.fill(filename);
                await chooser.getByRole("button", {name: `Choose ${filename}`, exact: true}).waitFor();
                await filter.press("Enter");
                await chooser.waitFor({state: "hidden"});
            };

            await open(page, "choose-project-image-icon", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await target.getByText("[Replacement marker]", {exact: true}).waitFor();
            await target.press("Alt+Enter");
            assert.equal(await name.inputValue(), "not-present");
            assert.equal(await alt.inputValue(), "Replacement marker");
            await openPicker();
            await filter.press("Escape");
            await chooser.waitFor({state: "hidden"});
            assert.equal(await form.isVisible(), true);
            assert.equal(await name.inputValue(), "not-present");

            await selectFile("gauge.jpg");
            assert.match(await form.getByRole("alert").textContent(), /Choose a \.png file from the current icon folder/);
            assert.equal(await name.inputValue(), "not-present");
            await selectFile("gauge.png");
            assert.equal(await name.inputValue(), "gauge");
            assert.equal(await alt.inputValue(), "Replacement marker");
            await form.getByRole("button", {name: "Apply icon", exact: true}).click();
            await form.waitFor({state: "hidden"});
            const saved = await save(page);
            assertSaved("choose a matching project file without changing alt or the active type", changed, saved);
            const image = target.getByRole("img", {name: "Replacement marker", exact: true});
            await image.waitFor();
            assert.deepEqual(await image.evaluate(async element => {
                await element.decode();
                return [element.naturalWidth, element.naturalHeight];
            }), [23, 13]);
            if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                const pdf = await publishedPdf(page);
                assert.deepEqual(publishedIconArtwork(pdf).images.toSorted((a, b) => a[0] - b[0]), [[19, 13], [23, 13]]);
            }
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the missing icon reference", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies only the selected file name", changed, await save(page));

            await open(page, "reopen-chosen-project-image-icon", saved, heading);
            await target.press("Alt+Enter");
            assert.equal(await name.inputValue(), "gauge");
            assert.equal(await alt.inputValue(), "Replacement marker");
            await page.keyboard.press("Escape");
            assertSaved("reopen keeps the file name and its exact attributes", changed, await save(page));
        },
    }] : []), {
        id: "edit-native-alternative-text-for-icon-fallbacks",
        async run(page) {
            const heading = "Equipment symbols and instructions";
            const body = "Read *this* icon:unavailable-fixture[alt='{icon-alt}',title=Tool marker,custom='keep,exact'] near _that_.  \n";
            const revised = body.replace("{icon-alt}", "Inspect before service");
            const canvas = page.frameLocator(".preview > iframe");
            const form = page.getByRole("form", {name: "Edit icon", exact: true});
            const alt = form.getByRole("textbox", {name: "Alternative text", exact: true});
            const target = text => canvas.locator(`[aria-label="Icon ${text}"][data-edit-inline-macro]`);
            const verify = async text => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await target(text).getByText(`[${text}]`, {exact: true}).waitFor();
                assert.match(await target(text).ariaSnapshot(), new RegExp(text));
                assert.equal(await canvas.locator(".paragraph strong").textContent(), "this");
                assert.equal(await canvas.locator(".paragraph em").textContent(), "that");
                if (pdfPreview) {
                    assert(extractPdfText(await publishedPdf(page)).includes(`[${text}]`));
                }
            };
            for (const [mode, declaration] of [["text", ":!icons:"], ["missing-font", ":icons: font"]]) {
                const attributes = ":icon-alt: Machine ready\n" + declaration + "\n" +
                    ":back-cover-image: none\n:title-page-background-image: none\n";
                const original = documentBytes(heading, attributes, body, "crlf");
                const changed = documentBytes(heading, attributes, revised, "crlf");
                await open(page, `${mode}-icon-alternative-text`, original, heading);
                await verify("Machine ready");
                await target("Machine ready").press("Alt+Enter");
                assert.equal(await alt.inputValue(), "Machine ready");
                await form.getByRole("button", {name: "Apply icon", exact: true}).click();
                await form.waitFor({state: "hidden"});
                assertSaved("applying without a change keeps the alternate text reference", original, await save(page));

                await target("Machine ready").press("Alt+Enter");
                await alt.fill("Discarded label");
                await page.keyboard.press("Escape");
                await form.waitFor({state: "hidden"});
                assertSaved("cancel the alternate text", original, await save(page));

                await target("Machine ready").press("Alt+Enter");
                await alt.fill("Inspect before service");
                await form.getByRole("button", {name: "Apply icon", exact: true}).click();
                await form.waitFor({state: "hidden"});
                const saved = await save(page);
                assertSaved("replace only the displayed alternate text", changed, saved);
                await verify("Inspect before service");
                await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
                assertSaved("Undo restores the exact referred label", original, await save(page));
                await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
                assertSaved("Redo puts back only the edited label", changed, await save(page));

                await open(page, `${mode}-icon-alternate-text-reopened`, saved, heading);
                await target("Inspect before service").press("Alt+Enter");
                assert.equal(await alt.inputValue(), "Inspect before service");
                await page.keyboard.press("Escape");
                assertSaved("reopen the exact alternate text", changed, await save(page));
            }
        },
    }, {
        id: "display-admonition-captions-and-font-icons",
        async run(page) {
            const heading = "Equipment reference";
            const attributes = ":warning-caption: Alert\n";
            const body = "WARNING: Use the fixture.\n\nNOTE: Check the result.\n";
            const canvas = page.frameLocator(".preview > iframe");
            const plain = canvas.locator(".admonitionblock.warning td.icon .title");
            const appearance = async (control) => control.evaluate(element => {
                const view = element.ownerDocument.defaultView;
                return {
                    size: Number.parseFloat(view.getComputedStyle(element).fontSize),
                    icon: view.getComputedStyle(element, "::before").content,
                };
            });
            await open(page, "show-configured-caption-text", documentBytes(heading, attributes, body, "crlf"), heading);
            assert.equal(await plain.textContent(), "Alert");
            assert.match(await plain.ariaSnapshot(), /Alert/);
            assert((await appearance(plain)).size > 0, "The configured warning label is visible text.");
            assert.equal((await appearance(plain)).icon, "none");

            const blank = attributes.replace("Alert", "");
            await open(page, "blank-caption-keeps-only-content", documentBytes(heading, blank, body, "crlf"), heading);
            assert.equal(await plain.textContent(), "");
            assert.equal((await appearance(plain)).icon, "none");
            assert.equal(await canvas.locator(".admonitionblock.warning td.content").textContent().then(text => text.trim()), "Use the fixture.");

            await open(page, "font-icons-are-visible-offline", documentBytes(heading, attributes + ":icons: font\n", body, "crlf"), heading);
            const icon = canvas.locator(".admonitionblock.warning td.icon .fa.icon-warning");
            assert.equal(await icon.getAttribute("title"), "Alert");
            assert.match((await appearance(icon)).icon, /⚠/);
            assert.match(await icon.ariaSnapshot(), /Alert/);
            assert.equal(await plain.count(), 0);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, ...(process.env.PDF_TEST_PROJECT_ICONS ? [{
        id: "choose-project-icon-folder-and-file-type",
        async run(page) {
            const heading = "Native project icon files";
            const attrs = ":back-cover-image: none\n:title-page-background-image: none\n:imagesdir: fallback-art\n" +
                ":folder-choice: assets/symbols\n:file-choice: png\n:icons: image\n:iconsdir: {folder-choice}  \n:icontype: {file-choice}  \n:warning-caption: Alert\n";
            const body = "WARNING: Use the fixture.  \n";
            const original = documentBytes(heading, attrs, body, "crlf");
            const selected = documentBytes(heading, attrs.replace("{folder-choice}", "../alternate-icons").replace("{file-choice}", "jpg"), body, "crlf");
            const defaults = documentBytes(heading, attrs.replace(":iconsdir: {folder-choice}  \n:icontype: {file-choice}  \n", ""), body, "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const icon = canvas.getByRole("img", {name: "Alert", exact: true});
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const browse = form.getByRole("button", {name: "Choose icon folder from project…", exact: true});
            const chooser = page.getByRole("group", {name: "Project file chooser", exact: true});
            const fileType = form.getByRole("combobox", {name: "Icon file type", exact: true});
            const folder = form.getByLabel("Icon folder", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
                await form.getByText("Document icons", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const verify = async (target, pixels) => {
                await page.waitForFunction(({target, pixels}) => {
                    const image = document.querySelector(".preview > iframe")?.contentDocument
                        ?.querySelector(".admonitionblock.warning td.icon img");
                    return image?.src.endsWith(target) && image.naturalWidth === pixels;
                }, {target, pixels});
                assert.equal(await icon.evaluate(image => image.naturalHeight), 13);
                const pdf = await publishedPdf(page);
                const text = extractPdfText(pdf);
                assert.match(text, /Use the fixture\./);
                assert.doesNotMatch(text, /ALERT/i);
                const artwork = publishedIconArtwork(pdf);
                if (target.endsWith(".svg")) assert.equal(artwork.svgFill, true);
                else assert(artwork.images.some(([width, height]) => width === pixels && height === 13));
            };

            await canvas.getByRole("heading", {level: 1, name: heading, exact: true}).waitFor();
            await openLayout();
            assert.equal(await folder.textContent(), "assets/symbols");
            assert.equal(await fileType.inputValue(), "saved");
            assert.equal(await fileType.locator("option:checked").textContent(), "Current file type (png)");
            await browse.click();
            await chooser.getByRole("searchbox").press("Escape");
            await chooser.waitFor({state: "hidden"});
            assert(await browse.evaluate(button => button === button.ownerDocument.activeElement));
            await apply();
            assertSaved("the two imported icon references remain byte exact", original, await save(page));
            await verify("assets/symbols/warning.png", 19);

            await openLayout();
            await browse.click();
            await chooser.getByRole("button", {name: "Open alternate-icons", exact: true}).click();
            await chooser.getByText("alternate-icons", {exact: true}).waitFor();
            await chooser.getByRole("button", {name: "Choose this folder", exact: true}).click();
            assert.equal(await folder.textContent(), "../alternate-icons");
            await fileType.selectOption("jpg");
            await apply();
            const saved = await save(page);
            assertSaved("only the icon folder and image type change", selected, saved);
            await verify("alternate-icons/warning.jpg", 27);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("one Undo restores both references", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies both icon properties", selected, await save(page));

            await open(page, "reopen-project-icons", saved, heading);
            await openLayout();
            assert.equal(await folder.textContent(), "../alternate-icons");
            assert.equal(await fileType.inputValue(), "jpg");
            await fileType.selectOption("svg");
            await apply();
            assertSaved("choosing SVG changes the file extension only",
                Buffer.from(selected.toString().replace(":icontype: jpg", ":icontype: svg")), await save(page));
            await verify("alternate-icons/warning.svg", 41);

            await openLayout();
            await form.getByRole("button", {name: "Use default icon folder", exact: true}).click();
            await fileType.selectOption("");
            await apply();
            assertSaved("reset restores the publisher’s default icons directory", defaults, await save(page));
            await verify("images/icons/warning.png", 31);

            const guarded = documentBytes(heading, attrs.replace("{folder-choice}", "https://example.test/icons"), body, "crlf");
            const unexpected = [];
            await page.route("https://example.test/**", route => { unexpected.push(route.request().url()); return route.abort(); });
            await open(page, "preserve-imported-external-icon-folder", guarded, heading);
            assert.equal(await canvas.locator(".admonitionblock.warning td.icon .title").textContent(), "Alert");
            await openLayout();
            assert.equal(await folder.textContent(), "https://example.test/icons");
            await apply();
            assertSaved("an existing external icon folder remains byte exact", guarded, await save(page));
            assert.deepEqual(unexpected, []);
            if (process.env.PDF_TEST_ICON_SPACE_GUARD) {
                await open(page, "preserve-document-on-unpublishable-icon-folder", original, heading);
                await openLayout();
                await browse.click();
                await chooser.getByRole("button", {name: "Open spaced icons", exact: true}).click();
                await chooser.getByText("spaced icons", {exact: true}).waitFor();
                await chooser.getByRole("button", {name: "Choose this folder", exact: true}).click();
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                assert.match(await form.getByRole("alert").textContent(), /PDF publisher cannot load image icons.*path containing spaces/);
                await page.keyboard.press("Escape");
                await form.waitFor({state: "hidden"});
                assertSaved("an unsupported folder choice leaves the source intact", original, await save(page));
            }
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }] : []), {
        id: "edit-link-and-style-on-inline-font-icon",
        async run(page) {
            const heading = "Equipment icon properties";
            const attributes = ":icons: font\n:back-cover-image: none\n:title-page-background-image: none\n";
            const beforeLink = "https://example.test/initial";
            const afterLink = "https://example.test/updated?q=a&state=on";
            const originalIcon = `icon:check[size='2x', title="Verify, then continue", role=big, link="${beforeLink}", window=&#95;blank, opts=nofollow, custom='keep,exact']`;
            const editedIcon = `icon:check[size='fw', title="Continue &#91;securely&#93;", role=small, link="${afterLink}", window=&#95;self, opts=nofollow, custom='keep,exact']`;
            const document = raw => documentBytes(heading, attributes, `Keep *accent* ${raw} and _marked_ on the page.  \n`, "crlf");
            const original = document(originalIcon);
            const changed = document(editedIcon);
            const canvas = page.frameLocator(".preview > iframe");
            const editButton = canvas.getByRole("button", {name: "Edit inline element", exact: true});
            const icon = canvas.locator("[data-edit-inline-macro]:has(i.fa-check)");
            const glyph = icon.locator("i.fa-check");
            const link = icon.locator("a.image");
            const form = page.getByRole("form", {name: "Edit icon", exact: true});
            const name = form.getByLabel("Icon name", {exact: true});
            const size = form.getByRole("combobox", {name: "Icon size", exact: true});
            const role = form.getByLabel("Icon roles", {exact: true});
            const linkValue = form.getByLabel("Icon link destination", {exact: true});
            const tooltip = form.getByLabel("Link tooltip", {exact: true});
            const window = form.getByRole("combobox", {name: "Open link in", exact: true});
            const openIcon = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await icon.hover();
                await editButton.waitFor();
                assert.equal(await editButton.count(), 1);
                await editButton.click();
                await form.getByText("Link behavior", {exact: true}).click();
                assert.equal(await name.inputValue(), "check");
            };
            const verify = async (target, newWindow, glyphSize, glyphRole, title, checkPdf) => {
                assert.equal(await link.getAttribute("href"), target);
                assert.equal(await link.getAttribute("target"), newWindow);
                assert.match(await glyph.getAttribute("class"), new RegExp(`\\bfa-${glyphSize}\\b`));
                assert.equal(await glyph.getAttribute("title"), title);
                assert.equal(await icon.evaluate((element, expected) => element.classList.contains(expected)
                    || !!element.querySelector(`.icon.${expected}`), glyphRole), true);
                assert.match(await icon.ariaSnapshot(), new RegExp(title.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
                assert.equal(await canvas.locator(".paragraph p strong").textContent(), "accent");
                assert.equal(await canvas.locator(".paragraph p em").textContent(), "marked");
                if (!checkPdf || !pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return null;
                const pdf = await publishedPdf(page);
                const published = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pages = PdfReader(io.BytesIO(sys.stdin.buffer.read())).pages
sizes = []
def visit(text, current, matrix, font, size):
    if chr(0xf00c) in text:
        sizes.append(size)
text = ' '.join(page.extract_text(visitor_text=visit) for page in pages)
links = [annotation.get_object().get('/A', {}).get('/URI') for page in pages for annotation in page.get('/Annots', [])]
print(json.dumps(dict(sizes=sizes, links=links, text=text)))
`], {input: pdf, encoding: "utf8"}));
                assert.deepEqual(published.links, [target]);
                assert.match(published.text, /Keep accent\s*\uf00c\s*and marked on the page\./);
                assert.equal(published.sizes.length, 1);
                return published.sizes[0];
            };

            await open(page, "preserve-imported-inline-font-icon", original, heading);
            const printSize = await verify(beforeLink, "_blank", "2x", "big", "Verify, then continue", true);
            await openIcon();
            assert.equal(await size.inputValue(), "2x");
            assert.equal(await role.inputValue(), "big");
            assert.equal(await linkValue.inputValue(), beforeLink);
            assert.equal(await tooltip.inputValue(), "Verify, then continue");
            assert.equal(await window.inputValue(), "_blank");
            await tooltip.fill("Discarded tooltip");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape preserves the entire linked icon", original, await save(page));

            await openIcon();
            await size.selectOption("fw");
            await role.fill("small");
            await linkValue.fill(afterLink);
            await tooltip.fill("Continue [securely]");
            await window.selectOption("_self");
            await form.getByRole("button", {name: "Apply icon", exact: true}).click();
            await form.waitFor({state: "hidden"});
            const saved = await save(page);
            assertSaved("preserve adjacent marks, attribute order, quotes, and the unknown icon property", changed, saved);
            const revisedSize = await verify(afterLink, "_self", "fw", "small", "Continue [securely]", true);
            if (printSize !== null) assert(revisedSize < printSize);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the linked icon and exact surrounding text", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies only the selected icon properties", changed, await save(page));
            await open(page, "reopened-inline-font-icon", saved, heading);
            await openIcon();
            assert.equal(await size.inputValue(), "fw");
            assert.equal(await tooltip.inputValue(), "Continue [securely]");
            assert.equal(await window.inputValue(), "_self");
            assert.equal(await linkValue.inputValue(), afterLink);
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assert.equal(await page.locator("textarea.source").isVisible(), false);

            await page.route(url => url.href === afterLink, route => route.fulfill({
                contentType: "text/html", body: "<p>Icon destination reached.</p>",
            }));
            await link.press("Enter");
            await canvas.getByText("Icon destination reached.", {exact: true}).waitFor();
        },
    }, {
        id: "render-publisher-font-icons-offline",
        async run(page) {
            const heading = "Offline equipment symbols";
            const attributes = ":icons: font\n:icon-set: fas\n:back-cover-image: none\n:title-page-background-image: none\n";
            const body = "Ordinary icon:check[], double icon:check[2x], and fixed icon:check[fw,alt=Inspection passed,title=Show details].\n\n" +
                "Outlined icon:heart@far[title=Outlined heart] and brand icon:github[set=fab, title=GitHub mark].\n\n" +
                "Unavailable icon:example-nonexistent-glyph[].  \n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const externalFonts = [];
            await page.route("**/*", route => {
                if (route.request().resourceType() === "font") {
                    externalFonts.push(route.request().url());
                    return route.abort();
                }
                return route.continue();
            });
            await open(page, "render-font-icons-without-network", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await page.waitForFunction(() => {
                const root = document.querySelector(".preview > iframe")?.contentDocument?.documentElement;
                return ["Solid", "Regular", "Brands"].every(face => root?.dataset[`adeFont${face}`] === "ready");
            });

            const check = canvas.locator("i.fa-check[data-ade-icon-face='fas']");
            assert.equal(await check.count(), 3);
            const sizes = await check.evaluateAll(icons => icons.map(icon => ({
                glyph: icon.querySelector(".ade-icon-glyph").textContent,
                width: icon.getBoundingClientRect().width,
                fontSize: Number.parseFloat(icon.ownerDocument.defaultView.getComputedStyle(icon).fontSize),
            })));
            assert.deepEqual(sizes.map(icon => icon.glyph), ["\uf00c", "\uf00c", "\uf00c"]);
            assert.match(await check.last().ariaSnapshot(), /Inspection passed/);
            assert.equal(await check.last().getAttribute("title"), "Show details");
            assert(Math.abs(sizes[1].width / sizes[0].width - 2) < 0.1);
            assert(Math.abs(sizes[2].width - sizes[2].fontSize) < 0.1);
            const regular = canvas.locator("i[data-ade-icon-face='far']");
            const brands = canvas.locator("i[data-ade-icon-face='fab']");
            assert.equal(await regular.locator(".ade-icon-glyph").textContent(), "\uf004");
            assert.equal(await brands.locator(".ade-icon-glyph").textContent(), "\uf09b");
            assert.match(await regular.ariaSnapshot(), /Outlined heart/);
            assert.doesNotMatch(await regular.ariaSnapshot(), /\uf004/);
            assert.match(await brands.ariaSnapshot(), /GitHub mark/);
            assert.match(await canvas.locator(".paragraph").last().textContent(), /\[example nonexistent glyph\]/);
            assert.deepEqual(externalFonts, []);
            assertSaved("the real offline fonts preserve all original icon markup", original, await save(page));

            if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                const pdf = await publishedPdf(page);
                const proof = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pages = PdfReader(io.BytesIO(sys.stdin.buffer.read())).pages
output = []
def visit(text, current, matrix, font, size):
    output.extend((ord(char), str(font.get('/BaseFont')), size) for char in text
                  if font and ord(char) in [0xf00c, 0xf004, 0xf09b])
for page in pages:
    page.extract_text(visitor_text=visit)
print(json.dumps(output))
`], {input: pdf, encoding: "utf8"}));
                assert.equal(proof.filter(([value]) => value === 0xf00c).length, 3);
                assert(proof.some(([value, name]) => value === 0xf004 && name.includes("Regular")));
                assert(proof.some(([value, name]) => value === 0xf09b && name.includes("Brands")));
            }
        },
    }, {
        id: "resolve-legacy-font-icon-names-offline",
        async run(page) {
            const heading = "Equipment symbols in archived manuals";
            const attributes = ":icons: font\n:back-cover-image: none\n:title-page-background-image: none\n";
            const body = "Plain icon:heart[], selected icon:heart@far[], outlined icon:star-o[], " +
                "settings icon:gear[title=Adjust the settings], and addition icon:plus[].  \n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const expected = [["fas", 0xf004], ["far", 0xf004], ["far", 0xf005], ["fas", 0xf013], ["fas", 0xf067]];
            await open(page, "resolve-legacy-font-icons", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            const glyphs = canvas.locator("i[data-ade-icon-face] > .ade-icon-glyph");
            await glyphs.last().waitFor();
            assert.deepEqual(await glyphs.evaluateAll(elements => elements.map(glyph => [
                glyph.parentElement.dataset.adeIconFace, glyph.textContent.codePointAt(0),
            ])), expected);
            const settings = canvas.locator('[aria-label="Icon Adjust the settings"][data-edit-inline-macro]');
            await settings.press("Alt+Enter");
            const properties = page.getByRole("form", {name: "Edit icon", exact: true});
            assert.equal(await properties.getByLabel("Icon name", {exact: true}).inputValue(), "gear");
            await page.keyboard.press("Escape");
            await properties.waitFor({state: "hidden"});
            assertSaved("legacy display and cancel preserve original AsciiDoc names", original, await save(page));

            if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                assert.deepEqual(publishedFontGlyphs(await publishedPdf(page)), expected);
            }
        },
    }, {
        id: "choose-document-font-icon-set",
        async run(page) {
            const heading = "Equipment symbols";
            const attributes = ":icons: font\n:house-face: far\n:back-cover-image: none\n:title-page-background-image: none\n";
            const body = "Automatic icon:heart[], selected icon:heart@far[], brand icon:github[set=fab].  \n";
            const document = choice => documentBytes(heading, attributes + choice, body, "crlf");
            const original = document(":icon-set: {house-face}  \n");
            const solid = document(":icon-set: fas  \n");
            const brands = document(":icon-set: fab  \n");
            const restored = document("");
            const canvas = page.frameLocator(".preview > iframe");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const set = form.getByRole("combobox", {name: "Default font icon set", exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
                await form.getByText("Document icons", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const verify = async face => {
                const glyphs = canvas.locator("i[data-ade-icon-face] > .ade-icon-glyph");
                if (face) {
                    await canvas.locator(`i.fa-heart[data-ade-icon-face='${face}'] > .ade-icon-glyph`).waitFor();
                } else {
                    const fallback = canvas.locator("i.fa-heart:not([data-ade-icon-face])");
                    await fallback.waitFor();
                    assert.equal(await fallback.textContent(), "[heart]");
                }
                const expected = [...(face ? [[face, 0xf004]] : []), ["far", 0xf004], ["fab", 0xf09b]];
                assert.deepEqual(await glyphs.evaluateAll(elements => elements.map(glyph => [
                    glyph.parentElement.dataset.adeIconFace, glyph.textContent.codePointAt(0),
                ])), expected);
                if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                    assert.deepEqual(publishedFontGlyphs(await publishedPdf(page)), expected);
                }
            };

            await open(page, "choose-document-font-icon-set", original, heading);
            await verify("far");
            await openLayout();
            assert.equal(await set.inputValue(), "saved");
            assert.equal(await set.locator("option:checked").textContent(), "Current font icon set (far)");
            await apply();
            assertSaved("a no-op retains the referenced font set", original, await save(page));

            await openLayout();
            await set.selectOption("fas");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel the font set change", original, await save(page));

            await openLayout();
            await set.selectOption("fas");
            await apply();
            const saved = await save(page);
            assertSaved("change only the document font set", solid, saved);
            await verify("fas");
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the document font set", original, await save(page));
            await verify("far");
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo the document font set", solid, await save(page));

            await open(page, "document-font-set-reopened", saved, heading);
            await openLayout();
            assert.equal(await set.inputValue(), "fas");
            await set.selectOption("fab");
            await apply();
            assertSaved("choose Brands without changing font choices on individual icons", brands, await save(page));
            await verify(null);

            await openLayout();
            await set.selectOption("");
            await apply();
            assertSaved("restore only the document font set default", restored, await save(page));
            await verify("fas");
        },
    }, {
        id: "preview-icon-faces-in-body-scopes",
        async run(page) {
            const heading = "Equipment symbols in each section";
            const attributes = ":icons: font\n:house-face: far\n:brand-face: fab\n:icon-set: {house-face}\n" +
                ":back-cover-image: none\n:title-page-background-image: none\n";
            const body = "First icon:heart[], explicit icon:github[set={brand-face}].  \n\n" +
                ":icon-set: fas\n\nSecond icon:heart[1x,title=Local controls], override icon:heart@far[].\n\n" +
                ":icon-set: fab\n\nThird icon:github[].\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const changed = documentBytes(heading, attributes, body.replace("[1x,title=Local controls]", "[2x,title=Local controls]"), "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const expected = [["far", 0xf004], ["fab", 0xf09b], ["fas", 0xf004], ["far", 0xf004], ["fab", 0xf09b]];
            const form = page.getByRole("form", {name: "Edit icon", exact: true});
            const local = canvas.locator('[aria-label="Icon Local controls"][data-edit-inline-macro]');
            const verify = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                const glyphs = canvas.locator("i[data-ade-icon-face] > .ade-icon-glyph");
                await glyphs.last().waitFor();
                assert.deepEqual(await glyphs.evaluateAll(elements => elements.map(glyph => [
                    glyph.parentElement.dataset.adeIconFace, glyph.textContent.codePointAt(0),
                ])), expected);
                if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                    assert.deepEqual(publishedFontGlyphs(await publishedPdf(page)), expected);
                }
            };

            await open(page, "render-icon-fonts-in-body-scopes", original, heading);
            await verify();
            await local.press("Alt+Enter");
            await form.getByRole("combobox", {name: "Icon size", exact: true}).selectOption("2x");
            await form.getByRole("button", {name: "Apply icon", exact: true}).click();
            await form.waitFor({state: "hidden"});
            await local.locator("i.fa-2x[data-ade-icon-face='fas']").waitFor();
            const saved = await save(page);
            assertSaved("edit the intended icon only, retaining the two body scopes", changed, saved);
            await verify();
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the exact local icon size", original, await save(page));

            await open(page, "render-icon-font-scopes-on-reopen", saved, heading);
            await verify();
            await local.locator("i.fa-2x[data-ade-icon-face='fas']").waitFor();
        },
    }, {
        id: "choose-a-font-set-for-one-icon",
        async run(page) {
            const heading = "Equipment symbols for each control";
            const attributes = ":icons: font\n:icon-set: fas\n:paper-face: far\n" +
                ":back-cover-image: none\n:title-page-background-image: none\n";
            const originalBody = "Keep *this* icon:heart[1x,title=Automatic icon,role=editor-icon] near _here_.  \n\n" +
                "A named choice icon:heart[set='{paper-face}',title='Named icon',custom='keep,exact'].\n\n" +
                "A shorthand choice icon:heart@far[title=Shorthand icon, custom='keep,exact'].\n";
            const firstBody = originalBody.replace("role=editor-icon]", "role=editor-icon,set=far]");
            const namedBody = firstBody.replace("set='{paper-face}'", "set='fas'");
            const shorthandBody = namedBody.replace("icon:heart@far[", "icon:heart@fas[");
            const inheritedBody = shorthandBody.replace("icon:heart@fas[", "icon:heart[").replace("set='fas',title", "title");
            const document = body => documentBytes(heading, attributes, body, "crlf");
            const original = document(originalBody);
            const canvas = page.frameLocator(".preview > iframe");
            const form = page.getByRole("form", {name: "Edit icon", exact: true});
            const set = form.getByRole("combobox", {name: "Font icon set", exact: true});
            const names = ["Automatic icon", "Named icon", "Shorthand icon"];
            const openIcon = async name => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await canvas.locator(`[aria-label="Icon ${name}"][data-edit-inline-macro]`).press("Alt+Enter");
                assert.equal(await form.getByLabel("Icon name", {exact: true}).inputValue(), "heart");
            };
            const apply = async choice => {
                await set.selectOption(choice);
                await form.getByRole("button", {name: "Apply icon", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const verify = async (faces, publish = false) => {
                for (const [index, title] of names.entries()) {
                    await canvas.locator(`[aria-label="Icon ${title}"] i[data-ade-icon-face='${faces[index]}'] > .ade-icon-glyph`).waitFor();
                }
                assert.equal(await canvas.locator(".paragraph p strong").textContent(), "this");
                assert.equal(await canvas.locator(".paragraph p em").textContent(), "here");
                if (publish && pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                    assert.deepEqual(publishedFontGlyphs(await publishedPdf(page)), faces.map(face => [face, 0xf004]));
                }
            };

            await open(page, "choose-per-icon-font-set", original, heading);
            await verify(["fas", "far", "far"], true);
            await openIcon(names[0]);
            assert.equal(await set.inputValue(), "");
            await set.selectOption("far");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel an individual icon font change", original, await save(page));

            await openIcon(names[0]);
            await apply("far");
            assertSaved("give only the first icon an explicit font set", document(firstBody), await save(page));
            await verify(["far", "far", "far"], true);

            await openIcon(names[1]);
            assert.equal(await set.inputValue(), "saved");
            assert.equal(await set.locator("option:checked").textContent(), "Current font icon set (Font Awesome Regular)");
            await form.getByRole("button", {name: "Apply icon", exact: true}).click();
            await form.waitFor({state: "hidden"});
            assertSaved("keep a referenced font set byte-exact on no-op", document(firstBody), await save(page));
            await openIcon(names[1]);
            await apply("fas");
            assertSaved("only the quoted named font value changes", document(namedBody), await save(page));

            await openIcon(names[2]);
            assert.equal(await set.inputValue(), "far");
            await apply("fas");
            const explicit = await save(page);
            assertSaved("keep the original shorthand spelling and attributes", document(shorthandBody), explicit);
            await verify(["far", "fas", "fas"], true);

            await open(page, "reopen-individually-formatted-icons", explicit, heading);
            await openIcon(names[2]);
            assert.equal(await set.inputValue(), "fas");
            await apply("");
            await openIcon(names[1]);
            await apply("");
            assertSaved("restore inherited font sets for both initially explicit spellings", document(inheritedBody), await save(page));
            await verify(["far", "fas", "fas"], true);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores only the quoted override", document(shorthandBody.replace("icon:heart@fas[", "icon:heart[")), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo removes only the quoted override", document(inheritedBody), await save(page));
        },
    }, {
        id: "author-foundation-and-payment-font-icons-offline",
        async run(page) {
            const heading = "Equipment symbols and payment controls";
            const attributes = ":icons: font\n:icon-set: fi  \n:back-cover-image: none\n:title-page-background-image: none\n";
            const body = "Read the *equipment* icon:compass[title=Compass], and pay with icon:cash[title=Cash].  \n\n" +
                "Use icon:mastercard[set=pf,title=Card] and icon:fi-compass[title=Marker].\n\n" +
                "Unknown icon:example-nonexistent-glyph@fi[].\n";
            const revised = body.replace("[title=Cash]", "[title=Cash,set=pf]");
            const original = documentBytes(heading, attributes, body, "crlf");
            const withPayment = documentBytes(heading, attributes, revised, "crlf");
            const paymentDefault = documentBytes(heading, attributes.replace(":icon-set: fi", ":icon-set: pf"), revised, "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const iconForm = page.getByRole("form", {name: "Edit icon", exact: true});
            const layout = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const networkFonts = [];
            await page.route("**/*", route => {
                if (route.request().resourceType() === "font") {
                    networkFonts.push(route.request().url());
                    return route.abort();
                }
                return route.continue();
            });
            const target = name => canvas.locator(`[aria-label="Icon ${name}"][data-edit-inline-macro]`);
            const glyph = (name, face) => target(name).locator(`i[data-ade-icon-face='${face}'] > .ade-icon-glyph`);
            const verify = async entries => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                for (const [name, face, codepoint] of entries) {
                    await glyph(name, face).waitFor();
                    assert.equal((await glyph(name, face).textContent()).codePointAt(0), codepoint);
                    assert.match(await target(name).ariaSnapshot(), new RegExp(name));
                }
                assert.equal(await canvas.locator(".paragraph strong").textContent(), "equipment");
                assert.match(await canvas.locator(".paragraph").last().textContent(), /\[example nonexistent glyph(?:@fi)?\]/);
                assert.deepEqual(networkFonts, []);
                if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                    assert.deepEqual(publishedFontGlyphs(await publishedPdf(page)), entries.map(([, face, codepoint]) => [face, codepoint]));
                }
            };
            const chooseDefault = async (before, after) => {
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
                await layout.getByText("Document icons", {exact: true}).click();
                const set = layout.getByRole("combobox", {name: "Default font icon set", exact: true});
                assert.equal(await set.inputValue(), before);
                await set.selectOption(after);
                await layout.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await layout.waitFor({state: "hidden"});
            };
            const compass = ["Compass", "fi", 0xf133];
            const cash = ["Cash", "pf", 0xf00c];
            const fixed = [["Card", "pf", 0xf02d], ["Marker", "fi", 0xf133]];

            await open(page, "render-foundation-and-payment-icons", original, heading);
            await verify([compass, ...fixed]);
            assert.match(await target("cash").textContent(), /\[cash\]/);
            await target("cash").press("Alt+Enter");
            const set = iconForm.getByRole("combobox", {name: "Font icon set", exact: true});
            assert.equal(await set.inputValue(), "");
            await set.selectOption("pf");
            await iconForm.getByRole("button", {name: "Apply icon", exact: true}).click();
            await iconForm.waitFor({state: "hidden"});
            assertSaved("assign PaymentFont only to the selected icon", withPayment, await save(page));
            await verify([compass, cash, ...fixed]);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the original icon fallback", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            const saved = await save(page);
            assertSaved("Redo reapplies only the PaymentFont choice", withPayment, saved);

            await open(page, "reopen-foundation-and-payment-icons", saved, heading);
            await verify([compass, cash, ...fixed]);
            await chooseDefault("fi", "pf");
            assertSaved("choose PaymentFont as the document default", paymentDefault, await save(page));
            await verify([cash, ...fixed]);
            assert.match(await target("compass").textContent(), /\[compass\]/);
            await chooseDefault("pf", "fi");
            assertSaved("restore Foundation as default and keep the individual sets", withPayment, await save(page));
            await verify([compass, cash, ...fixed]);
        },
    }, {
        id: "find-a-visual-icon-without-editing-asciidoc",
        async run(page) {
            const heading = "Equipment symbols and instructions";
            const attributes = ":icons: font\n:icon-set: fi\n:house-icon: compass\n:back-cover-image: none\n:title-page-background-image: none\n";
            const body = "Keep *this* icon:{house-icon}[title=Shared symbol, custom='keep,exact'] next to _that_ icon:{house-icon}[title=Other symbol].  \n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const expected = documentBytes(heading, attributes, body.replace("icon:{house-icon}[title=Shared symbol, custom='keep,exact']",
                "icon:mastercard[title=Shared symbol, custom='keep,exact',set=pf]"), "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const form = page.getByRole("form", {name: "Edit icon", exact: true});
            const name = form.getByLabel("Icon name", {exact: true});
            const query = form.getByRole("searchbox", {name: "Search icons", exact: true});
            const choices = form.getByRole("list", {name: "Matching icons", exact: true});
            const fontRequests = [];
            await page.route("**/*", route => {
                if (route.request().resourceType() === "font") {
                    fontRequests.push(route.request().url());
                    return route.abort();
                }
                return route.continue();
            });
            const openIcon = async exposedName => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await canvas.locator('[aria-label="Icon Shared symbol"][data-edit-inline-macro]').press("Alt+Enter");
                assert.equal(await name.inputValue(), exposedName);
            };
            const openPicker = async () => {
                await form.getByRole("button", {name: "Find icon…", exact: true}).click();
                await query.waitFor();
                assert.equal(await query.evaluate(input => input === input.ownerDocument.activeElement), true);
            };
            const printMatches = async faces => {
                if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                    assert.deepEqual(publishedFontGlyphs(await publishedPdf(page)), faces);
                }
            };

            await open(page, "find-a-visual-icon", original, heading);
            await printMatches([["fi", 0xf133], ["fi", 0xf133]]);
            await openIcon("compass");
            await form.getByRole("button", {name: "Apply icon", exact: true}).click();
            await form.waitFor({state: "hidden"});
            assertSaved("applying without a choice preserves the reference", original, await save(page));

            await openIcon("compass");
            await openPicker();
            await query.fill("not an icon name");
            await form.getByText("No matching icons", {exact: true}).waitFor();
            await query.press("Enter");
            assert.equal(await form.isVisible(), true);
            await query.fill("Gear");
            const gear = choices.getByRole("button", {name: "cog (Font Awesome Solid)", exact: true});
            const gearGlyph = gear.locator(".ade-icon-glyph");
            await gearGlyph.waitFor();
            assert.equal(await gearGlyph.textContent(), "\uf013");
            assert.doesNotMatch(await gear.ariaSnapshot(), /\uf013/);
            await query.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the shared icon reference", original, await save(page));

            await openIcon("compass");
            await openPicker();
            await query.fill("mastercard");
            const card = choices.getByRole("button", {name: "mastercard (PaymentFont)", exact: true});
            await card.locator(".ade-icon-glyph").waitFor();
            assert.equal(await card.locator(".ade-icon-glyph").textContent(), "\uf02d");
            await query.press("ArrowDown");
            assert.equal(await card.evaluate(button => button === button.ownerDocument.activeElement), true);
            await page.keyboard.press("Enter");
            await query.waitFor({state: "hidden"});
            assert.equal(await name.inputValue(), "mastercard");
            assert.equal(await form.getByRole("combobox", {name: "Font icon set", exact: true}).inputValue(), "pf");
            await form.getByRole("button", {name: "Apply icon", exact: true}).click();
            await form.waitFor({state: "hidden"});
            const saved = await save(page);
            assertSaved("replace only the chosen reference with the real glyph and its face", expected, saved);
            await printMatches([["pf", 0xf02d], ["fi", 0xf133]]);
            assert.deepEqual(fontRequests, []);
            assert.equal(await canvas.locator(".paragraph strong").textContent(), "this");
            assert.equal(await canvas.locator(".paragraph em").textContent(), "that");
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores both exact shared references", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies only the visual choice", expected, await save(page));

            await open(page, "reopen-visual-icon-choice", saved, heading);
            await openIcon("mastercard");
            await form.waitFor();
            await page.keyboard.press("Escape");
            assertSaved("reopen the selected icon and its independent attributes", expected, await save(page));
        },
    }, {
        id: "set-native-caption-labels",
        async run(page) {
            const heading = "Equipment caption labels";
            const attributes = ":back-cover-image: none\n:title-page-background-image: none\n:xrefstyle: short\n:house-figure: Plate\n" +
                ":figure-number: 4\n:table-number: 6\n:example-number: 10\n";
            const body = [
                "Reread <<position>>, <<checks>> and <<pattern>>.", "",
                "[#position]", ".Orientation", `image::data:image/png;base64,${testPng}[Gauge,pdfwidth=24pt]`, "",
                "[#checks]", ".Procedure", "|===", "|Valve |Lock", "|===", "",
                '[caption="Local. "]', ".Overrides this caption", "====", "Keep this example.  ", "====", "",
                "[#pattern]", ".Record sample", "====", "Record the equipment controls.", "====", "",
            ].join("\n");
            const document = (declarations = "") => documentBytes(heading, attributes + declarations, body, "crlf");
            const original = document(":figure-caption: {house-figure}  \n:table-caption: Data  \n");
            const custom = "Drawing <12> & {review}";
            const changed = document(`:figure-caption: pass:specialcharacters[${custom}]  \n:table-caption:   \n:example-caption: pass:specialcharacters[Sample]\n`);
            const disabled = document(`:figure-caption: pass:specialcharacters[${custom}]  \n:table-caption:   \n:!example-caption:\n`);
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const labels = ["Figure", "Table", "Example"].map(kind => form.getByLabel(`${kind} caption label`, {exact: true}));
            const exampleEnabled = form.getByLabel("Number example captions", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
                await form.getByText("Caption numbering", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const verify = async ([figure, table, example]) => {
                const frame = page.frameLocator(".preview > iframe");
                const captions = [`${figure}. Orientation`, `${table}. Procedure`, example ? `${example}. Record sample` : "Record sample"];
                const links = [figure, table, example || "Record sample"];
                const targets = ["position", "checks", "pattern"];
                for (const [i, selector] of [".imageblock > .title", "caption.title", "#pattern > .title"].entries()) {
                    await frame.locator(selector).filter({hasText: captions[i]}).waitFor();
                    assert.equal((await frame.locator(`a[href="#${targets[i]}"]`).textContent()).trim(), links[i]);
                }
                await frame.locator(".exampleblock > .title").filter({hasText: "Local. Overrides this caption"}).waitFor();
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const published = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
text = '\\n'.join(page.extract_text() for page in pdf.pages)
links = []
for page in pdf.pages:
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if name in ('position', 'checks', 'pattern'):
            links.append([name, pdf.get_destination_page_number(pdf.named_destinations[name])])
print(json.dumps({'text': text, 'links': links}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
                assert(published.text.replace(/ {2,}/g, " ").includes(`Reread ${links[0]}, ${links[1]} and ${links[2]}.`));
                for (const title of captions.concat("Local. Overrides this caption")) assert(published.text.includes(`\n${title}\n`));
                assert.deepEqual(published.links, targets.map(target => [target, 0]));
            };

            await open(page, "native-caption-labels", original, heading);
            await openLayout();
            assert.deepEqual(await Promise.all(labels.map(field => field.inputValue())), ["Plate", "Data", "Example"]);
            await apply();
            assertSaved("the imported label reference and inherited defaults are preserved", original, await save(page));
            await verify(["Plate 5", "Data 7", "Example 11"]);
            await openLayout();
            await labels[0].fill(custom);
            await labels[0].press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps all caption labels", original, await save(page));

            await openLayout();
            await labels[0].fill(custom);
            await labels[1].fill("");
            await labels[2].fill("Sample");
            await apply();
            const saved = await save(page);
            assertSaved("only the three caption label declarations change", changed, saved);
            await verify([`${custom} 5`, "7", "Sample 11"]);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("one Undo restores all original labels", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the explicit caption labels", changed, await save(page));

            await open(page, "native-caption-labels-reopened", saved, heading);
            await openLayout();
            assert.deepEqual(await Promise.all(labels.map(field => field.inputValue())), [custom, "", "Sample"]);
            await exampleEnabled.uncheck();
            await apply();
            assertSaved("disable example caption numbering without changing any other caption", disabled, await save(page));
            await verify([`${custom} 5`, "7", null]);
            await openLayout();
            for (const kind of ["figure", "table", "example"]) {
                await form.getByRole("button", {name: `Reset ${kind} caption label`, exact: true}).click();
            }
            await apply();
            assertSaved("restore native defaults without changing seeds or local overrides", document(), await save(page));
            await verify(["Figure 5", "Table 7", "Example 11"]);
        },
    }, {
        id: "number-book-parts-in-canvas-and-pdf",
        async run(page) {
            const heading = "Equipment service";
            const attributes = ":doctype: book\n:sectnums:\n:xrefstyle: short\n:toc:\n:chapter-number: 4\n:part-signifier: Unit\n:part-refsig: Division\n:back-cover-image: none\n:title-page-background-image: none\n";
            const body = [
                "[#operations]", "= Operations", "", "[#inspection]", "== Inspection", "",
                "See <<maintenance>> and <<follow-up>>.", "",
                "[#maintenance]", "= Maintenance", "", "[#follow-up]", "== Follow-up", "",
                "Lock the control panel.  ", "",
            ].join("\n");
            const document = (flag = "") => documentBytes(heading, attributes + flag, body, "crlf");
            const original = document();
            const numbered = document(":partnums:\n");
            const form = page.getByRole("form", {name: "Document settings", exact: true});
            const number = form.getByLabel("Number book parts", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "Document settings", exact: true}).click();
                await form.getByText("Contents, numbering, and page layout", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply settings", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const verify = async (enabled) => {
                const frame = page.frameLocator(".preview > iframe");
                const partTitles = enabled ? ["Unit I: Operations", "Unit II: Maintenance"] : ["Operations", "Maintenance"];
                const chapters = ["5. Inspection", "6. Follow-up"];
                const ref = enabled ? "Division II" : "Maintenance";
                const parts = ["operations", "maintenance"];
                for (const [i, id] of parts.entries()) {
                    await frame.locator(`h1#${id}`).filter({hasText: partTitles[i]}).waitFor();
                    await frame.locator(`#toc a[href="#${id}"]`).filter({hasText: partTitles[i]}).waitFor();
                }
                for (const [i, id] of ["inspection", "follow-up"].entries()) {
                    await frame.locator(`h2#${id}`).filter({hasText: chapters[i]}).waitFor();
                }
                await frame.locator('.paragraph a[href="#maintenance"]').filter({hasText: ref}).waitFor();
                await frame.locator('.paragraph a[href="#follow-up"]').filter({hasText: "Chapter 6"}).waitFor();
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const measured = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
pages = [page.extract_text() for page in pdf.pages]
links = {}
for page in pdf.pages:
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if name in ('operations', 'inspection', 'maintenance', 'follow-up'):
            links[name] = pdf.get_destination_page_number(pdf.named_destinations[name])
print(json.dumps({'pages': pages, 'links': links}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
                assert(measured.pages[2].includes(partTitles[0]));
                assert(measured.pages[4].includes(partTitles[1]));
                assert(measured.pages[1].includes(enabled ? "I: Operations" : "Operations"));
                assert(measured.pages[1].includes(enabled ? "II: Maintenance" : "Maintenance"));
                assert(measured.pages[3].includes(`See ${ref} and Chapter 6.`));
                assert.deepEqual(measured.links, {operations: 2, inspection: 3, maintenance: 4, "follow-up": 5});
            };

            await open(page, "number-book-parts", original, heading);
            await openLayout();
            assert.equal(await number.isChecked(), false);
            await number.check();
            await number.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the book parts unnumbered", original, await save(page));
            await verify(false);

            await openLayout();
            await number.check();
            await apply();
            const saved = await save(page);
            assertSaved("enable portable book part numbering without altering any titles or references", numbered, saved);
            await verify(true);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the unnumbered book", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies part numbering", numbered, await save(page));

            const maintenance = page.frameLocator(".preview > iframe").locator("h1#maintenance[contenteditable='true']");
            await maintenance.click();
            await page.keyboard.press("End");
            await page.keyboard.insertText(" plan");
            const edited = await save(page);
            assertSaved("editing a numbered part keeps the generated prefix outside source", documentBytes(heading,
                attributes + ":partnums:\n", body.replace("= Maintenance", "= Maintenance plan"), "crlf"), edited);
            await maintenance.filter({hasText: "Unit II: Maintenance plan"}).waitFor();
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the part title", numbered, await save(page));

            await open(page, "number-book-parts-reopened", saved, heading);
            await openLayout();
            assert.equal(await number.isChecked(), true);
            await number.uncheck();
            await apply();
            assertSaved("remove only the book part numbering flag", original, await save(page));
            await verify(false);
        },
    }, {
        id: "preserve-chapter-heading-labels-in-canvas-and-pdf",
        async run(page) {
            const heading = "Field handbook";
            const attributes = ":doctype: book\n:partnums:\n:sectnums:\n:toc:\n:chapter-number: 4\n:part-signifier: Unit\n:display-word: Procedure\n:chapter-signifier: {display-word}  \n:chapter-refsig: Step\n:xrefstyle: short\n:back-cover-image: none\n";
            const body = "[#operations]\n= Operations\n\n[#inspection]\n== Inspection\n\nRead <<inspection>>, <<panels>>, and <<retest>>.\n\n[#panels]\n=== Panels\n\nInspect the front panel.\n\n[#retest]\n== Retest\n\nRepeat <<inspection>>.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const renamed = attributes.replace("{display-word}", "Service");
            const changed = documentBytes(heading, renamed, body, "crlf");
            const edited = documentBytes(heading, renamed, body.replace("== Inspection", "== Inspection plan"), "crlf");
            const inherited = documentBytes(heading, attributes.replace(":chapter-signifier: {display-word}  \n", ""), body, "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const form = page.getByRole("form", { name: "Document settings", exact: true });
            const label = form.getByLabel("Chapter label", { exact: true });
            const openLayout = async () => {
                await page.getByRole("button", { name: "Document settings", exact: true }).click();
                await form.getByText("Contents, numbering, and page layout", { exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply settings", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            const checkLabels = async (label, pdfLabel, title = "Inspection") => {
                const chapter = (number, name) => `${label ? `${label} ` : ""}${number}. ${name}`;
                for (const [id, text] of [["operations", "Unit I: Operations"], ["inspection", chapter(5, title)], ["panels", "5.1. Panels"], ["retest", chapter(6, "Retest")]]) {
                    await canvas.locator(`h1#${id},h2#${id},h3#${id}`).filter({ hasText: exactText(text) }).waitFor();
                    await canvas.locator(`#toc a[href="#${id}"]`).filter({ hasText: exactText(text) }).waitFor();
                }
                for (const [id, text] of [["inspection", "Step 5"], ["panels", "Section 5.1"], ["retest", "Step 6"]]) {
                    await canvas.locator(`.paragraph a[href="#${id}"]`).filter({ hasText: text }).first().waitFor();
                }
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const actual = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
def headings(entries):
    return [title for entry in entries for title in (headings(entry) if isinstance(entry, list) else [entry.title])]
print(json.dumps({'pageText': [page.extract_text() for page in pdf.pages], 'outline': headings(pdf.outline),
    'destinations': {key: pdf.get_destination_page_number(value) for key, value in pdf.named_destinations.items()}}))
`], { input: await publishedPdf(page), encoding: "utf8" }));
                const first = `${pdfLabel ? `${pdfLabel} ` : ""}5. ${title}`;
                const next = `${pdfLabel ? `${pdfLabel} ` : ""}6. Retest`;
                assert(actual.pageText[1].includes(`5. ${title}`));
                assert(actual.pageText[3].includes(first));
                assert(actual.pageText[3].includes("5.1. Panels"));
                assert(actual.pageText[3].includes("Read Step 5, Section 5.1, and Step 6."));
                assert(actual.pageText[4].includes(next));
                assert(actual.outline.includes(first) && actual.outline.includes(next));
                assert.equal(actual.destinations.inspection, 3);
                assert.equal(actual.destinations.panels, 3);
                assert.equal(actual.destinations.retest, 4);
            };

            await open(page, "preserve-imported-chapter-heading-label", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await checkLabels("Procedure", "Procedure");
            await openLayout();
            assert.equal(await label.inputValue(), "Procedure");
            await label.fill("Discarded label");
            await page.keyboard.press("Escape");
            await form.waitFor({ state: "hidden" });
            assertSaved("Escape preserves the label reference", original, await save(page));

            await openLayout();
            await label.fill("Service");
            await apply();
            assertSaved("change only the chapter heading label", changed, await save(page));
            await checkLabels("Service", "Service");
            const inspect = canvas.locator("h2#inspection[contenteditable='true']");
            await inspect.click();
            await page.keyboard.press("End");
            await page.keyboard.insertText(" plan");
            assertSaved("edit a heading without copying its generated chapter label into source", edited, await save(page));
            await checkLabels("Service", "Service", "Inspection plan");

            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo only the title edit", changed, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the independent heading label edit", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            const saved = await save(page);
            assertSaved("redo the independent heading label edit", changed, saved);

            await open(page, "reopened-chapter-heading-label", saved, heading);
            await openLayout();
            assert.equal(await label.inputValue(), "Service");
            await label.fill("");
            await apply();
            assertSaved("restore native chapter heading defaults", inherited, await save(page));
            await checkLabels("", "Chapter");
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "hide-book-heading-labels-and-restore-defaults",
        async run(page) {
            const heading = "Equipment procedures";
            const attributes = ":doctype: book\n:partnums:\n:sectnums:\n:toc:\n:chapter-number: 4\n:part-name: Division\n:part-signifier: {part-name}  \n:chapter-signifier: Procedure  \n:chapter-refsig: Step\n:part-refsig: Unit\n:xrefstyle: short\n:back-cover-image: none\n";
            const body = "[#operations]\n= Operations\n\n[#inspection]\n== Inspection\n\nRead <<operations>> and <<inspection>>.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const chapterAttribute = attributes.replace(":chapter-signifier: Procedure", ":!chapter-signifier:");
            const chapterOnly = documentBytes(heading, chapterAttribute, body, "crlf");
            const bothHidden = documentBytes(heading, chapterAttribute.replace(":part-signifier: {part-name}", ":!part-signifier:"), body, "crlf");
            const reset = documentBytes(heading, attributes.replace(":part-signifier: {part-name}  \n:chapter-signifier: Procedure  \n", ""), body, "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const form = page.getByRole("form", { name: "Document settings", exact: true });
            const part = form.getByLabel("Hide book part label", { exact: true });
            const chapter = form.getByLabel("Hide chapter label", { exact: true });
            const openLayout = async () => {
                await page.getByRole("button", { name: "Document settings", exact: true }).click();
                await form.getByText("Contents, numbering, and page layout", { exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply settings", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            const verify = async (partTitle, chapterTitle, pdfChapter = chapterTitle, pdfPart = partTitle) => {
                for (const [id, text] of [["operations", partTitle], ["inspection", chapterTitle]]) {
                    await canvas.locator(`h1#${id},h2#${id}`).filter({ hasText: exactText(text) }).waitFor();
                    await canvas.locator(`#toc a[href="#${id}"]`).filter({ hasText: exactText(text) }).waitFor();
                }
                assert.equal((await canvas.locator(".paragraph a[href='#operations']").textContent()).trim(), "Unit I");
                assert.equal((await canvas.locator(".paragraph a[href='#inspection']").textContent()).trim(), "Step 5");
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const pdf = await pdfNavigation(page);
                const entries = pdf.entries.flat(Infinity);
                assert(entries.includes(pdfPart), JSON.stringify(entries));
                assert(entries.includes(pdfChapter), JSON.stringify(entries));
                assert.equal(pdf.destinations.operations, 2);
                assert.equal(pdf.destinations.inspection, 3);
            };

            await open(page, "hide-book-heading-labels", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await openLayout();
            assert.equal(await part.isChecked(), false);
            assert.equal(await chapter.isChecked(), false);
            await chapter.check();
            await page.keyboard.press("Escape");
            await form.waitFor({ state: "hidden" });
            assertSaved("Escape keeps both original header labels", original, await save(page));

            await openLayout();
            await chapter.check();
            assert.equal(await form.getByLabel("Chapter label", { exact: true }).isDisabled(), true);
            await apply();
            assertSaved("hide the chapter label while retaining the authored part reference", chapterOnly, await save(page));
            await verify("Division I: Operations", "5. Inspection");

            await openLayout();
            assert.equal(await chapter.isChecked(), true);
            await part.check();
            await apply();
            assertSaved("hide only the book part label", bothHidden, await save(page));
            await verify("I: Operations", "5. Inspection");
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo only hiding the part label", chapterOnly, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            const saved = await save(page);
            assertSaved("redo hiding the part label", bothHidden, saved);

            await open(page, "reopened-hidden-book-heading-labels", saved, heading);
            await openLayout();
            assert.equal(await chapter.isChecked(), true);
            assert.equal(await part.isChecked(), true);
            await part.uncheck();
            await chapter.uncheck();
            assert.equal(await form.getByLabel("Chapter label", { exact: true }).inputValue(), "");
            await apply();
            assertSaved("restore each publisher's default chapter and part labels", reset, await save(page));
            await verify("I: Operations", "5. Inspection", "Chapter 5. Inspection", "Part I: Operations");
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "choose-document-cross-reference-style",
        async run(page) {
            const heading = "Equipment reference labels";
            const attributes = ":sectnums:\n:figure-number: 4\n:back-cover-image: none\n:title-page-background-image: none\n:link-style: short\n";
            const body = [
                "Read <<verify>> and <<gauge>>.", "",
                "Use <<verify,the operator checklist>> or xref:gauge[xrefstyle=short].", "",
                "[#verify]", "== Verification", "", "Please use the fallback step.  ", "",
                "[#gauge]", ".Gauge position", `image::data:image/png;base64,${testPng}[Gauge,pdfwidth=24pt]`, "",
            ].join("\n");
            const document = (style) => documentBytes(heading,
                attributes + (style === undefined ? "" : `:xrefstyle: ${style}  \n`), body, "crlf");
            const original = document("{link-style}");
            const changed = document("full");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const style = form.getByLabel("Cross-reference labels", {exact: true});
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const verify = async ([section, figure]) => {
                const frame = page.frameLocator(".preview > iframe");
                const links = frame.locator('.paragraph a:is([href="#verify"], [href="#gauge"])');
                await links.first().filter({hasText: section}).waitFor();
                assert.deepEqual(await links.allTextContents(), [section, figure, "the operator checklist", "Figure 5"]);
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const measured = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
text = '\\n'.join(page.extract_text() for page in pdf.pages)
links = []
for page in pdf.pages:
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if name in ('verify', 'gauge'):
            links.append([name, pdf.get_destination_page_number(pdf.named_destinations[name])])
print(json.dumps({'text': text, 'links': links}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
                assert(measured.text.includes(`Read ${section} and ${figure}.`));
                assert(measured.text.includes("Use the operator checklist or Figure 5."));
                assert.deepEqual(measured.links, [["verify", 0], ["gauge", 0], ["verify", 0], ["gauge", 0]]);
            };

            await open(page, "document-xref-style", original, heading);
            await openLayout();
            assert.equal(await style.inputValue(), "saved");
            assert.equal(await style.locator("option:checked").textContent(), "Use saved style (Names and numbers)");
            await apply();
            assertSaved("the original style reference and local overrides are kept", original, await save(page));
            await verify(["Section 1", "Figure 5"]);
            await openLayout();
            await style.selectOption("full");
            await style.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported reference style", original, await save(page));

            await openLayout();
            await style.selectOption("full");
            await apply();
            const saved = await save(page);
            assertSaved("change only the native document reference style", changed, saved);
            await verify(["Section 1, “Verification”", "Figure 5, “Gauge position”"]);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the exact source reference", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies full automatic labels", changed, await save(page));

            await open(page, "document-xref-style-reopened", saved, heading);
            await openLayout();
            assert.equal(await style.inputValue(), "full");
            await style.selectOption("basic");
            await apply();
            assertSaved("use title-based references explicitly", document("basic"), await save(page));
            await verify(["Verification", "Gauge position"]);
            await openLayout();
            await style.selectOption("");
            await apply();
            assertSaved("reset removes only the document-wide style", document(), await save(page));
            await verify(["Verification", "Gauge position"]);
        },
    }, {
        id: "edit-native-reference-names",
        async run(page) {
            const heading = "Equipment reference names";
            const attributes = ":doctype: book\n:sectnums:\n:partnums:\n:xrefstyle: short\n:chapter-number: 4\n:part-signifier: Unit\n" +
                ":back-cover-image: none\n:title-page-background-image: none\n:name-for-parts: Division\n";
            const body = [
                "[#operations]", "= Operations", "", "[#inspection]", "== Inspection", "",
                "Read <<operations>>, <<inspection>>, <<lock>>, and <<forms>>.", "",
                "[#lock]", "=== Lock", "", "Keep the gate locked.  ", "",
                "[appendix]", "[#forms]", "== Forms", "", "Fill in the form.", "",
            ].join("\n");
            const document = (declarations = "") => documentBytes(heading, attributes + declarations, body, "crlf");
            const original = document(":part-refsig: {name-for-parts}  \n");
            const changed = document(":part-refsig: pass:specialcharacters[Volume]  \n:!section-refsig:\n" +
                ":chapter-refsig: pass:specialcharacters[Procedure]\n:appendix-refsig: pass:specialcharacters[Supplement]\n");
            const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
            const names = ["Part", "Chapter", "Section", "Appendix"];
            const fields = names.map(name => form.getByLabel(`${name} reference prefix`, {exact: true}));
            const openLayout = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await page.getByRole("button", {name: "PDF publishing layout…", exact: true}).click();
                await form.getByText("Reference names", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const verify = async ([part, chapter, section, appendix]) => {
                const frame = page.frameLocator(".preview > iframe");
                await frame.locator("h1#operations").filter({hasText: "Unit I: Operations"}).waitFor();
                await frame.locator("h2#inspection").filter({hasText: "5. Inspection"}).waitFor();
                await frame.locator("h3#lock").filter({hasText: "5.1. Lock"}).waitFor();
                await frame.locator("h2#forms").filter({hasText: "Appendix A: Forms"}).waitFor();
                const refs = [part, chapter, section, appendix];
                const ids = ["operations", "inspection", "lock", "forms"];
                for (const [i, id] of ids.entries()) {
                    const link = frame.locator(`.paragraph a[href="#${id}"]`).filter({hasText: refs[i]});
                    await link.waitFor();
                    assert.equal((await link.textContent()).trim(), refs[i]);
                }
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const measured = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
text = '\\n'.join(page.extract_text() for page in pdf.pages)
links = []
for page in pdf.pages:
    for reference in page.get('/Annots', []):
        annotation = reference.get_object()
        name = annotation.get('/Dest') or annotation.get('/A', {}).get('/D')
        if name in ('operations', 'inspection', 'lock', 'forms'):
            links.append([name, pdf.get_destination_page_number(pdf.named_destinations[name])])
print(json.dumps({'text': text, 'links': links}))
`], {input: await publishedPdf(page), encoding: "utf8"}));
                assert(measured.text.includes(`Read ${part}, ${chapter}, ${section}, and ${appendix}.`));
                assert(measured.text.includes("Unit I: Operations"));
                assert(measured.text.includes("Appendix A: Forms"));
                assert.deepEqual(measured.links, [["operations", 1], ["inspection", 2], ["lock", 2], ["forms", 3]]);
            };

            await open(page, "native-reference-names", original, heading);
            await openLayout();
            assert.deepEqual(await Promise.all(fields.map(field => field.inputValue())), ["Division", "Chapter", "Section", "Appendix"]);
            await apply();
            assertSaved("the original reference name alias and implied defaults stay exact", original, await save(page));
            await verify(["Division I", "Chapter 5", "Section 5.1", "Appendix A"]);
            await openLayout();
            await fields[0].fill("Volume");
            await fields[0].press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape keeps the imported reference names", original, await save(page));

            await openLayout();
            for (const [i, text] of ["Volume", "Procedure", "", "Supplement"].entries()) await fields[i].fill(text);
            await apply();
            const saved = await save(page);
            assertSaved("write only the standard reference signifier overrides", changed, saved);
            await verify(["Volume I", "Procedure 5", "5.1", "Supplement A"]);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the exact source reference", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies the explicit reference names", changed, await save(page));

            await open(page, "native-reference-names-reopened", saved, heading);
            await openLayout();
            assert.deepEqual(await Promise.all(fields.map(field => field.inputValue())), ["Volume", "Procedure", "", "Supplement"]);
            for (const name of names) await form.getByRole("button", {name: `Reset ${name.toLowerCase()} reference prefix`, exact: true}).click();
            await apply();
            assertSaved("reset removes only the reference name overrides", document(), await save(page));
            await verify(["Part I", "Chapter 5", "Section 5.1", "Appendix A"]);
        },
    }, {
        id: "format-running-pdf-content",
        async run(page) {
            const heading = "Running pages";
            const attributes = ":title-page:\n:pdf-theme: default\n:!noheader:\n";
            const body = "== Inspect\n\nCheck the control panel.\n\n<<<\n\nRecord the inspection.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const form = page.getByRole("form", { name: "PDF publishing layout", exact: true });
            const header = form.getByLabel("Show running headers", { exact: true });
            const footer = form.getByLabel("Show running footers", { exact: true });
            const placement = form.getByLabel("Folio placement", { exact: true });
            const openLayout = () => page.getByRole("button", { name: "PDF publishing layout…", exact: true }).click();
            const apply = async () => {
                await form.getByRole("button", { name: "Apply publishing layout", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };

            await open(page, "running-pdf-content", original, heading);
            await openLayout();
            assert.equal(await header.isChecked(), true);
            assert.equal(await footer.isChecked(), true);
            assert.equal(await placement.inputValue(), "");
            await apply();
            assertSaved("unchanged-explicit-running-content-unset", original, await save(page));
            const defaultFolio = pdfPreview ? await pageNumberPosition(page) : null;

            await openLayout();
            await header.uncheck();
            await placement.selectOption("physical");
            await apply();
            const expected = documentBytes(heading, attributes.replace(":!noheader:", ":noheader:") + ":pdf-folio-placement: physical\n", body, "crlf");
            const hiddenHeader = await save(page);
            assertSaved("authored-running-header-and-folio", expected, hiddenHeader);
            if (pdfPreview) {
                assert(defaultFolio > 300, `expected virtual page 1 on the right, but x=${defaultFolio}`);
                const physicalFolio = await pageNumberPosition(page);
                assert(physicalFolio < 100, `expected physical page 2 to put folio 1 on the left, but x=${physicalFolio}`);
            }

            await open(page, "running-pdf-content-reopened", hiddenHeader, heading);
            await openLayout();
            assert.equal(await header.isChecked(), false);
            assert.equal(await footer.isChecked(), true);
            assert.equal(await placement.inputValue(), "physical");
            await footer.uncheck();
            await apply();
            const allHidden = documentBytes(heading, attributes.replace(":!noheader:", ":noheader:") + ":pdf-folio-placement: physical\n:nofooter:\n", body, "crlf");
            assertSaved("both-running-regions-hidden", allHidden, await save(page));
            if (pdfPreview) assert.equal(await pageNumberPosition(page), null);

            await openLayout();
            await header.check();
            await footer.check();
            await placement.selectOption("");
            await apply();
            const restored = documentBytes(heading, attributes.replace(":!noheader:\n", ""), body, "crlf");
            assertSaved("restore-template-running-content", restored, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo-restoring-template-running-content", allHidden, await save(page));
        },
    }, {
        id: "choose-pdf-print-and-prepress-output",
        async run(page) {
            const heading = "Equipment handbook";
            const url = "https://example.invalid/instructions";
            const attributes = ":doctype: book\n:pdf-theme: default\n:media: screen  \n:!show-link-uri:\n";
            const body = `== Inspection\n\nOpen ${url}[the maintenance guide].\n\n== Calibration\n\nKeep this chapter.\n`;
            const original = documentBytes(heading, attributes, body, "crlf");
            const layout = page.getByRole("form", { name: "PDF publishing layout", exact: true });
            const mode = layout.getByLabel("PDF output mode", { exact: true });
            const addresses = layout.getByLabel("Web addresses beside links", { exact: true });
            const openLayout = () => page.getByRole("button", { name: "PDF publishing layout…", exact: true }).click();
            const apply = async () => {
                await layout.getByRole("button", { name: "Apply publishing layout", exact: true }).click();
                await layout.waitFor({ state: "hidden" });
            };
            const pdfPages = async () => extractPdfText(await publishedPdf(page)).split("\f");
            const pageWith = (pages, phrase) => pages.findIndex((text) => text.includes(phrase));

            await open(page, "screen-output", original, heading);
            await openLayout();
            assert.equal(await mode.inputValue(), "screen");
            assert.equal(await addresses.inputValue(), "hide");
            await apply();
            assertSaved("preserve explicit screen and link settings", original, await save(page));
            const screen = pdfPreview ? await pdfPages() : null;
            if (screen) {
                assert.equal(pageWith(screen, "the maintenance guide"), 1);
                assert.equal(pageWith(screen, "Keep this chapter"), 2);
                assert.equal(pageWith(screen, url), -1);
            }

            await openLayout();
            await mode.selectOption("prepress");
            await apply();
            const prepress = documentBytes(heading, attributes.replace("screen", "prepress"), body, "crlf");
            const saved = await save(page);
            assertSaved("replace only the PDF output mode", prepress, saved);
            if (pdfPreview) {
                const pages = await pdfPages();
                assert.equal(pageWith(pages, "the maintenance guide"), 2);
                assert.equal(pageWith(pages, "Keep this chapter"), 4);
                assert.equal(pageWith(pages, url), -1);
            }

            await open(page, "prepress-output-reopened", saved, heading);
            await openLayout();
            assert.equal(await mode.inputValue(), "prepress");
            assert.equal(await addresses.inputValue(), "hide");
            await mode.selectOption("print");
            await addresses.selectOption("");
            await apply();
            const print = documentBytes(heading, attributes.replace("screen", "print").replace(":!show-link-uri:\n", ""), body, "crlf");
            assertSaved("use ordinary print and its link address default", print, await save(page));
            if (pdfPreview) {
                const pages = await pdfPages();
                assert.equal(pageWith(pages, "the maintenance guide"), 1);
                assert.equal(pageWith(pages, "Keep this chapter"), 2);
                assert.equal(pageWith(pages, url), 1);
            }

            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo both publishing settings together", prepress, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("redo both publishing settings together", print, await save(page));
            await openLayout();
            await mode.selectOption("");
            await addresses.selectOption("show");
            await apply();
            const defaults = documentBytes(heading, attributes.replace(":media: screen  \n", "").replace(":!show-link-uri:", ":show-link-uri:"), body, "crlf");
            assertSaved("restore publisher media and force addresses on", defaults, await save(page));
            if (pdfPreview) assert.equal(pageWith(await pdfPages(), url), 1);

            const imported = documentBytes(heading, attributes.replace(":media: screen  ", ":delivery: print\n:media: {delivery}  "), body, "crlf");
            await open(page, "preserve-authored-pdf-output", imported, heading);
            await openLayout();
            assert.equal(await mode.inputValue(), "saved");
            await apply();
            assertSaved("keep an authored mode set through an attribute", imported, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "fit-verbatim-blocks-with-a-document-pdf-default",
        async run(page) {
            const heading = "Verbatim widths";
            const attributes = ":pdf-theme: default\n:pdf-page-size: A5\n:pdf-page-margin: 36  \n";
            const line = (name) => `${name}_BEGIN ${"segment ".repeat(5)}${name}_END`;
            const body = [
                `....\n${line("LIT00")}\n....`,
                `----\n${line("LIST0")}\n----`,
                `[source,text]\n----\n${line("SRC00")}\n----`,
                `[source%autofit,text]\n----\n${line("OPT00")}\n----`,
                ":!autofit-option:",
                `....\n${line("UNSET")}\n....`,
                ":autofit-option:  ",
                `----\n${line("RESET")}\n----`,
            ].join("\n\n") + "\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const fitted = documentBytes(heading, attributes + ":autofit-option:\n", body, "crlf");
            const form = page.getByRole("form", { name: "PDF publishing layout", exact: true });
            const autofit = form.getByLabel("Fit verbatim blocks to PDF width", { exact: true });
            const openLayout = () => page.getByRole("button", { name: "PDF publishing layout…", exact: true }).click();
            const apply = async () => {
                await form.getByRole("button", { name: "Apply publishing layout", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            const wraps = async (defaultFits) => {
                if (!pdfPreview) return;
                const text = extractPdfText(await publishedPdf(page));
                for (const [name, fits] of [["LIT00", defaultFits], ["LIST0", defaultFits], ["SRC00", defaultFits],
                    ["OPT00", true], ["UNSET", false], ["RESET", true]]) {
                    assert(text.includes(`${name}_BEGIN`) && text.includes(`${name}_END`), name);
                    assert.equal(text.split(/\r?\n/).some((row) => row.includes(`${name}_BEGIN`) && row.includes(`${name}_END`)), fits, name);
                }
            };

            await open(page, "individual-verbatim-widths", original, heading);
            await wraps(false);
            await openLayout();
            assert.equal(await autofit.isChecked(), false);
            await autofit.check();
            await apply();
            const authored = await save(page);
            assertSaved("add only the global verbatim setting", fitted, authored);
            await wraps(true);

            await open(page, "global-verbatim-width-reopened", authored, heading);
            await openLayout();
            assert.equal(await autofit.isChecked(), true);
            await autofit.uncheck();
            await apply();
            assertSaved("remove only the header default", original, await save(page));
            await wraps(false);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the document default removal", fitted, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("redo the document default removal", original, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "choose-chinese-and-japanese-pdf-line-breaks",
        async run(page) {
            const heading = "Localized notes";
            const attributes = ":pdf-theme: default-with-font-fallbacks\n:pdf-page-size: A5\n:pdf-page-margin: 36  \n:text-align: left\n";
            const body = "Inspect the main control panel before operation 注意事項を確認してから操作を開始してください。\n\nRead the controls carefully.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const enabled = documentBytes(heading, attributes + ":scripts: cjk\n", body, "crlf");
            const disabled = documentBytes(heading, attributes + ":!scripts:\n", body, "crlf");
            const form = page.getByRole("form", { name: "PDF publishing layout", exact: true });
            const scripts = form.getByLabel("Chinese and Japanese line breaks", { exact: true });
            const openLayout = () => page.getByRole("button", { name: "PDF publishing layout…", exact: true }).click();
            const apply = async () => {
                await form.getByRole("button", { name: "Apply publishing layout", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            const checkWrap = async (reflow) => {
                if (!pdfPreview) return;
                const text = extractPdfText(await publishedPdf(page));
                assert.match(text, /開始してください。/);
                const line = text.split(/\r?\n/).find((row) => row.includes("before operation"));
                assert.equal(line.includes("注意事項"), reflow, line);
            };

            await open(page, "ordinary-pdf-line-breaks", original, heading);
            await openLayout();
            assert.equal(await scripts.inputValue(), "");
            await scripts.selectOption("cjk");
            await apply();
            const saved = await save(page);
            assertSaved("add the script mode without altering the Japanese text", enabled, saved);
            await checkWrap(true);
            await open(page, "reopen-chinese-and-japanese-line-breaks", saved, heading);
            await openLayout();
            assert.equal(await scripts.inputValue(), "cjk");
            await scripts.selectOption("off");
            await apply();
            assertSaved("set an explicit line breaking override", disabled, await save(page));
            await checkWrap(false);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the explicit unset", enabled, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("redo the explicit unset", disabled, await save(page));
            await openLayout();
            assert.equal(await scripts.inputValue(), "off");
            await scripts.selectOption("");
            await apply();
            assertSaved("return to the publisher line breaking default", original, await save(page));
            await checkWrap(false);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "configure-pdf-word-hyphenation",
        async run(page) {
            const heading = "Service notes";
            const attributes = ":lang: en\n:pdf-theme: default\n:pdf-page-size: A5\n:pdf-page-margin: 70\n:text-align: left  \n";
            const body = "Before restarting the controller, read the operating procedures and recommendations. Documentation describes maintenance administration, computational instrumentation, and internationalization. The equipment evaluator records a representative demonstration.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const automatic = documentBytes(heading, attributes + ":hyphens:\n", body, "crlf");
            const french = documentBytes(heading, attributes + ":hyphens: fr\n", body, "crlf");
            const disabled = documentBytes(heading, attributes + ":!hyphens:\n", body, "crlf");
            const form = page.getByRole("form", { name: "PDF publishing layout", exact: true });
            const hyphens = form.getByLabel("Word hyphenation", { exact: true });
            const openLayout = () => page.getByRole("button", { name: "PDF publishing layout…", exact: true }).click();
            const applyButton = () => form.getByRole("button", { name: "Apply publishing layout", exact: true });
            const apply = async () => {
                await applyButton().click();
                await form.waitFor({ state: "hidden" });
            };
            const pdfText = async () => pdfPreview && process.env.PDF_TEXT_HYPHEN === "1"
                ? extractPdfText(await publishedPdf(page)) : null;

            await open(page, "pdf-hyphenation-language", original, heading);
            await openLayout();
            assert.equal(await hyphens.inputValue(), "");
            await hyphens.selectOption("language");
            await apply();
            assertSaved("use the document language", automatic, await save(page));
            const english = await pdfText();
            if (english) {
                assert.match(english, /operating pro(?:\u00ad|-)\ncedures/);
                assert.doesNotMatch(english, /Documentation des(?:\u00ad|-)\ncribes/);
            }
            await openLayout();
            assert.equal(await hyphens.inputValue(), "language");
            await hyphens.selectOption({ label: "French" });
            await apply();
            const saved = await save(page);
            assertSaved("select a different dictionary", french, saved);
            const printed = await pdfText();
            if (printed) assert.match(printed, /Documentation des(?:\u00ad|-)\ncribes/);
            await open(page, "reopen-pdf-hyphenation", saved, heading);
            await openLayout();
            assert.equal(await hyphens.inputValue(), "fr");
            await hyphens.selectOption("off");
            await apply();
            assertSaved("disable word hyphenation explicitly", disabled, await save(page));
            const unhyphenated = await pdfText();
            if (unhyphenated) assert.doesNotMatch(unhyphenated, /(?:\u00ad|-)\n/);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the switch to disabled", french, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("redo the switch to disabled", disabled, await save(page));
            await openLayout();
            await hyphens.selectOption("");
            await apply();
            assertSaved("restore inherited word hyphenation", original, await save(page));

            const britishLocale = documentBytes(heading, attributes.replace(":lang: en\n", ":lang: en-GB\n"), body, "crlf");
            await open(page, "unsupported-automatic-pdf-dictionary", britishLocale, heading);
            await openLayout();
            await hyphens.selectOption("language");
            await applyButton().click();
            assert.match(await form.getByRole("alert").innerText(), /choose a hyphenation dictionary/i);
            await hyphens.selectOption({ label: "English (United Kingdom)" });
            await apply();
            const uk = documentBytes(heading, attributes.replace(":lang: en\n", ":lang: en-GB\n") + ":hyphens: en_uk\n", body, "crlf");
            assertSaved("choose a supported dictionary for the imported locale", uk, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "choose-visible-web-address-prefixes",
        async run(page) {
            const heading = "Equipment reference";
            const direct = "https://example.net/direct";
            const service = "https://example.net/service";
            const help = "http://example.org/help";
            const email = "mailto:service@example.org";
            const attributes = ":back-cover-image: none\n:media: print  \n:show-link-uri:\n:print-setting: short\n:hide-uri-scheme: {print-setting}  \n";
            const body = `Open ${direct} and ${service}[Service portal].\n\nUse <${help}>. Ask ${email}[Service team].  \n`;
            const original = documentBytes(heading, attributes, body, "crlf");
            const full = documentBytes(heading, attributes.replace(":hide-uri-scheme: {print-setting}", ":!hide-uri-scheme:"), body, "crlf");
            const base = attributes.replace(":hide-uri-scheme: {print-setting}  \n", "");
            const inherited = documentBytes(heading, base, body, "crlf");
            const short = documentBytes(heading, base + ":hide-uri-scheme:\n", body, "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const form = page.getByRole("form", { name: "PDF publishing layout", exact: true });
            const prefixes = form.getByLabel("Web address prefixes", { exact: true });
            const addresses = form.getByLabel("Web addresses beside links", { exact: true });
            const openLayout = () => page.getByRole("button", { name: "PDF publishing layout…", exact: true }).click();
            const apply = async () => {
                await form.getByRole("button", { name: "Apply publishing layout", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            const checkLabels = async (hidden, checkPdf) => {
                const visible = (url) => hidden ? url.replace(/^https?:\/\//, "") : url;
                for (const [url, label] of [[direct, visible(direct)], [service, "Service portal"], [help, visible(help)], [email, "Service team"]]) {
                    assert.equal(await canvas.locator(`a[href="${url}"]`).textContent(), label);
                }
                if (!pdfPreview || !checkPdf) return;
                const bytes = await publishedPdf(page);
                const text = extractPdfText(bytes).replace(/\s+/g, " ");
                assert(text.includes(`Open ${visible(direct)} and Service portal [${visible(service)}].`), text);
                assert(text.includes(`Use ${visible(help)}. Ask Service team [${hidden ? "service@example.org" : email}].`), text);
                if (process.env.PDF_GEOMETRY_PYTHON) {
                    const destinations = execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
uris = [ref.get_object().get('/A', {}).get('/URI') for p in pdf.pages for ref in p.get('/Annots', [])]
print(json.dumps([uri for uri in uris if uri]))
`], { input: bytes, encoding: "utf8" });
                    assert.deepEqual(JSON.parse(destinations), [direct, service, help, email]);
                }
            };

            await open(page, "preserve-imported-uri-prefix-setting", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await checkLabels(true, true);
            await openLayout();
            assert.equal(await prefixes.inputValue(), "hide");
            assert.equal(await addresses.inputValue(), "show");
            await apply();
            assertSaved("leave imported link display settings exact", original, await save(page));

            await openLayout();
            await prefixes.selectOption("show");
            await page.keyboard.press("Escape");
            await form.waitFor({ state: "hidden" });
            assertSaved("Escape keeps the imported setting", original, await save(page));

            await openLayout();
            await prefixes.selectOption("show");
            await apply();
            assertSaved("show complete addresses without changing link source", full, await save(page));
            await checkLabels(false, true);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the explicit address-prefix override", original, await save(page));
            await checkLabels(true, false);
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            const saved = await save(page);
            assertSaved("redo the explicit address-prefix override", full, saved);

            await open(page, "reopened-uri-prefix-setting", saved, heading);
            await openLayout();
            assert.equal(await prefixes.inputValue(), "show");
            await prefixes.selectOption("");
            await apply();
            assertSaved("inherit the complete address default", inherited, await save(page));
            await checkLabels(false, false);
            await openLayout();
            await prefixes.selectOption("hide");
            await apply();
            assertSaved("hide prefixes using ordinary AsciiDoc syntax", short, await save(page));
            await checkLabels(true, true);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "choose-a-version-label-in-the-byline",
        async run(page) {
            const heading = "Inspection guide";
            const attributes = "Ada Smith <ada@example.org>\nv5.1, 2026-04-04: Field proof\n:title-page:\n:back-cover-image: none\n:edition-name: Edition\n:mode: private\n:version-label: {edition-name}  \n";
            const body = "== Inspection\n\nRefer to edition {revnumber}.  \n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const label = "Service & <12> [tier] {mode}";
            const changed = documentBytes(heading, attributes.replace("{edition-name}", "Service & <12> [tier] \\{mode}"), body, "crlf");
            const hidden = documentBytes(heading, attributes.replace(":version-label: {edition-name}", ":!version-label:"), body, "crlf");
            const inherited = documentBytes(heading, attributes.replace(":version-label: {edition-name}  \n", ""), body, "crlf");
            const form = page.getByRole("form", { name: "Document settings", exact: true });
            const choice = form.getByLabel("Revision label", { exact: true });
            const text = form.getByLabel("Custom revision label", { exact: true });
            const canvas = page.frameLocator(".preview > iframe");
            const openRevision = async () => {
                await page.getByRole("button", { name: "Document settings", exact: true }).click();
                await form.getByText("Revision information", { exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply settings", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            const checkByline = async (label, checkPdf) => {
                const english = label ? `${label} ` : "";
                assert.equal((await canvas.locator(".revision-number").textContent()).trim(), `${english.toLowerCase()}5.1,`);
                assert.equal(await canvas.locator(".author").textContent(), "Ada Smith");
                if (!pdfPreview || !checkPdf) return;
                const data = extractPdfText(await publishedPdf(page)).replace(/\s+/g, " ");
                assert(data.includes(`Ada Smith ${english}5.1, 2026-04-04: Field proof`), data);
                assert(data.includes("Refer to edition 5.1."), data);
            };

            await open(page, "preserve-imported-version-label", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await checkByline("Edition", true);
            await openRevision();
            assert.equal(await choice.inputValue(), "custom");
            assert.equal(await text.inputValue(), "Edition");
            await apply();
            assertSaved("keep the original version label reference and revision line", original, await save(page));

            await openRevision();
            await text.fill("Discarded label");
            await page.keyboard.press("Escape");
            await form.waitFor({ state: "hidden" });
            assertSaved("Escape preserves the byline", original, await save(page));

            await openRevision();
            await text.fill(label);
            await apply();
            assertSaved("override only the version label", changed, await save(page));
            await checkByline(label, true);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the version-label override", original, await save(page));
            await checkByline("Edition", false);
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            const saved = await save(page);
            assertSaved("redo the version-label override", changed, saved);

            await open(page, "reopened-version-label", saved, heading);
            await openRevision();
            assert.equal(await choice.inputValue(), "custom");
            assert.equal(await text.inputValue(), label);
            await choice.selectOption("hidden");
            await apply();
            assertSaved("hide the label while keeping the revision and date", hidden, await save(page));
            await checkByline("", true);
            await openRevision();
            assert.equal(await choice.inputValue(), "hidden");
            await choice.selectOption("");
            await apply();
            assertSaved("restore the document default label", inherited, await save(page));
            await checkByline("Version", true);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "choose-document-wide-table-defaults",
        async run(page) {
            const heading = "Inspection guide";
            const prefix = ":back-cover-image: none\n:frame-choice: all\n";
            const originalSettings = ":table-frame: {frame-choice}  \n:table-grid: all\n:table-stripes: none\n";
            const body = ".First dimensions\n[%header,cols=\"1,1\"]\n|===\n|Level |Reading\n|Low |13\n|High |24\n|===\n\n<<<\n\n.Local choice\n[%header,cols=\"1,1\",frame=all,grid=all,stripes=none]\n|===\n|Local level |Reading\n|Low |21\n|High |32\n|===\n\n<<<\n\n:table-grid: cols\n\n.Later dimensions\n[%header,cols=\"1,1\"]\n|===\n|Later level |Reading\n|Low |13\n|High |24\n|===\n";
            const original = documentBytes(heading, prefix + originalSettings, body, "crlf");
            const changed = documentBytes(heading, prefix + ":table-frame: ends  \n:table-grid: rows\n:table-stripes: even\n", body, "crlf");
            const inherited = documentBytes(heading, prefix, body, "crlf");
            const form = page.getByRole("form", { name: "Document settings", exact: true });
            const frame = form.getByLabel("Table frame", { exact: true });
            const grid = form.getByLabel("Table grid lines", { exact: true });
            const stripes = form.getByLabel("Table row shading", { exact: true });
            const canvas = page.frameLocator(".preview > iframe");
            const openTableDefaults = async () => {
                await page.getByRole("button", { name: "Document settings", exact: true }).click();
                await form.getByText("Table defaults", { exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply settings", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            const styles = async () => canvas.locator("table.tableblock").evaluateAll(tables => tables.map(table =>
                [...table.classList].filter(value => /^(?:frame|grid|stripes)-/.test(value) && value !== "stripes-none").sort()));
            const initialStyles = [["frame-all", "grid-all"], ["frame-all", "grid-all"], ["frame-all", "grid-cols"]];
            const selectedStyles = [["frame-ends", "grid-rows", "stripes-even"], ["frame-all", "grid-all"], ["frame-ends", "grid-cols", "stripes-even"]];
            const pdfStyles = async () => {
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return null;
                return JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
def page_style(page):
    ops = page.get_contents().operations
    colors, rects, color = [], [], None
    for index, (args, op) in enumerate(ops[:-1]):
        if op in (b'scn', b'rg', b'g', b'k'):
            color = [round(float(component), 4) for component in args]
        if op == b're' and ops[index + 1][1] == b'f' and args[2] > 50 and 10 < args[3] < 45:
            rects.append([round(float(component), 2) for component in args])
            colors.append(color)
    return {'strokes': sum(op == b'S' for _, op in ops), 'colors': colors, 'rects': rects, 'text': page.extract_text()}
print(json.dumps([page_style(page) for page in pdf.pages]))
`], { input: await publishedPdf(page), encoding: "utf8" }));
            };

            await open(page, "preserve-imported-table-defaults", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            assert.deepEqual(await styles(), initialStyles);
            const originalPdf = await pdfStyles();
            if (originalPdf) {
                assert.deepEqual(originalPdf.map(page => page.strokes), [24, 24, 20]);
                assert(originalPdf.every(page => page.colors.length === 6 && page.colors.every(color => color.every(component => component === 1))));
            }
            await openTableDefaults();
            assert.equal(await frame.inputValue(), "all");
            assert.equal(await grid.inputValue(), "all");
            assert.equal(await stripes.inputValue(), "none");
            await apply();
            assertSaved("preserve the inherited table-frame reference and body settings", original, await save(page));

            await openTableDefaults();
            await frame.selectOption("none");
            await page.keyboard.press("Escape");
            await form.waitFor({ state: "hidden" });
            assertSaved("Escape retains all table defaults", original, await save(page));

            await openTableDefaults();
            await frame.selectOption("ends");
            await grid.selectOption("rows");
            await stripes.selectOption("even");
            await apply();
            assertSaved("replace only the header table defaults", changed, await save(page));
            assert.deepEqual(await styles(), selectedStyles);
            if (originalPdf) {
                const actual = await pdfStyles();
                assert.deepEqual(actual.map(page => page.strokes), [12, 24, 14]);
                assert.deepEqual(actual[1], originalPdf[1]);
                for (const index of [0, 2]) {
                    assert.equal(actual[index].text, originalPdf[index].text);
                    assert.deepEqual(actual[index].rects, originalPdf[index].rects);
                    assert.deepEqual(actual[index].colors.slice(0, 4), originalPdf[index].colors.slice(0, 4));
                    assert.deepEqual(actual[index].colors.slice(4), [[0.9765, 0.9765, 0.9765], [0.9765, 0.9765, 0.9765]]);
                }
            }
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the grouped table defaults change", original, await save(page));
            assert.deepEqual(await styles(), initialStyles);
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            const saved = await save(page);
            assertSaved("redo the grouped table defaults change", changed, saved);

            await open(page, "reopened-table-defaults", saved, heading);
            await openTableDefaults();
            assert.equal(await frame.inputValue(), "ends");
            assert.equal(await grid.inputValue(), "rows");
            assert.equal(await stripes.inputValue(), "even");
            for (const choice of [frame, grid, stripes]) await choice.selectOption("");
            await apply();
            assertSaved("reset the document defaults while preserving individual table styles", inherited, await save(page));
            assert.deepEqual(await styles(), initialStyles);
            if (originalPdf) assert.deepEqual(await pdfStyles(), originalPdf);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "configure-pdf-navigation",
        async run(page) {
            const heading = "Field service handbook";
            const attributes = ":pdf-theme: default\n:outlinelevels: 3\n:!outline-title:\n";
            const body = "== Inspect\n\nCheck the panel.\n\n=== Connections\n\nCheck the cables.\n\n==== Wiring\n\nCheck the routing.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const form = page.getByRole("form", { name: "PDF publishing layout", exact: true });
            const openLayout = async () => {
                await page.getByRole("button", { name: "PDF publishing layout…", exact: true }).click();
                await form.getByText("PDF bookmarks and opening view", { exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply publishing layout", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            const mentionTitle = form.getByLabel("Include document bookmark", { exact: true });
            const outline = form.getByLabel("Include PDF bookmarks", { exact: true });
            const label = form.getByLabel("Document bookmark label", { exact: true });
            const depth = form.getByLabel("Bookmark depth", { exact: true });
            const expanded = form.getByLabel(/^Expanded bookmark depth/);
            const displayed = form.getByLabel(/^Open PDF with/);

            await open(page, "pdf-navigation", original, heading);
            await openLayout();
            assert.equal(await outline.isChecked(), true);
            assert.equal(await mentionTitle.isChecked(), false);
            assert.equal(await depth.inputValue(), "3");
            await apply();
            assertSaved("unchanged-outline-settings", original, await save(page));

            await openLayout();
            await mentionTitle.check();
            await label.fill("Maintenance guide");
            await depth.fill("2");
            await expanded.fill("0");
            await displayed.selectOption("thumbs");
            await apply();
            const expected = documentBytes(heading,
                attributes.replace(":outlinelevels: 3\n:!outline-title:", ":outlinelevels: 2:0\n:outline-title: Maintenance guide")
                    + ":pdf-page-mode: thumbs\n", body, "crlf");
            const changed = await save(page);
            assertSaved("authored-pdf-bookmark-settings", expected, changed);
            if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                const navigation = await pdfNavigation(page);
                assert.equal(navigation.mode, "/UseThumbs");
                assert.deepEqual(navigation.entries, [["Maintenance guide", 0], ["Inspect", -1], [["Connections", 0]]]);
            }
            await open(page, "pdf-navigation-reopened", changed, heading);
            await openLayout();
            assert.equal(await mentionTitle.isChecked(), true);
            assert.equal(await label.inputValue(), "Maintenance guide");
            assert.equal(await depth.inputValue(), "2");
            assert.equal(await expanded.inputValue(), "0");
            assert.equal(await displayed.inputValue(), "thumbs");
            await outline.uncheck();
            await apply();
            const hidden = documentBytes(heading, ":pdf-theme: default\n:outlinelevels: 2:0\n:outline-title: Maintenance guide\n:pdf-page-mode: thumbs\n:!outline:\n", body, "crlf");
            assertSaved("disable-pdf-bookmarks", hidden, await save(page));
            if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                assert.deepEqual((await pdfNavigation(page)).entries, []);
            }
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo-disabling-pdf-bookmarks", expected, await save(page));
        },
    }, {
        id: "edit-inherited-pdf-navigation",
        async run(page) {
            const heading = "Inspection guide";
            const attributes = ":back-cover-image: none\n:book-label: Inspection & service\n:max-depth: 3\n:open-depth: 1\n:open-view: outline\n:outline-title: {book-label}  \n:outlinelevels: {max-depth}:{open-depth} \n:pdf-page-mode: {open-view}  \n";
            const body = "[#inspect]\n== Inspect\n\nCheck the panel.\n\n<<<\n\n[#connections]\n=== Connections\n\nCheck the cables.\n\n<<<\n\n[#wiring]\n==== Wiring\n\nCheck the routing. Read <<inspect>> and <<connections>>.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const settings = attributes
                .replace(":outline-title: {book-label}", ":outline-title: Guide &#60;12&#62; &#38; &#123;field&#125;")
                .replace("{max-depth}:{open-depth}", "{max-depth}:0");
            const override = documentBytes(heading, settings, body, "crlf");
            const form = page.getByRole("form", { name: "PDF publishing layout", exact: true });
            const openLayout = async () => {
                await page.getByRole("button", { name: "PDF publishing layout…", exact: true }).click();
                await form.getByText("PDF bookmarks and opening view", { exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply publishing layout", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            const label = form.getByLabel("Document bookmark label", { exact: true });
            const depth = form.getByLabel("Bookmark depth", { exact: true });
            const expanded = form.getByLabel("Expanded bookmark depth", { exact: true });
            const displayed = form.getByLabel("Open PDF with", { exact: true });

            await open(page, "inherited-pdf-navigation", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            const pdf = pdfPreview && process.env.PDF_GEOMETRY_PYTHON;
            const initial = pdf ? await pdfNavigation(page) : null;
            if (initial) {
                assert.equal(initial.mode, "/UseOutlines");
                assert.deepEqual(initial.entries, [["Inspection & service", 0], ["Inspect", 2], [["Connections", -1], [["Wiring", 0]]]]);
                assert.deepEqual(initial.outlinePages, [0, 0, [1, [2]]]);
                assert.equal(initial.destinations.inspect, 0);
                assert.equal(initial.destinations.connections, 1);
                assert.equal(initial.destinations.wiring, 2);
            }
            await openLayout();
            assert.equal(await label.inputValue(), "Inspection & service");
            assert.equal(await depth.inputValue(), "3");
            assert.equal(await expanded.inputValue(), "1");
            assert.equal(await displayed.inputValue(), "outline");
            await apply();
            assertSaved("preserve all imported PDF navigation references", original, await save(page));

            await openLayout();
            await label.fill("Discarded bookmark");
            await page.keyboard.press("Escape");
            await form.waitFor({ state: "hidden" });
            assertSaved("Escape preserves imported PDF navigation", original, await save(page));

            await openLayout();
            await label.fill("Guide <12> & {field}");
            await expanded.fill("0");
            await apply();
            assertSaved("override only the label and expansion depth", override, await save(page));
            if (initial) {
                const actual = await pdfNavigation(page);
                assert.equal(actual.mode, initial.mode);
                assert.deepEqual(actual.entries, [["Guide <12> & {field}", 0], ["Inspect", -2], [["Connections", -1], [["Wiring", 0]]]]);
                assert.deepEqual(actual.outlinePages, initial.outlinePages);
                assert.deepEqual(actual.destinations, initial.destinations);
                assert.deepEqual(actual.paper, initial.paper);
            }
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the two setting overrides", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            const saved = await save(page);
            assertSaved("redo the two setting overrides", override, saved);

            await open(page, "reopened-pdf-navigation", saved, heading);
            await openLayout();
            assert.equal(await label.inputValue(), "Guide <12> & {field}");
            assert.equal(await depth.inputValue(), "3");
            assert.equal(await expanded.inputValue(), "0");
            assert.equal(await displayed.inputValue(), "outline");
            await displayed.selectOption("none");
            await apply();
            const pageOnly = documentBytes(heading, settings.replace(":pdf-page-mode: {open-view}", ":pdf-page-mode: none"), body, "crlf");
            assertSaved("override only the opening preference", pageOnly, await save(page));
            if (initial) {
                const actual = await pdfNavigation(page);
                assert.equal(actual.mode, "/UseNone");
                assert.deepEqual(actual.outlinePages, initial.outlinePages);
            }
            await openLayout();
            await displayed.selectOption("");
            await apply();
            const defaultView = documentBytes(heading, settings.replace(":pdf-page-mode: {open-view}  \n", ""), body, "crlf");
            assertSaved("return to the publishing default", defaultView, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "hide-a-section-heading-in-the-pdf-body",
        async run(page) {
            const heading = "Field handbook";
            const attributes = ":back-cover-image: none\n:toc:\n:sectnums:\n";
            const body = "[#inspection]\n[.instructions,outlinelevels=2]  \n== Inspection procedure\n\nInspect the front panel fully.  \n\n<<<\n\n[#retest]\n== Retest procedure\n\nBefore moving on, read <<inspection>>.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const hiddenBody = body.replace("== Inspection procedure", "[%notitle]\n== Inspection procedure");
            const hidden = documentBytes(heading, attributes, hiddenBody, "crlf");
            const renamed = documentBytes(heading, attributes, hiddenBody.replace("== Inspection procedure", "== Inspection procedure notes"), "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const form = page.getByRole("form", { name: "Section properties", exact: true });
            const check = form.getByLabel("Hide heading in PDF body", { exact: true });
            const section = canvas.locator("h2#inspection[contenteditable='true']");
            const openSection = async () => {
                await section.click();
                await page.getByRole("button", { name: "Section properties", exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply section style", exact: true }).click();
                try {
                    await form.waitFor({ state: "hidden" });
                } catch (error) {
                    const alerts = await form.getByRole("alert").allTextContents();
                    if (alerts.length) throw new Error(alerts.join("\n"), { cause: error });
                    throw error;
                }
            };
            const verify = async (hidden, title = "Inspection procedure") => {
                await section.filter({ hasText: exactText(`1. ${title}`) }).waitFor();
                await canvas.locator("#toc a[href='#inspection']").filter({ hasText: exactText(`1. ${title}`) }).waitFor();
                assert.equal(await canvas.locator(".paragraph a[href='#inspection']").textContent(), title);
                if (!pdfPreview || !process.env.PDF_GEOMETRY_PYTHON) return;
                const actual = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
def headings(entries):
    return [title for entry in entries for title in (headings(entry) if isinstance(entry, list) else [entry.title])]
print(json.dumps({'pageText': [page.extract_text() for page in pdf.pages], 'outline': headings(pdf.outline),
    'destinations': {key: pdf.get_destination_page_number(value) for key, value in pdf.named_destinations.items()}}))
`], { input: await publishedPdf(page), encoding: "utf8" }));
                const firstPage = actual.pageText[0].split("\n");
                assert.equal(firstPage.filter(line => line.startsWith(`1. ${title}`)).length, hidden ? 1 : 2);
                assert(firstPage.includes("Inspect the front panel fully."));
                assert(actual.pageText[1].includes(`Before moving on, read ${title}.`));
                assert(actual.outline.includes(`1. ${title}`));
                assert.equal(actual.destinations.inspection, 0);
                assert.equal(actual.destinations.retest, 1);
            };

            await open(page, "hide-a-section-title-in-the-printed-body", original, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            await verify(false);
            await openSection();
            assert.equal(await check.isChecked(), false);
            await check.check();
            await page.keyboard.press("Escape");
            await form.waitFor({ state: "hidden" });
            assertSaved("Escape keeps the section heading visible in PDF", original, await save(page));

            await openSection();
            await check.check();
            await apply();
            assertSaved("hide only the heading in the PDF body", hidden, await save(page));
            await verify(true);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the PDF heading visibility change", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            const saved = await save(page);
            assertSaved("redo the PDF heading visibility change", hidden, saved);

            await open(page, "reopened-hidden-section-title", saved, heading);
            await openSection();
            assert.equal(await check.isChecked(), true);
            assert.equal(await form.getByLabel("Section style", { exact: true }).evaluate(control => control.ownerDocument.activeElement === control), true);
            await page.keyboard.press("Escape");
            await form.waitFor({ state: "hidden" });
            await section.click();
            await page.keyboard.press("End");
            await page.keyboard.insertText(" notes");
            assertSaved("edit the title of a section hidden in the PDF body", renamed, await save(page));
            await verify(true, "Inspection procedure notes");
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the title edit independently", hidden, await save(page));

            await openSection();
            await check.uncheck();
            await apply();
            assertSaved("restore only the printed section heading", original, await save(page));
            await verify(false);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "choose-a-section-pdf-bookmark-depth",
        async run(page) {
            const heading = "Inspection guide";
            const attributes = ":back-cover-image: none\n:branch-depth: 2\n:outlinelevels: 1\n:toc:\n:toclevels: 3\n";
            const body = "[#inspect]\n[.inspection, outlinelevels=\"{branch-depth}\", reftext=\"Inspection, manual\"]  \n== Inspect\n\nCheck the panel.\n\n<<<\n\n[#connections]\n=== Connections\n\nCheck the cables.\n\n<<<\n\n[#wiring]\n==== Wiring\n\nCheck the routing. Read <<inspect>> and <<connections>>.\n\n<<<\n\n[#retest]\n== Retest\n\nInspect the controls.\n\n[#controller]\n=== Controller\n\nRead <<wiring>>.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const changed = documentBytes(heading, attributes, body.replace('outlinelevels="{branch-depth}"', 'outlinelevels="3"'), "crlf");
            const resetBody = body.replace(' outlinelevels="{branch-depth}",', "");
            const inherited = documentBytes(heading, attributes, resetBody, "crlf");
            const suppressed = documentBytes(heading, attributes, resetBody.replace("== Inspect", "[outlinelevels=0]\n== Inspect"), "crlf");
            const canvas = page.frameLocator(".preview > iframe");
            const form = page.getByRole("form", { name: "Section properties", exact: true });
            const openSection = async () => {
                await canvas.getByRole("heading", { name: "Inspect", exact: true }).click();
                await page.getByRole("button", { name: "Section properties", exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply section style", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            const depth = form.getByLabel("PDF bookmark depth", { exact: true });
            const tocLabels = () => canvas.locator("#toc a").allTextContents();
            const pdf = pdfPreview && process.env.PDF_GEOMETRY_PYTHON;

            await open(page, "inherited-section-bookmark-depth", original, heading);
            const contents = await tocLabels();
            assert.deepEqual(contents, ["Inspect", "Connections", "Wiring", "Retest", "Controller"]);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            const initial = pdf ? await pdfNavigation(page) : null;
            const fixed = [["Inspection guide", 0], ["Table of Contents", 0]];
            if (initial) {
                assert.deepEqual(initial.entries, [...fixed, ["Inspect", 1], [["Connections", 0]], ["Retest", 0]]);
                assert.deepEqual(initial.outlinePages, [0, 0, 0, [1], 3]);
            }
            await openSection();
            assert.equal(await depth.inputValue(), "2");
            await apply();
            assertSaved("preserve the local depth reference on Apply", original, await save(page));

            await openSection();
            await depth.fill("0");
            await page.keyboard.press("Escape");
            await form.waitFor({ state: "hidden" });
            assertSaved("Escape leaves the selected section unchanged", original, await save(page));

            await openSection();
            await depth.fill("3");
            await apply();
            assertSaved("override only the selected branch depth", changed, await save(page));
            const checkOutline = async (entries, pages) => {
                assert.deepEqual(await tocLabels(), contents);
                if (!initial) return;
                const actual = await pdfNavigation(page);
                assert.deepEqual(actual.entries, entries);
                assert.deepEqual(actual.outlinePages, pages);
                assert.deepEqual(actual.destinations, initial.destinations);
                assert.deepEqual(actual.paper, initial.paper);
            };
            await checkOutline([...fixed, ["Inspect", 2], [["Connections", -1], [["Wiring", 0]]], ["Retest", 0]], [0, 0, 0, [1, [2]], 3]);

            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the section bookmark override", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            const saved = await save(page);
            assertSaved("redo the section bookmark override", changed, saved);
            await open(page, "reopened-section-bookmark-depth", saved, heading);
            await openSection();
            assert.equal(await depth.inputValue(), "3");
            await depth.fill("");
            await apply();
            assertSaved("inherit the parent document bookmark depth", inherited, await save(page));
            await checkOutline([...fixed, ["Inspect", 0], ["Retest", 0]], [0, 0, 0, 3]);

            await openSection();
            assert.equal(await depth.inputValue(), "");
            await depth.fill("0");
            await apply();
            assertSaved("exclude only this section from PDF bookmarks", suppressed, await save(page));
            await checkOutline([...fixed, ["Retest", 0]], [0, 0, 3]);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "choose-custom-paper-dimensions",
        async run(page) {
            const heading = "Equipment reference";
            const attributes = ":pdf-theme: default\n:pdf-page-size: 6in x 9in\n";
            const body = "Reference text remains in the document.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const form = page.getByRole("form", { name: "Document settings", exact: true });
            const openLayout = async () => {
                await page.getByRole("button", { name: "Document settings", exact: true }).click();
                await form.getByText("Contents, numbering, and page layout", { exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply settings", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            const width = form.getByLabel("Paper width", { exact: true });
            const height = form.getByLabel("Paper height", { exact: true });
            const custom = form.getByLabel("Custom paper size", { exact: true });

            await open(page, "custom-paper-size", original, heading);
            await openLayout();
            assert.equal(await custom.isChecked(), true);
            assert.equal(await width.inputValue(), "6in");
            assert.equal(await height.inputValue(), "9in");
            await apply();
            assertSaved("unchanged-imported-paper-size", original, await save(page));

            await openLayout();
            await width.fill("5in");
            await height.fill("8in");
            await form.getByLabel("PDF orientation", { exact: true }).selectOption("landscape");
            await apply();
            const expected = documentBytes(heading, attributes.replace("6in x 9in", "[5in, 8in]")
                + ":pdf-page-layout: landscape\n", body, "crlf");
            const changed = await save(page);
            assertSaved("authored-custom-paper-size", expected, changed);
            if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                assert.deepEqual((await pdfNavigation(page)).paper, [576, 360]);
            }

            await open(page, "custom-size-reopened", changed, heading);
            await openLayout();
            assert.equal(await width.inputValue(), "5in");
            assert.equal(await height.inputValue(), "8in");
            await height.fill("0mm");
            await form.getByRole("button", { name: "Apply settings", exact: true }).click();
            await form.getByRole("alert").getByText(/positive width and height/).waitFor();
            await form.getByRole("button", { name: "Cancel", exact: true }).click();
            assertSaved("invalid-paper-size-leaves-document", changed, await save(page));
            await openLayout();
            await custom.uncheck();
            const paperSize = form.getByLabel("PDF paper size", { exact: true });
            const sizes = await form.locator("#document-paper-sizes option").evaluateAll(elements => elements.map(option => option.value));
            assert.equal(new Set(sizes.map(size => size.toUpperCase())).size, 50);
            assert(sizes.includes("SRA4"));
            await paperSize.fill("SRA4");
            await apply();
            const pressSize = Buffer.from(expected.toString().replace("[5in, 8in]", "SRA4"));
            assertSaved("choose-a-print-production-paper-size", pressSize, await save(page));
            if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                assert.deepEqual((await pdfNavigation(page)).paper, [907.09, 637.8]);
            }
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo-print-production-paper", expected, await save(page));
            await openLayout();
            await custom.uncheck();
            await paperSize.fill("A5");
            await apply();
            assertSaved("return-to-standard-paper", Buffer.from(expected.toString().replace("[5in, 8in]", "A5")), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo-standard-paper", expected, await save(page));
        },
    }, {
        id: "fill-template-running-content-fields",
        async run(page) {
            const heading = "Equipment handbook";
            const attributes = ":doctype: book\n:pdf-theme: treadreader-theme-emea-ramp.yml\n:pdf-themesdir: ../_themes\n:revnumber: 1.0\n:_doclang: EN\n";
            const body = "== Inspect the assembly\n\nBody text stays the same.\n\n<<<\n\nCheck the running footer on the second body page.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const layout = page.getByRole("form", { name: "PDF publishing layout", exact: true });
            const openFields = async () => {
                await page.getByRole("button", { name: "PDF publishing layout…", exact: true }).click();
                await layout.getByText("Template header and footer fields", { exact: true }).click();
            };
            const apply = async () => {
                await layout.getByRole("button", { name: "Apply publishing layout", exact: true }).click();
                await layout.waitFor({ state: "hidden" });
            };
            const kind = layout.getByLabel("Type of manual", { exact: true });
            const documentNumber = layout.getByLabel("Document number", { exact: true });

            await open(page, "template-running-content", original, heading);
            await openFields();
            assert.equal(await layout.getByLabel("Page number", { exact: true }).count(), 0);
            await documentNumber.fill("FS-127");
            await kind.fill("Installation guide");
            await apply();
            const expected = documentBytes(heading, attributes + ":_document_number: FS-127\n:_type_of_manual: Installation guide\n", body, "crlf");
            const authored = await save(page);
            assertSaved("authored-template-running-content", expected, authored);
            const actual = await publishedBodyText(page);
            assert.match(actual, /FS-127/);
            assert.match(actual, /Installation guide/);

            await open(page, "template-running-content-reopened", authored, heading);
            await openFields();
            assert.equal(await documentNumber.inputValue(), "FS-127");
            assert.equal(await kind.inputValue(), "Installation guide");
            await layout.getByRole("button", { name: "Reset Type of manual", exact: true }).click();
            await apply();
            const reset = documentBytes(heading, attributes + ":_document_number: FS-127\n", body, "crlf");
            assertSaved("restore-template-default-for-one-field", reset, await save(page));
            assert.doesNotMatch(await publishedBodyText(page), /Installation guide/);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo-template-running-field-reset", expected, await save(page));
        },
    }, {
        id: "report-an-unavailable-publishing-template",
        async run(page) {
            const title = "Independent publisher settings";
            const file = process.env.PDF_INVALID_TEMPLATE_FILE;
            const label = process.env.PDF_INVALID_TEMPLATE;
            const attributes = `:pdf-theme: ${file}\n:pdf-themesdir: ../_themes\n`;
            const body = "Keep this document.\n";
            const original = documentBytes(title, attributes, body, "crlf");
            await open(page, "unavailable-template", original, title);
            await page.getByRole("button", { name: "Document settings", exact: true }).click();
            const settings = page.getByRole("form", { name: "Document settings", exact: true });
            const unavailable = settings.getByRole("option", { name: `${label} (unavailable)`, exact: true });
            const option = await unavailable.evaluate((element) => ({ disabled: element.disabled, selected: element.selected }));
            assert.deepEqual(option, { disabled: true, selected: true });
            await settings.getByRole("status").getByText(/could not load this publishing template/i).waitFor();
            await settings.getByRole("button", { name: "Cancel", exact: true }).click();
            assertSaved("the unavailable imported template and source stay intact", original, await save(page));

            await page.getByRole("button", { name: "Document settings", exact: true }).click();
            await settings.getByRole("combobox", { name: "Template", exact: true }).selectOption({ label: process.env.PDF_TABLE_TEMPLATE });
            await settings.getByRole("button", { name: "Apply settings", exact: true }).click();
            await settings.waitFor({ state: "hidden" });
            assert.match((await save(page)).toString(), /:pdf-theme: treadreader-theme\.yml\r\n/);
            if (pdfPreview) {
                assert.match(await publishedBodyText(page), /Keep this document\./);
            }
        },
    }, {
        id: "choose-title-page-artwork",
        async run(page) {
            const heading = "Equipment reference";
            const attributes = ":title-page:\n:pdf-theme: default\n";
            const body = "== Inspect the assembly\n\nBody text stays the same.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            const layout = page.getByRole("form", { name: "PDF publishing layout", exact: true });
            const openFields = async () => {
                await page.getByRole("button", { name: "PDF publishing layout…", exact: true }).click();
                await layout.getByText("Page artwork", { exact: true }).click();
            };
            const apply = async () => {
                await layout.getByRole("button", { name: "Apply publishing layout", exact: true }).click();
                await layout.waitFor({ state: "hidden" });
            };
            await open(page, "choose-title-artwork", original, heading);
            await openFields();
            await layout.getByLabel("Upload title page logo", { exact: true }).setInputFiles({
                name: "equipment-logo.png", mimeType: "image/png", buffer: Buffer.from(testPng, "base64"),
            });
            await layout.getByText("Embedded image", { exact: true }).waitFor();
            await apply();
            const expected = documentBytes(heading, attributes + `:title-logo-image: image:data:image/png;base64,${testPng}[]\n`, body, "crlf");
            const authored = await save(page);
            assertSaved("authored-title-page-logo", expected, authored);
            if (pdfPreview && process.env.PDF_GEOMETRY_PYTHON) {
                const pdf = await publishedPdf(page);
                const images = execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
from io import BytesIO
import json, sys
from pypdf import PdfReader
reader = PdfReader(BytesIO(sys.stdin.buffer.read()))
print(json.dumps([[(i.image.width, i.image.height) for i in p.images] for p in reader.pages]))
`], { input: pdf, encoding: "utf8" });
                assert.deepEqual(JSON.parse(images), [[[8, 6]], []]);
            }
            await open(page, "title-artwork-reopened", authored, heading);
            await openFields();
            await layout.getByText("Embedded image", { exact: true }).waitFor();
            await layout.getByRole("button", { name: "Reset title page logo", exact: true }).click();
            await apply();
            assertSaved("restore-title-page-logo-default", original, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo-title-page-logo-reset", expected, await save(page));
        },
    }].filter(({ id }) => {
        if (id === "fill-template-running-content-fields") {
            return process.env.PDF_SECOND_TEMPLATE === "Treadreader Emea Ramp" && pdfPreview;
        }
        if (id === "report-an-unavailable-publishing-template") {
            return process.env.PDF_INVALID_TEMPLATE && process.env.PDF_INVALID_TEMPLATE_FILE && process.env.PDF_TABLE_TEMPLATE && pdfPreview;
        }
        return true;
    });
}

async function publishedBodyText(page) {
    const [response] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
            && response.request().method() === "POST", { timeout: 90000 }),
        page.getByRole("button", { name: "PDF preview", exact: true }).click(),
    ]);
    assert(response.ok(), `PDF preview returned HTTP ${response.status()}`);
    const text = extractPdfText(await response.body());
    await page.getByRole("button", { name: "Back to editor", exact: true }).click();
    return text;
}

async function pdfNavigation(page) {
    const [response] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
            && response.request().method() === "POST", { timeout: 90000 }),
        page.getByRole("button", { name: "PDF preview", exact: true }).click(),
    ]);
    assert(response.ok(), `PDF preview returned HTTP ${response.status()}`);
    const navigation = execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
def nodes(entries):
    return [nodes(entry) if isinstance(entry, list) else [entry.title, entry.get('/Count')] for entry in entries]
def pages(entries):
    return [pages(entry) if isinstance(entry, list) else pdf.get_destination_page_number(entry) for entry in entries]
box = pdf.pages[0].mediabox
print(json.dumps({'mode': pdf.root_object['/PageMode'], 'entries': nodes(pdf.outline),
    'outlinePages': pages(pdf.outline), 'destinations': {key: pdf.get_destination_page_number(value) for key, value in pdf.named_destinations.items()},
    'paper': [float(box.width), float(box.height)]}))
`], { input: await response.body(), encoding: "utf8" });
    await page.getByRole("button", { name: "Back to editor", exact: true }).click();
    return JSON.parse(navigation);
}

async function pageNumberPosition(page) {
    const [response] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
            && response.request().method() === "POST", { timeout: 90000 }),
        page.getByRole("button", { name: "PDF preview", exact: true }).click(),
    ]);
    assert(response.ok(), `PDF preview returned HTTP ${response.status()}`);
    const pageXml = extractPdfText(await response.body(), ["-f", "2", "-l", "2", "-bbox"]);
    await page.getByRole("button", { name: "Back to editor", exact: true }).click();
    assert.match(pageXml, /<word[^>]*>control<\/word>/, "the measured PDF page must be the first body page");
    const folio = pageXml.match(/<word xMin="([\d.]+)"[^>]*>1<\/word>/);
    return folio ? Number(folio[1]) : null;
}
