import assert from "node:assert/strict";
import {imageGeometry} from "./figure-to-inline-workflows.mjs";
import {extractPdfText} from "./pdf-text.mjs";

export function imageMoveWorkflows({open, preview, save, documentBytes, assertSaved, testPng, publishedPdf}) {
    async function checkPublication(page, count, text) {
        if (!publishedPdf) return;
        const pdf = await publishedPdf(page);
        const printed = extractPdfText(pdf);
        assert.match(printed, text);
        assert.doesNotMatch(printed, /Dial, detail|\[Dial\]/, "a missing picture printed as its description");
        if (process.env.PDF_GEOMETRY_PYTHON) {
            const {images} = imageGeometry(pdf, [8, 6]);
            assert.equal(images.length, count, "the PDF must draw the linked PNG once per retained image");
            for (const [, [left, top, right, bottom]] of images) {
                assert(right > left && bottom > top, "the printed picture must occupy space");
            }
        }
    }

    return [{
        id: "move-one-inline-image-to-a-figure",
        async run(page) {
            const heading = "Gauge assembly instructions";
            const image = 'image:gauge-move.png["Dial, detail",32,24,pdfwidth=40mm,scaledwidth=50%,fit=line,role=detail,title="Inspect dial",link=guide.html]';
            const body = `*Inspect* ${image} first, then ${image} _continue_.\n\nRetain this note.\n`;
            const original = documentBytes(heading, "", body, "crlf");
            const converted = body.replace(`then ${image} _continue_.`,
                `then _continue_.\n\n.Inspect dial\n${image.replace("image:", "image::").replace(',title="Inspect dial"', "")}`);
            const expected = documentBytes(heading, "", converted, "crlf");
            const frame = preview(page);
            const paragraph = frame.locator(".paragraph p").first();
            const inline = paragraph.getByRole("img", { name: "Dial, detail", exact: true });
            const form = page.getByRole("form", { name: "Edit inline element", exact: true });
            const edit = async () => {
                await inline.nth(1).hover();
                await frame.getByRole("button", { name: "Edit inline element", exact: true }).click();
                await form.waitFor();
            };
            await page.route("**/gauge-move.png", route => route.fulfill({ contentType: "image/png", body: Buffer.from(testPng, "base64") }));
            await open(page, "move-inline-image-to-figure", original, heading);
            await edit();
            const description = form.getByLabel("Description (optional)", { exact: true });
            await description.fill("A change to discard");
            await description.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancelled inline image properties", original, await save(page));

            await edit();
            await form.getByRole("button", { name: "Move to figure", exact: true }).click();
            await form.waitFor({state: "hidden"});
            const figure = frame.locator(".imageblock.detail");
            const rendered = figure.getByRole("img", { name: "Dial, detail", exact: true });
            await rendered.waitFor();
            await figure.locator(".title").getByText("Figure 1. Inspect dial", { exact: true }).waitFor();
            assert.equal(await inline.count(), 1, "the other identical image should stay inline");
            assert.equal(await paragraph.locator("strong").textContent(), "Inspect");
            assert.equal(await paragraph.locator("em").textContent(), "continue");
            assert.equal(await rendered.getAttribute("width"), "32");
            assert.equal(await rendered.getAttribute("height"), "24");
            assert.equal(await rendered.evaluate(img => img.closest("a")?.getAttribute("href")), "guide.html");
            assertSaved("move only the chosen image and retain its authored fields", expected, await save(page));
            await checkPublication(page, 2, /Figure 1\. Inspect dial[\s\S]*Retain this note\./);

            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the entire move", original, await save(page));
            await open(page, "reopen-moved-inline-image", expected, heading);
            await rendered.hover();
            await frame.getByRole("button", { name: "Edit image", exact: true }).click();
            const figureForm = page.getByRole("form", { name: "Edit image", exact: true });
            await figureForm.getByText("Size, alignment, and caption", { exact: true }).click();
            assert.equal(await figureForm.getByLabel("Caption", { exact: true }).inputValue(), "Inspect dial");
            assert.equal(await figureForm.getByLabel("PDF width", { exact: true }).inputValue(), "40");
            assert.equal(await figureForm.getByRole("combobox", { name: "PDF width unit", exact: true }).inputValue(), "mm");
            await figureForm.getByRole("button", { name: "Cancel", exact: true }).click();
            assertSaved("reopen the moved figure", expected, await save(page));
        },
    }, {
        id: "move-inline-image-out-of-a-heading",
        async run(page) {
            const heading = "Equipment notes";
            const image = 'image:gauge-move.png[Dial,32,24,pdfwidth=40mm,title="Dial position"]';
            const attributes = ":sectlinks:\n";
            const body = `See <<inspection>>.\n\n[[inspection]]\n== Inspect ${image} *the dial*\n\nContinue with the inspection.\n\n== Finish\n\nWrite the results.\n`;
            const revised = body.replace(`Inspect ${image} *the dial*\n\n`,
                'Inspect *the dial*\n\n.Dial position\nimage::gauge-move.png[Dial,32,24,pdfwidth=40mm]\n\n');
            const original = documentBytes(heading, attributes, body, "crlf");
            const expected = documentBytes(heading, attributes, revised, "crlf");
            await page.route("**/gauge-move.png", route => route.fulfill({ contentType: "image/png", body: Buffer.from(testPng, "base64") }));
            await open(page, "move-from-heading", original, heading);
            const canvas = preview(page);
            const sectionHeading = canvas.locator("h2#inspection");
            await moveSelectedImage(page, canvas, sectionHeading.getByRole("img", { name: "Dial", exact: true }));
            assert.equal(await sectionHeading.getByRole("img").count(), 0);
            await sectionHeading.locator("strong").getByText("the dial", { exact: true }).waitFor();
            assert.equal(await canvas.getByRole("link", { name: "Inspect the dial", exact: true }).first().getAttribute("href"), "#inspection");
            await canvas.locator(".sect1").filter({ has: sectionHeading }).locator(".imageblock").getByText("Figure 1. Dial position", { exact: true }).waitFor();
            assertSaved("move the heading image into the same section", expected, await save(page));
            await checkPublication(page, 1, /Inspect the dial[\s\S]*Figure 1\. Dial position[\s\S]*Continue with the inspection\./);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the entire heading image move", original, await save(page));
            await open(page, "reopen-heading-figure", expected, heading);
            await canvas.locator(".imageblock").getByText("Figure 1. Dial position", { exact: true }).waitFor();
            assertSaved("reopen the figure and section without source edits", expected, await save(page));
        },
    }, {
        id: "move-the-only-image-out-of-a-heading",
        async run(page) {
            const heading = "Equipment notes";
            const image = 'image:gauge-move.png[Dial,32,24,pdfwidth=40mm,title="Dial position"]';
            const body = `See <<inspection,check the dial>>.\n\n[[inspection]]\n== ${image}\n\nContinue with the inspection.\n\n== Finish\n\nWrite the results.\n`;
            const revised = body.replace(`== ${image}\n\n`,
                '== Inspect the &#42;dial&#42;\n\n.Dial position\nimage::gauge-move.png[Dial,32,24,pdfwidth=40mm]\n\n');
            const original = documentBytes(heading, "", body, "crlf");
            const expected = documentBytes(heading, "", revised, "crlf");
            await page.route("**/gauge-move.png", route => route.fulfill({ contentType: "image/png", body: Buffer.from(testPng, "base64") }));
            await open(page, "move-only-heading-image", original, heading);
            const canvas = preview(page);
            const sectionHeading = canvas.locator("h2#inspection");
            const imageInHeading = sectionHeading.getByRole("img", { name: "Dial", exact: true });
            const form = page.getByRole("form", { name: "Edit inline element", exact: true });
            const replacement = form.getByLabel("Replacement heading", { exact: true });
            const move = form.getByRole("button", { name: "Move to figure", exact: true });
            const openImage = async () => {
                await imageInHeading.hover();
                await canvas.getByRole("button", { name: "Edit inline element", exact: true }).click();
            };
            await openImage();
            assert.equal(await move.isDisabled(), true);
            await replacement.fill("Discard this heading");
            await replacement.press("Escape");
            assertSaved("cancel the replacement heading", original, await save(page));
            await openImage();
            await replacement.fill("Inspect the *dial*");
            await move.click();
            await form.waitFor({ state: "hidden" });
            assert.equal(await sectionHeading.textContent(), "Inspect the *dial*");
            assert.equal(await canvas.getByRole("link", { name: "check the dial", exact: true }).getAttribute("href"), "#inspection");
            await canvas.locator(".imageblock").getByText("Figure 1. Dial position", { exact: true }).waitFor();
            assertSaved("replace the heading with visible text and move the figure", expected, await save(page));
            await checkPublication(page, 1, /Inspect the \*dial\*[\s\S]*Figure 1\. Dial position[\s\S]*Continue with the inspection\./);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the entire replacement and move", original, await save(page));
            await open(page, "reopen-replaced-heading-and-figure", expected, heading);
            assert.equal(await sectionHeading.textContent(), "Inspect the *dial*");
            assertSaved("reopen the replacement heading and figure", expected, await save(page));
        },
    }, {
        id: "move-inline-image-out-of-a-table-cell",
        async run(page) {
            const heading = "Tool checklist";
            const image = 'image:gauge-move.png[Dial,32,24,pdfwidth=40mm,link=guide.html]';
            const body = `[cols="1,1",options="header"]\n|===\n|Item |Check\n\n|Keep ${image} here. |Move ${image} beside *this task*.\n|===\n\nRetain this note.\n`;
            const revised = body.replace(`Move ${image} beside *this task*.\n|===`,
                `Move beside *this task*.\n|===\n\n${image.replace("image:", "image::")}`);
            const original = documentBytes(heading, "", body, "crlf");
            const expected = documentBytes(heading, "", revised, "crlf");
            await page.route("**/gauge-move.png", route => route.fulfill({ contentType: "image/png", body: Buffer.from(testPng, "base64") }));
            await open(page, "move-from-table-cell", original, heading);
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock");
            const before = table.getByRole("cell").first();
            const selected = table.getByRole("cell").nth(1);
            await moveSelectedImage(page, canvas, selected.getByRole("img", { name: "Dial", exact: true }));
            await before.getByRole("img", { name: "Dial", exact: true }).waitFor();
            assert.equal(await selected.getByRole("img").count(), 0);
            assert.equal(await selected.locator("strong").textContent(), "this task");
            const moved = canvas.locator("table.tableblock + .imageblock").getByRole("img", { name: "Dial", exact: true });
            await moved.waitFor();
            assert.equal(await moved.evaluate(img => img.closest("a")?.getAttribute("href")), "guide.html");
            assertSaved("move only the targeted cell image to a figure after the table", expected, await save(page));
            await checkPublication(page, 2, /Move beside \*?this task\.?[\s\S]*Retain this note\./);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the entire cell image move", original, await save(page));
            await open(page, "reopen-table-figure", expected, heading);
            await moved.waitFor();
            assertSaved("reopen the table and figure exactly", expected, await save(page));
        },
    }, {
        id: "move-inline-image-out-of-a-compound-cell",
        async run(page) {
            const heading = "Equipment checks";
            const image = "image:gauge-move.png[Dial,32,24,pdfwidth=40mm]";
            const body = `\n[cols="a,1"]\n|===\n|Keep *this paragraph*.\n\nRead ${image} beside the handle.\n|Leave the next cell.\n|===\n\nRetain this note.\n`;
            const revised = body.replace(`Read ${image} beside the handle.\n|Leave the next cell.\n|===`,
                `Read beside the handle.\n|Leave the next cell.\n|===\n\n${image.replace("image:", "image::")}`);
            const original = documentBytes(heading, "", body, "crlf");
            const expected = documentBytes(heading, "", revised, "crlf");
            await page.route("**/gauge-move.png", route => route.fulfill({ contentType: "image/png", body: Buffer.from(testPng, "base64") }));
            await open(page, "move-from-compound-cell", original, heading);
            const canvas = preview(page);
            const table = canvas.locator("table.tableblock");
            const selected = table.getByRole("cell").first();
            await moveSelectedImage(page, canvas, selected.getByRole("img", { name: "Dial", exact: true }));
            assert.equal(await selected.locator("strong").textContent(), "this paragraph");
            await selected.getByText("Read beside the handle.", { exact: true }).waitFor();
            await table.getByRole("cell").nth(1).getByText("Leave the next cell.", { exact: true }).waitFor();
            await canvas.locator("table.tableblock + .imageblock").getByRole("img", { name: "Dial", exact: true }).waitFor();
            assertSaved("move the figure from only the chosen cell paragraph", expected, await save(page));
            await checkPublication(page, 1, /Read beside the handle\.[\s\S]*Retain this note\./);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the compound cell image move", original, await save(page));
        },
    }, {
        id: "move-inline-image-out-of-a-nested-table",
        async run(page) {
            const heading = "Equipment matrix";
            const image = "image:gauge-move.png[Dial,32,24,pdfwidth=40mm]";
            const body = `[cols="a,1"]\n|===\n|Outer description.\n\n[cols="1,1"]\n!===\n!Keep ${image} here. !Move ${image} beside *this task*.\n!===\n\n|Outer neighbor.\n|===\n\nRetain this note.\n`;
            const revised = body.replace(`Move ${image} beside`, "Move beside")
                .replace(`|===\n\nRetain`, `|===\n\n${image.replace("image:", "image::")}\n\nRetain`);
            const original = documentBytes(heading, "", body, "crlf");
            const expected = documentBytes(heading, "", revised, "crlf");
            await page.route("**/gauge-move.png", route => route.fulfill({ contentType: "image/png", body: Buffer.from(testPng, "base64") }));
            await open(page, "move-from-nested-table", original, heading);
            const canvas = preview(page);
            const outer = canvas.locator("table.tableblock").first();
            const inner = outer.locator("table.tableblock");
            const inline = inner.getByRole("img", { name: "Dial", exact: true });
            await moveSelectedImage(page, canvas, inline.nth(1));
            assert.equal(await inline.count(), 1);
            await inner.locator("strong").getByText("this task", { exact: true }).waitFor();
            await outer.getByText("Outer neighbor.", { exact: true }).waitFor();
            const figure = canvas.locator("table.tableblock + .imageblock").getByRole("img", { name: "Dial", exact: true });
            await figure.waitFor();
            assertSaved("move only the targeted nested-cell image", expected, await save(page));
            await checkPublication(page, 2, /Outer description\.[\s\S]*Move beside \*?this task\.[\s\S]*Retain this note\./);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the nested cell image move", original, await save(page));
            await open(page, "reopen-figure-from-nested-table", expected, heading);
            await figure.waitFor();
            assertSaved("reopen the nested table and figure exactly", expected, await save(page));
        },
    }];
}

async function moveSelectedImage(page, canvas, image) {
    await image.hover();
    await canvas.getByRole("button", { name: "Edit inline element", exact: true }).click();
    const form = page.getByRole("form", { name: "Edit inline element", exact: true });
    await form.getByRole("button", { name: "Move to figure", exact: true }).click();
    try {
        await form.waitFor({ state: "hidden" });
    } catch (error) {
        const message = (await form.getByRole("alert").allTextContents()).join("\n");
        if (message) {
            const selection = await image.evaluate(element => {
                const editor = element.closest("[data-edit-line][contenteditable=true]");
                const cell = element.closest("td, th");
                return {
                    source: element.closest("[data-edit-inline-macro]")?.getAttribute("data-edit-inline-source"),
                    line: editor?.getAttribute("data-edit-line"),
                    cellLine: editor?.getAttribute("data-edit-cell-text-line"),
                    isParagraph: editor?.getAttribute("data-edit-cell-paragraph"),
                    row: cell?.parentElement?.rowIndex,
                    cell: cell?.cellIndex,
                    tableLine: cell?.closest("table")?.getAttribute("data-source-line"),
                };
            });
            throw new Error(`${message}\n${JSON.stringify(selection)}`, { cause: error });
        }
        throw error;
    }
}
