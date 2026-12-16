import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";
import {readFileSync} from "node:fs";
import {extractPdfText} from "./pdf-text.mjs";

const basePageAttributes = ":pdf-theme: default\n:pdf-page-size: [600pt,400pt]\n:pdf-page-margin: [36pt,36pt]\n";

async function openArtwork(page) {
    await chooseCommand(page, "document", "PDF publishing layout…");
    const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
    await form.getByText("Page artwork", {exact: true}).click();
    return form;
}

async function placement(form, artwork) {
    await form.getByText(`${artwork} placement and size`, {exact: true}).click();
}

async function apply(form) {
    await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
    await form.waitFor({state: "hidden"});
}

function choice(form, name) {
    return form.getByRole("combobox", {name, exact: true});
}

async function measure(form, field, amount, unit) {
    await form.getByLabel(field, {exact: true}).fill(amount);
    await choice(form, `${field} unit`).selectOption(unit);
}

function assertArtworkGeometry(pdf, expected) {
    const script = `
import io, json, sys
from pypdf import PdfReader
from pypdf.generic import ContentStream
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
identity = (1, 0, 0, 1, 0, 0)
def compose(parent, child):
    a, b, c, d, x, y = parent
    j, k, l, m, n, o = map(float, child)
    return a*j+c*k, b*j+d*k, a*l+c*m, b*l+d*m, a*n+c*o+x, b*n+d*o+y
def images(operations, resources, transform):
    stack = []
    for operands, opcode in operations:
        if opcode == b'q':
            stack.append(transform)
        elif opcode == b'Q':
            transform = stack.pop()
        elif opcode == b'cm':
            transform = compose(transform, operands)
        elif opcode == b'Do':
            xobj = resources.get('/XObject', {}).get(operands[0])
            if xobj is None: continue
            xobj = xobj.get_object()
            if xobj.get('/Subtype') == '/Form':
                yield from images(ContentStream(xobj, pdf).operations, xobj.get('/Resources', resources), compose(transform, xobj.get('/Matrix', identity)))
            elif xobj.get('/Subtype') == '/Image' and (xobj.get('/Width'), xobj.get('/Height')) == (8, 6):
                a, b, c, d, x, y = transform
                assert b == c == 0
                yield [x, y, a, d]
print(json.dumps([sorted(images(pg.get_contents().operations, pg.get('/Resources', {}), identity)) for pg in pdf.pages]))
`;
    const result = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", script], {input: pdf, encoding: "utf8"}));
    const order = rects => [...rects].sort((a, b) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2]);
    assert.equal(result.length, expected.length, "page count");
    for (const [index, actual] of result.entries()) {
        const wanted = order(expected[index]);
        assert.equal(actual.length, wanted.length, `artwork count on page ${index + 1}`);
        for (const [number, box] of actual.entries()) {
            assert(box.every((value, coordinate) => Math.abs(value - wanted[number][coordinate]) < .1),
                `artwork on page ${index + 1}: ${JSON.stringify(box)} instead of ${JSON.stringify(wanted[number])}`);
        }
    }
}

export function artworkPlacementWorkflows({open, preview, save, assertSaved, documentBytes, testPng, publishedPdf, enabled}) {
    if (!enabled) return [];
    const asset = `image:data:image/png;base64,${testPng}`;
    const source = (header, body, title = "Artwork placement") => documentBytes(title, header, body, "crlf");
    const geometry = async (browserPage, boxes) => {
        if (process.env.PDF_GEOMETRY_PYTHON) assertArtworkGeometry(await publishedPdf(browserPage), boxes);
    };
    return [{
        id: "position-and-size-title-page-logo-and-overlays",
        async run(page) {
            const body = "== Inspection\n\nKeep this paragraph.\n";
            const header = pageAttributes() +
                `:title-logo-image: ${asset}[pdfwidth=12pt,align=left,top=10vh,custom="a,b"]\n` +
                `:title-page-background-image: ${asset}[fit=contain,position="center",custom="keep,bg"]\n` +
                `:page-foreground-image: ${asset}[fit=scale-down,pdfwidth=24pt,position="center",custom='keep,fg']\n`;
            const original = source(header, body);
            const updatedHeader = header.replace("pdfwidth=12pt,align=left,top=10vh", "pdfwidth=72pt,align=right,top=20vh")
                .replace('fit=contain,position="center",custom="keep,bg"', 'fit=none,position="left top",custom="keep,bg",pdfwidth=80pt')
                .replace("fit=scale-down,pdfwidth=24pt,position=\"center\"", "fit=none,pdfwidth=40pt,position=\"right bottom\"");
            const expected = source(updatedHeader, body);
            await open(page, "title-artwork-placement", original, "Artwork placement");
            let form = await openArtwork(page);
            await placement(form, "Title page logo");
            assert.equal(await form.getByLabel("Title page logo PDF width", {exact: true}).inputValue(), "12");
            assert.equal(await choice(form, "Title page logo top offset unit").inputValue(), "vh");
            await form.getByRole("button", {name: "Cancel", exact: true}).click();
            assertSaved("opening artwork placement preserves the original macro fields", original, await save(page));
            form = await openArtwork(page);
            await placement(form, "Title page logo");
            await choice(form, "Title page logo alignment").selectOption("right");
            await measure(form, "Title page logo PDF width", "72", "pt");
            await measure(form, "Title page logo top offset", "20", "vh");
            await placement(form, "Title page background");
            await choice(form, "Title page background position").selectOption("left top");
            await choice(form, "Title page background fit").selectOption("none");
            await measure(form, "Title page background PDF width", "80", "pt");
            await placement(form, "Page foreground");
            await choice(form, "Page foreground position").selectOption("right bottom");
            await choice(form, "Page foreground fit").selectOption("none");
            await measure(form, "Page foreground PDF width", "40", "pt");
            await apply(form);
            assertSaved("update all three placement and sizing settings as one edit", expected, await save(page));
            await geometry(page, [[[0, 340, 80, 60], [492, 266, 72, 54], [560, 0, 40, 30]], [[560, 0, 40, 30]]]);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo every artwork geometry change together", original, await save(page));
            await open(page, "artwork-placement-reopened", expected, "Artwork placement");
            form = await openArtwork(page);
            await placement(form, "Title page background");
            assert.equal(await choice(form, "Title page background position").inputValue(), "left top");
            assert.equal(await form.getByLabel("Title page background PDF width", {exact: true}).inputValue(), "80");
            await placement(form, "Page foreground");
            assert.equal(await choice(form, "Page foreground position").inputValue(), "right bottom");
            await form.getByRole("button", {name: "Cancel", exact: true}).click();
            await preview(page).getByText("Keep this paragraph.", {exact: true}).waitFor();
            assertSaved("reopen the exact artwork configuration", expected, await save(page));
        },
    }, {
        id: "position-two-sided-artwork-and-restore-the-shared-background",
        async run(page) {
            const body = "First page.\n\n<<<\n\nSecond page.\n";
            const header = basePageAttributes +
                `:page-background-image: ${asset}[fit=none,pdfwidth=60pt,position=center]\n` +
                `:page-background-image-recto: ${asset}[fit=none,pdfwidth=20pt,position="right top"]\n` +
                `:page-background-image-verso: ${asset}[fit=none,pdfwidth=25pt,position="left bottom"]\n`;
            const changed = header.replace('pdfwidth=20pt,position="right top"', 'pdfwidth=40pt,position="left top"')
                .replace('pdfwidth=25pt,position="left bottom"', 'pdfwidth=50pt,position="right bottom"');
            await open(page, "two-sided-artwork", source(header, body), "Artwork placement");
            let form = await openArtwork(page);
            await placement(form, "Right-hand page background");
            await choice(form, "Right-hand page background position").selectOption("left top");
            await measure(form, "Right-hand page background PDF width", "40", "pt");
            await placement(form, "Left-hand page background");
            await choice(form, "Left-hand page background position").selectOption("right bottom");
            await measure(form, "Left-hand page background PDF width", "50", "pt");
            await apply(form);
            assertSaved("write independent positions and widths for the two page backgrounds", source(changed, body), await save(page));
            await geometry(page, [[[0, 370, 40, 30]], [[550, 0, 50, 37.5]]]);
            form = await openArtwork(page);
            await form.getByRole("button", {name: "Reset right-hand page background", exact: true}).click();
            await apply(form);
            const restored = changed.replace(/^:page-background-image-recto:.*\n/m, "");
            assertSaved("restore the shared background on the right-hand page", source(restored, body), await save(page));
            await geometry(page, [[[270, 177.5, 60, 45]], [[550, 0, 50, 37.5]]]);
        },
    }, {
        id: "hide-and-restore-a-page-background",
        async run(page) {
            const title = "Presentation backgrounds";
            const body = "First page.\n\n<<<\n\nSecond page.  \n";
            const shared = `:page-background-image: ${asset}[fit=none,pdfwidth=60pt,position=center]\n`;
            const right = `:page-background-image-recto: ${asset}[fit=none,pdfwidth=20pt,position=top right]\n`;
            const original = source(basePageAttributes + shared + right, body, title);
            const hidden = source(basePageAttributes + shared + ":page-background-image-recto: none\n", body, title);
            const restored = source(basePageAttributes + shared, body, title);
            const hide = form => form.getByRole("checkbox", {name: "Hide right-hand page background", exact: true});

            await open(page, "hide-page-background", original, title);
            let form = await openArtwork(page);
            assert.equal(await hide(form).isChecked(), false);
            await hide(form).check();
            assert.equal(await form.getByText("Right-hand page background placement and size", {exact: true}).count(), 0);
            await hide(form).uncheck();
            await apply(form);
            assertSaved("choosing and then restoring the artwork preserves its original fields", original, await save(page));

            form = await openArtwork(page);
            await hide(form).check();
            await hide(form).press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel the artwork change with Escape", original, await save(page));
            form = await openArtwork(page);
            await hide(form).check();
            await apply(form);
            assertSaved("suppress just the chosen page background", hidden, await save(page));
            await geometry(page, [[], [[270, 177.5, 60, 45]]]);

            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the artwork suppression", original, await save(page));
            await geometry(page, [[[580, 385, 20, 15]], [[270, 177.5, 60, 45]]]);
            await open(page, "reopen-suppressed-background", hidden, title);
            form = await openArtwork(page);
            assert.equal(await hide(form).isChecked(), true);
            await hide(form).uncheck();
            await apply(form);
            assertSaved("restore inherited artwork on both page sides", restored, await save(page));
            await geometry(page, [[[270, 177.5, 60, 45]], [[270, 177.5, 60, 45]]]);
        },
    }, {
        id: "select-a-pdf-page-for-the-page-background",
        async run(page) {
            const title = "Workshop stationery";
            const inputFile = readFileSync(new URL("../fixtures/artwork-placement/cover-pages.pdf", import.meta.url));
            const art = `image:data:image/pdf;base64,${inputFile.toString("base64")}`;
            const attributes = ":pdf-theme: default\n:pdf-page-size: [580pt,360pt]\n";
            const body = "Keep the workshop instructions.  \n";
            const original = source(attributes, body, title);
            const selected = source(attributes + `:page-background-image: ${art}[page=2]\n`, body, title);
            const number = form => form.getByLabel("Page background PDF page", {exact: true});

            await open(page, "choose-pdf-page-background", original, title);
            let form = await openArtwork(page);
            await form.getByLabel("Upload page background", {exact: true}).setInputFiles({
                name: "Stationery.pdf", mimeType: "application/pdf", buffer: inputFile,
            });
            await form.getByText("Embedded background PDF", {exact: true}).waitFor();
            await number(form).fill("2");
            await apply(form);
            assertSaved("use page two of an existing PDF as stationery", selected, await save(page));
            const printed = extractPdfText(await publishedPdf(page));
            assert.match(printed, /FRONT LAYOUT TWO/);
            assert.match(printed, /Keep the workshop instructions\./);
            assert.doesNotMatch(printed, /FRONT LAYOUT ONE|BACK LAYOUT THREE/);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("remove the selected background via Undo", original, await save(page));

            await open(page, "reopen-pdf-page-background", selected, title);
            form = await openArtwork(page);
            assert.equal(await number(form).inputValue(), "2");
            await number(form).fill("1");
            await number(form).press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel a background page change after reopening", selected, await save(page));
        },
    }, {
        id: "embed-an-image-file-as-a-cover",
        async run(page) {
            const title = "Workshop cover image";
            const body = "Keep these instructions.  \n";
            const imported = ':front-cover-image: image:old.pdf[Cover art, keep="a,b", page=2, format=pdf]\n';
            const original = source(basePageAttributes + imported, body, title);
            const chosen = `:front-cover-image: ${asset}[Cover art, keep="a,b"]\n`;
            const expected = source(basePageAttributes + chosen, body, title);
            const showLayout = async () => {
                await chooseCommand(page, "document", "PDF publishing layout…");
                return page.getByRole("form", {name: "PDF publishing layout", exact: true});
            };
            const upload = async form => {
                const [filePicker] = await Promise.all([
                    page.waitForEvent("filechooser"),
                    form.getByRole("button", {name: "Choose front cover file…", exact: true}).click(),
                ]);
                await filePicker.setFiles({name: "cover.png", mimeType: "image/png", buffer: Buffer.from(testPng, "base64")});
                await form.getByText("Embedded cover image", {exact: true}).waitFor();
                await form.getByLabel("Front cover PDF page", {exact: true}).waitFor({state: "hidden"});
            };
            await open(page, "replace-pdf-cover-with-image", original, title);
            let form = await showLayout();
            await upload(form);
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel the cover replacement", original, await save(page));
            form = await showLayout();
            await upload(form);
            await apply(form);
            assertSaved("remove old PDF options and keep authored image options", expected, await save(page));
            const printed = await publishedPdf(page);
            assert.match(extractPdfText(printed), /Keep these instructions\./);
            if (process.env.PDF_GEOMETRY_PYTHON) assertArtworkGeometry(printed, [[[100 / 3, 0, 1600 / 3, 400]], []]);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the old PDF cover and page selection", original, await save(page));
            await open(page, "reopen-embedded-cover-image", expected, title);
            form = await showLayout();
            assert(await form.getByText("Embedded cover image", {exact: true}).isVisible());
            assert.equal(await form.getByLabel("Front cover PDF page", {exact: true}).count(), 0);
            await apply(form);
            assertSaved("reopen and preserve the embedded cover", expected, await save(page));
        },
    }, ...(process.env.PDF_TEST_LAYOUT_ART && process.env.PDF_GEOMETRY_PYTHON ? [{
        id: "choose-backgrounds-for-portrait-and-landscape-pages",
        async run(page) {
            const title = "Orientation-specific stationery";
            const shared = ":pdf-theme: default\n:pdf-page-size: [360pt,580pt]\n";
            const paths = process.env.PDF_TEST_LAYOUT_ART;
            const image = `:page-background-image: image:${paths}/Stationery portrait.svg[fit=none,pdfwidth=40pt,position=top left,keep=original]\n`;
            const body = "Portrait text.\n\n[page-layout=landscape]\n<<<\n\nLandscape text.\n\n[page-layout=portrait]\n<<<\n\nPortrait resumed.  \n";
            const original = source(shared + image, body, title);
            const selected = source(shared + image.replace(`image:${paths}/Stationery portrait.svg`, `image:{docdir}/${paths}/Stationery \\{page-layout}.svg`), body, title);
            const variants = async form => {
                await form.getByText("Portrait and landscape files for Page background", {exact: true}).click();
                return form.getByRole("button", {name: "Use both files for Page background", exact: true});
            };
            const choose = async (form, orientation) => {
                await form.getByRole("button", {name: `Choose ${orientation} file for Page background…`, exact: true}).click();
                const picker = form.getByRole("group", {name: "Project file chooser", exact: true});
                for (const folder of paths.split("/")) await picker.getByRole("button", {name: `Open ${folder}`, exact: true}).click();
                await picker.getByRole("button", {name: `Choose Stationery ${orientation}.svg`, exact: true}).click();
                await picker.waitFor({state: "hidden"});
            };

            await open(page, "choose-landscape-and-portrait-artwork", original, title);
            let form = await openArtwork(page);
            let useBoth = await variants(form);
            await choose(form, "portrait");
            assert(await useBoth.isDisabled());
            await choose(form, "landscape");
            await useBoth.click();
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel both layout artwork choices", original, await save(page));

            form = await openArtwork(page);
            useBoth = await variants(form);
            await choose(form, "portrait");
            await choose(form, "landscape");
            await useBoth.click();
            await apply(form);
            assertSaved("native orientation artwork keeps its placement and neighboring bytes", selected, await save(page));
            const pdf = await publishedPdf(page);
            const actual = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
from pypdf import PdfReader
import io, json, sys
colors = (b"0.8 0.13333 0.06667 scn", b"0.06667 0.53333 0.2 scn")
pages = PdfReader(io.BytesIO(sys.stdin.buffer.read())).pages
print(json.dumps([[list(page.mediabox), [color in page.get_contents().get_data() for color in colors]] for page in pages]))
`], {input: pdf, encoding: "utf8"}));
            assert.deepEqual(actual, [
                [[0, 0, 360, 580], [true, false]],
                [[0, 0, 580, 360], [false, true]],
                [[0, 0, 360, 580], [true, false]],
            ]);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the single-artwork layout", original, await save(page));
            await open(page, "reopen-layout-artwork", selected, title);
            form = await openArtwork(page);
            await variants(form);
            assert.equal(await form.getByLabel("Portrait file for Page background", {exact: true}).textContent(), `${paths}/Stationery portrait.svg`);
            assert.equal(await form.getByLabel("Landscape file for Page background", {exact: true}).textContent(), `${paths}/Stationery landscape.svg`);
            await apply(form);
            assertSaved("reopen and preserve the original pair", selected, await save(page));
        },
    }] : []), {
        id: "preserve-bare-artwork-path-when-adding-placement",
        async run(page) {
            const title = "Artwork from the document folder";
            const header = pageAttributes() + ":imagesdir: assets\n:title-logo-image: equipment-logo.png\n";
            const body = "== Inspection\n\nKeep the body text.\n";
            const original = source(header, body, title);
            await open(page, "document-relative-artwork", original, title);
            await geometry(page, [[[558, 326.7, 6, 4.5]], []]);
            const form = await openArtwork(page);
            await placement(form, "Title page logo");
            await choice(form, "Title page logo alignment").selectOption("right");
            await measure(form, "Title page logo PDF width", "72", "pt");
            await measure(form, "Title page logo top offset", "20", "vh");
            await apply(form);
            const result = header.replace("equipment-logo.png", "image:{docdir}/equipment-logo.png[align=right,pdfwidth=72pt,top=20vh]");
            assertSaved("keep resolving the document-relative asset when adding a macro", source(result, body, title), await save(page));
            await geometry(page, [[[492, 266, 72, 54]], []]);
        },
    }];
}

function pageAttributes() {
    return ":title-page:\n" + basePageAttributes;
}
