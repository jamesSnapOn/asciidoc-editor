import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";

export function imageFramingWorkflows({open, save, assertSaved, documentBytes, preview, selectText, testPng, publishedPdf, pdfLinkReport}) {
    const workflows = [{
        id: "choose-a-local-file-for-an-inline-image",
        async run(page) {
            const title = "Illustrate one instruction";
            const body = "Check the indicator before proceeding.  \n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const original = bytes(body);
            const asset = `data:image/png;base64,${testPng}`;
            const expected = bytes(body.replace("indicator", `image:${asset}[indicator]`));
            const canvas = preview(page);
            const insert = page.getByRole("form", { name: "Insert inline element", exact: true });
            const edit = page.getByRole("form", { name: "Edit inline element", exact: true });
            const image = canvas.getByRole("img", { name: "indicator", exact: true });
            const begin = async () => {
                assert(await selectText(canvas.locator(".paragraph p"), "indicator", true));
                await chooseCommand(page, "insert", "Insert inline element…");
                await insert.getByLabel("Element type", { exact: true }).selectOption({ label: "Inline image" });
            };
            const choose = async () => {
                const [file] = await Promise.all([page.waitForEvent("filechooser"),
                    insert.getByRole("button", { name: "Choose image…", exact: true }).click()]);
                await file.setFiles({ name: "indicator.png", mimeType: "image/png", buffer: Buffer.from(testPng, "base64") });
                await insert.getByText("indicator.png", { exact: true }).waitFor();
            };
            await open(page, "choose-local-inline-image", original, title);
            await begin();
            await choose();
            await insert.getByRole("button", { name: "Choose image…", exact: true }).press("Escape");
            assertSaved("cancel a selected local image", original, await save(page));
            await begin();
            await choose();
            await insert.getByRole("button", { name: "Insert", exact: true }).click();
            await image.waitFor();
            assertSaved("the local image travels with the exact source", expected, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the entire image insertion", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            await open(page, "reopen-local-inline-image", expected, title);
            await canvas.locator('[data-edit-inline-macro][aria-label="Inline image"]').press("Alt+Enter");
            assert.equal(await edit.getByLabel("Image path or URL", { exact: true }).inputValue(), "");
            await edit.getByText("Embedded image", { exact: true }).waitFor();
            await edit.getByRole("button", { name: "Apply inline changes", exact: true }).click();
            assertSaved("opening and applying the embedded image is an exact no-op", expected, await save(page));
            if (publishedPdf && process.env.PDF_GEOMETRY_PYTHON) {
                assert.equal(pdfFigureLayout(await publishedPdf(page)).length, 1);
            }
        },
    }, {
        id: "delete-one-inline-image-without-deleting-its-neighbors",
        async run(page) {
            const title = "Retire an inline indicator";
            const icon = `image:data:image/png;base64,${testPng}[Indicator,18,18]`;
            const paragraph = `First ${icon} check. Second ${icon} check.  \n\n`;
            const heading = `[#checks]\n== Additional ${icon} checks\n\n`;
            const table = `|===\n| Result | Note\n\n| Reviewed ${icon} today. | Retain this cell.\n|===\n`;
            const bytes = text => documentBytes(title, "", text, "crlf");
            const original = bytes(paragraph + heading + table);
            const paragraphEdit = paragraph.replace(`Second ${icon} check`, "Second check");
            const headingEdit = heading.replace(`Additional ${icon} checks`, "Additional checks");
            const tableEdit = table.replace(`Reviewed ${icon} today`, "Reviewed today");
            const canvas = preview(page);
            const form = page.getByRole("form", { name: "Edit inline element", exact: true });
            const token = (host) => host.locator('[data-edit-inline-macro]').last();
            const remove = async (target) => {
                await target.press("Alt+Enter");
                await form.getByRole("button", { name: "Delete inline image", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            await open(page, "remove-one-of-two-identical-inline-images", original, title);
            const paragraphToken = token(canvas.locator(".paragraph").first());
            await paragraphToken.press("Alt+Enter");
            await form.getByLabel("Description (optional)", { exact: true }).press("Escape");
            assertSaved("cancel the image form", original, await save(page));
            await remove(paragraphToken);
            assertSaved("remove only the selected paragraph image", bytes(paragraphEdit + heading + table), await save(page));
            await remove(token(canvas.locator("h2#checks")));
            assertSaved("remove a heading image and retain its ID", bytes(paragraphEdit + headingEdit + table), await save(page));
            await remove(token(canvas.locator("td.tableblock").filter({ hasText: "Reviewed" })));
            const expected = bytes(paragraphEdit + headingEdit + tableEdit);
            assertSaved("remove only the image in the selected cell", expected, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("one Undo restores only the last image", bytes(paragraphEdit + headingEdit + table), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            await open(page, "reopen-removed-inline-images", expected, title);
            assert.equal(await canvas.getByRole("img", { name: "Indicator", exact: true }).count(), 1);
            if (publishedPdf && process.env.PDF_GEOMETRY_PYTHON) {
                assert.equal(pdfFigureLayout(await publishedPdf(page)).length, 1);
            }
        },
    }, ...[false, true].map(redirect => ({
        id: redirect ? "delete-a-cell-figure-and-retarget-incoming-links" : "delete-a-captioned-block-image-in-a-table-cell",
        async run(page) {
            const title = "Inspection sheet";
            const reference = redirect ? "See <<gauge,*the diagram*>>.  \n\n" : "";
            const before = 'Before table.  \n\n[cols="3a,1",options=noheader]\n|===\n| Inner introduction.\n\n';
            const figure = (redirect ? "[[gauge]]\n" : "") + `.Gauge position\nimage::data:image/png;base64,${testPng}[Gauge,80,60]\n\n`;
            const after = "Inner conclusion.  \n\n| Keep outer neighbor.\n|===\n\nAfter table."
                + (redirect ? "\n\n<<<\n\n[[inspection]]\n== Inspection\n\nInspect the gauge." : "");
            const original = documentBytes(title, "", reference + before + figure + after, "crlf");
            const removed = documentBytes(title, "", reference.replace("<<gauge,", "<<inspection,") + before + after, "crlf");
            const canvas = preview(page);
            const cells = canvas.locator("td.tableblock");
            const cell = cells.first();
            const image = cell.locator(".imageblock").getByRole("img", {name: "Gauge", exact: true});
            const caption = cell.locator(".imageblock > .title").filter({hasText: "Gauge position"});
            const checkTable = async present => {
                await canvas.getByText("After table.", {exact: true}).waitFor();
                await cell.getByText("Inner introduction.", {exact: true}).waitFor();
                await cell.getByText("Inner conclusion.", {exact: true}).waitFor();
                await cells.nth(1).getByText("Keep outer neighbor.", {exact: true}).waitFor();
                assert.equal(await cells.count(), 2);
                if (present) {
                    await image.waitFor();
                    await caption.waitFor();
                } else {
                    assert.equal(await canvas.locator(".imageblock").count(), 0);
                    assert.doesNotMatch(await cell.innerText(), /Gauge position/);
                }
                if (redirect) {
                    const link = canvas.getByRole("link", {name: "the diagram", exact: true});
                    await link.locator("strong").waitFor();
                    assert.equal(await link.getAttribute("href"), present ? "#gauge" : "#inspection");
                    assert.equal(await cell.locator("#gauge").count(), Number(present));
                    await canvas.locator("h2#inspection").waitFor();
                }
            };
            const remove = async () => {
                await image.click();
                await page.getByRole("button", {name: "Remove", exact: true}).click();
            };
            const fixture = redirect ? "redirect-cell-figure" : "remove-cell-figure";
            await open(page, fixture, original, title);
            await checkTable(true);
            await remove();
            if (redirect) {
                const panel = page.getByRole("form", {name: "Delete image", exact: true});
                const destination = panel.getByLabel("New link destination", {exact: true});
                const confirm = panel.getByRole("button", {name: "Delete image and move links", exact: true});
                await panel.waitFor();
                assert(await confirm.isDisabled());
                await destination.selectOption({label: "Inspection"});
                await destination.press("Escape");
                await panel.waitFor({state: "hidden"});
                await checkTable(true);
                assertSaved("cancel movement of the reference and removal of the cell figure", original, await save(page));
                await remove();
                await destination.selectOption({label: "Inspection"});
                await confirm.click();
                await panel.waitFor({state: "hidden"});
            }
            await image.waitFor({state: "detached"});
            await checkTable(false);
            assertSaved("remove the figure and caption without changing the table or line endings", removed, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            await checkTable(true);
            assertSaved("one Undo restores the image and caption in their cell", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await image.waitFor({state: "detached"});
            await checkTable(false);
            const saved = await save(page);
            assertSaved("redo the removal and preserve the missing final newline", removed, saved);
            await open(page, "reopen-" + fixture, saved, title);
            await checkTable(false);
            assertSaved("reopen the edited table with both neighboring cells intact", removed, await save(page));
            if (redirect && publishedPdf) {
                const {links} = pdfLinkReport(await publishedPdf(page));
                assert.deepEqual(links, [[0, "inspection", 1]]);
            }
        },
    })), {
        id: "align-a-pdf-figure-to-the-physical-page",
        async run(page) {
            const heading = "Gauge locations";
            const asset = `image::data:image/png;base64,${testPng}`;
            const body = `[#gauge]\n${asset}[Gauge,96,72,pdfwidth=80pt, options = 'nofollow,noopener']\n\n[#reference.frame%align-to-page%custom]\n${asset}[Reference,96,72,align=left,pdfwidth=80pt]\n\nCheck the equipment.\n`;
            const theme = publishedPdf && process.env.PDF_TABLE_TEMPLATE
                ? ":pdf-theme: treadreader-theme.yml\n:pdf-themesdir: ../_themes\n" : "";
            const bytes = text => documentBytes(heading, theme, text, "crlf");
            const original = bytes(body);
            const revised = bytes(body.replace("'nofollow,noopener'", "'nofollow,noopener,align-to-page'"));
            const noShorthand = bytes(body.replace("%align-to-page%", "%"));
            const canvas = preview(page);
            const gauge = canvas.getByRole("img", {name: "Gauge", exact: true});
            const reference = canvas.getByRole("img", {name: "Reference", exact: true});
            const form = page.getByRole("form", {name: "Edit image", exact: true});
            const setting = form.getByLabel("Align PDF image to page edges", {exact: true});
            const start = async (target) => {
                await target.hover();
                await canvas.getByRole("button", {name: "Edit image", exact: true}).click();
                await form.getByText("Size, alignment, and caption", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply image changes", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const positions = async () => {
                if (!publishedPdf || !process.env.PDF_GEOMETRY_PYTHON) return null;
                const images = pdfFigureLayout(await publishedPdf(page));
                assert.equal(images.length, 2);
                return images.map(image => image.x);
            };
            const imageFrame = () => gauge.evaluate(img => {
                const {x, width, height} = img.getBoundingClientRect();
                return {x, width, height};
            });
            await open(page, "align-to-paper", original, heading);
            const initialCanvas = await imageFrame();
            const initialPrint = await positions();
            if (initialPrint) {
                assert(initialPrint[0] > 20, "the ordinary image begins inside the print margin");
                assert(Math.abs(initialPrint[1]) < 0.1, "the imported shorthand reaches the page edge");
            }
            await start(gauge);
            assert.equal(await setting.isChecked(), false);
            await setting.check();
            await setting.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel a print-only alignment change", original, await save(page));
            await start(gauge);
            await setting.check();
            await apply();
            assertSaved("preserve both authored link options and add native page alignment", revised, await save(page));
            assert.deepEqual(await imageFrame(), initialCanvas);
            const aligned = await positions();
            if (aligned) assert(aligned.every(x => Math.abs(x) < 0.1));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the page alignment and keep the original spelling", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-aligned-to-paper", revised, heading);
            await start(gauge);
            assert.equal(await setting.isChecked(), true);
            await setting.uncheck();
            await apply();
            assertSaved("reset the figure to the normal content area", original, await save(page));
            await start(reference);
            assert.equal(await setting.isChecked(), true);
            await setting.uncheck();
            await apply();
            assertSaved("remove only the page option in existing shorthand", noShorthand, await save(page));
            const reset = await positions();
            if (reset) assert(reset.every(x => x > 20));

            const inherited = ":print-options: align-to-page,noopener\n:other-option: nofollow\n";
            const inheritedBody = body.replace("'nofollow,noopener'", '"{print-options},{other-option}"');
            const inheritedBytes = text => documentBytes(heading, theme + inherited, text, "crlf");
            await open(page, "inherit-alignment-to-paper", inheritedBytes(inheritedBody), heading);
            const inheritedPrint = await positions();
            if (inheritedPrint) assert(inheritedPrint.every(x => Math.abs(x) < 0.1));
            await start(gauge);
            assert.equal(await setting.isChecked(), true);
            await apply();
            assertSaved("applying without a change retains both references", inheritedBytes(inheritedBody), await save(page));
            await start(gauge);
            await setting.uncheck();
            await apply();
            assertSaved("override only the inherited setting and keep the remaining options", inheritedBytes(
                inheritedBody.replace("{print-options}", "noopener")), await save(page));
            const override = await positions();
            if (override) assert(override[0] > 20 && Math.abs(override[1]) < 0.1);
        },
    }, {
        id: "format-block-image-frame-and-wrap",
        async run(page) {
            const heading = "Gauge installation";
            const body = "[#gauge.equipment]\nimage::gauge-frame.png[Gauge,96,72,opts=nofollow]\n\nInspection starts beside the gauge. Record the displayed setting.\n";
            const document = (source) => documentBytes(heading, "", source, "crlf");
            const original = document(body);
            const frame = preview(page);
            const image = frame.getByRole("img", { name: "Gauge", exact: true });
            const figure = frame.locator("#gauge.equipment.imageblock");
            const note = frame.getByText(/^Inspection starts beside the gauge/);
            const form = page.getByRole("form", { name: "Edit image", exact: true });
            const frameChoice = form.getByLabel("Thumbnail frame in HTML", { exact: true });
            const wrapChoice = form.getByLabel("Text wrapping in HTML", { exact: true });
            const edit = async () => {
                await image.hover();
                await frame.getByRole("button", { name: "Edit image", exact: true }).click();
                await form.getByText("Size, alignment, and caption", { exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply image changes", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            await page.route("**/gauge-frame.png", (route) => route.fulfill({ contentType: "image/png", body: Buffer.from(testPng, "base64") }));
            await open(page, "block-gauge-frame", original, heading);
            await figure.waitFor();
            const originalSize = await dimensions(image);
            const originalImage = await image.evaluate((img) => img.getBoundingClientRect().toJSON());
            assert((await leadingTextBounds(note)).top > originalImage.bottom);
            assert.equal(await border(figure), 0);

            await edit();
            assert.equal(await frameChoice.isChecked(), false);
            await frameChoice.check();
            await wrapChoice.selectOption("right");
            await apply();
            await frame.locator("#gauge.equipment.thumb.right").waitFor();
            assert(await border(figure) >= 4, "the rendered figure must have a thumbnail border");
            assert.deepEqual(await dimensions(image), originalSize, "framing leaves image dimensions intact");
            const text = await leadingTextBounds(note);
            const relativeImage = await image.evaluate((img) => img.getBoundingClientRect().toJSON());
            assert(relativeImage.x > originalImage.x + 100, "the image must move to the right");
            assert(text.right < relativeImage.left && text.top < relativeImage.bottom,
                "the following paragraph must wrap beside the image");
            const floated = body.replace("opts=nofollow]", "opts=nofollow,float=right]");
            const framed = document(floated.replace(".equipment]", ".equipment.thumb]"));
            const saved = await save(page);
            assertSaved("authored-block-frame-and-wrap", framed, saved);

            await open(page, "block-gauge-frame-reopened", saved, heading);
            await edit();
            assert.equal(await frameChoice.isChecked(), true);
            assert.equal(await wrapChoice.inputValue(), "right");
            await frameChoice.uncheck();
            await apply();
            assert.equal(await border(figure), 0);
            assertSaved("remove-block-frame-retains-wrap-and-other-role", document(floated), await save(page));
            await edit();
            await wrapChoice.selectOption("");
            await apply();
            assertSaved("reset-float-retains-the-original-image", original, await save(page));
        },
    }, {
        id: "format-inline-image-frame",
        async run(page) {
            const heading = "Inline gauge conventions";
            const body = 'Read image:inline-frame.png[Gauge,40,20,role="quiet  th related",title=Check] before continuing.\n\nKeep this paragraph.\n';
            const document = (source) => documentBytes(heading, "", source, "crlf");
            const frame = preview(page);
            const image = frame.getByRole("img", { name: "Gauge", exact: true });
            const wrapper = frame.locator(".image.quiet.related");
            const form = page.getByRole("form", { name: "Edit inline element", exact: true });
            const frameChoice = form.getByLabel("Thumbnail frame in HTML", { exact: true });
            const edit = async () => {
                await image.hover();
                await frame.getByRole("button", { name: "Edit inline element", exact: true }).click();
                await form.getByText("Image layout", { exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply inline changes", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            await page.route("**/inline-frame.png", (route) => route.fulfill({ contentType: "image/png", body: Buffer.from(testPng, "base64") }));
            await open(page, "inline-gauge-frame", document(body), heading);
            assert(await border(wrapper) >= 4);
            const originalSize = await dimensions(image);
            await edit();
            assert.equal(await frameChoice.isChecked(), true);
            await frameChoice.uncheck();
            await apply();
            assert.equal(await border(wrapper), 0);
            const unframedBody = body.replace(" th", "");
            const saved = await save(page);
            assertSaved("remove-inline-frame-alias-keeps-other-roles", document(unframedBody), saved);

            await open(page, "inline-gauge-frame-reopened", saved, heading);
            await edit();
            assert.equal(await frameChoice.isChecked(), false);
            await frameChoice.check();
            await apply();
            await frame.locator(".image.quiet.related.thumb").waitFor();
            assert(await border(wrapper) >= 4);
            assert.deepEqual(await dimensions(image), originalSize);
            assertSaved("authored-inline-frame-retains-other-properties", document(unframedBody.replace('related"', 'related thumb"')), await save(page));
        },
    }, {
        id: "override-a-shared-inline-image-frame",
        async run(page) {
            const heading = "Inline image styles";
            const asset = `data:image/png;base64,${testPng}`;
            const attrs = ":frame-role: th inspection\n";
            const body = `Check image:${asset}[Gauge,40,20,role="quiet {frame-role} related"] for pressure.\n\n:frame-role: audit\n\nKeep image:${asset}[Meter,40,20,role="quiet {frame-role} related"] as a reference.\n`;
            const bytes = text => documentBytes(heading, attrs, text, "crlf");
            const original = bytes(body);
            const revised = bytes(body.replace("{frame-role}", "inspection"));
            const canvas = preview(page);
            const form = page.getByRole("form", {name: "Edit inline element", exact: true});
            const frame = form.getByLabel("Thumbnail frame in HTML", {exact: true});
            const copy = form.getByLabel("Use current styles on this image", {exact: true});
            const wrapper = canvas.locator(".image.quiet.inspection.related");
            const edit = async name => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await canvas.getByRole("img", {name, exact: true}).hover();
                await canvas.getByRole("button", {name: "Edit inline element", exact: true}).click();
                await form.getByText("Image layout", {exact: true}).click();
            };
            const close = async () => {
                await page.keyboard.press("Escape");
                await form.waitFor({state: "hidden"});
            };
            await open(page, "shared-inline-frames", original, heading);
            assert(await border(wrapper) >= 4);
            await edit("Meter");
            assert.equal(await frame.isChecked(), false, "later definition has no frame");
            await close();
            await edit("Gauge");
            assert.equal(await frame.isChecked(), true);
            await frame.uncheck();
            await copy.check();
            await close();
            assertSaved("cancel the shared frame change", original, await save(page));
            await edit("Gauge");
            await frame.uncheck();
            await copy.check();
            await form.getByRole("button", {name: "Apply inline changes", exact: true}).click();
            await form.waitFor({state: "hidden"});
            assert.equal(await border(wrapper), 0);
            await canvas.locator(".image.quiet.audit.related").waitFor();
            assertSaved("remove one inherited frame while keeping its companion style", revised, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("restore the inline reference", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo preserves other image references", revised, await save(page));
            await open(page, "shared-inline-frames-reopened", revised, heading);
            await edit("Gauge");
            assert.equal(await frame.isChecked(), false);
            assert.equal(await copy.isVisible(), false);
            await close();
        },
    }, {
        id: "override-one-of-two-identical-inherited-inline-images",
        async run(page) {
            const title = "Repeated indicators";
            const image = `image:data:image/png;base64,${testPng}[Dial,{width},role={frame}]`;
            const attrs = ":width: 32\n:frame: thumb\n";
            const bytes = second => documentBytes(title, attrs, `First ${image} then ${second}.  \n`, "crlf");
            const original = bytes(image);
            const revised = bytes(image.replace("{width}", "48").replace(",role={frame}", ""));
            const canvas = preview(page);
            const pictures = canvas.getByRole("img", {name: "Dial", exact: true});
            const form = page.getByRole("form", {name: "Edit inline element", exact: true});
            const frame = form.getByLabel("Thumbnail frame in HTML", {exact: true});
            const width = form.getByLabel("Width (px)", {exact: true});
            const edit = async index => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await pictures.nth(index).hover();
                await canvas.getByRole("button", {name: "Edit inline element", exact: true}).click();
                await form.getByText("Image layout", {exact: true}).click();
            };
            const close = async () => {
                await page.keyboard.press("Escape");
                await form.waitFor({state: "hidden"});
            };
            await open(page, "repeated-inherited-images", original, title);
            await edit(1);
            assert.equal(await frame.isChecked(), true);
            assert.equal(await width.inputValue(), "32");
            await frame.uncheck();
            await width.fill("48");
            await close();
            assertSaved("cancel changes to the second of two identical images", original, await save(page));
            await edit(1);
            await frame.uncheck();
            await width.fill("48");
            await form.getByRole("button", {name: "Apply inline changes", exact: true}).click();
            await form.waitFor({state: "hidden"});
            assertSaved("override only the second image's inherited width and frame", revised, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("restore both duplicate image macros exactly", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo changes to the second image", revised, await save(page));
            await open(page, "reopened-repeated-images", revised, title);
            await edit(0);
            assert.equal(await frame.isChecked(), true);
            assert.equal(await width.inputValue(), "32");
            await close();
            await edit(1);
            assert.equal(await frame.isChecked(), false);
            assert.equal(await width.inputValue(), "48");
            await close();
        },
    }, {
        id: "override-interpolated-figure-alignment-and-wrap",
        async run(page) {
            const heading = "Assembled image placement";
            const attrs = ":first: ri\n:last: ght\n:tail: ft\n";
            const asset = `image::data:image/png;base64,${testPng}`;
            const body = `${asset}[Gauge,80,40,align="{first}{LAST}"]\n\n${asset}[Meter,80,40,float=le{tail}]\n\nRecord the pressure shown.\n`;
            const bytes = text => documentBytes(heading, attrs, text, "crlf");
            const original = bytes(body);
            const centered = body.replace("{first}{LAST}", "center");
            const revised = bytes(centered.replace("le{tail}", "right"));
            const canvas = preview(page);
            const form = page.getByRole("form", {name: "Edit image", exact: true});
            const align = form.getByLabel("Alignment", {exact: true});
            const wrap = form.getByLabel("Text wrapping in HTML", {exact: true});
            const edit = async name => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await canvas.getByRole("img", {name, exact: true}).hover();
                await canvas.getByRole("button", {name: "Edit image", exact: true}).click();
                await form.getByText("Size, alignment, and caption", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply image changes", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            await open(page, "assembled-placement", original, heading);
            await edit("Gauge");
            assert.equal(await align.inputValue(), "inherited");
            await align.selectOption("center");
            await apply();
            await canvas.locator(".imageblock.text-center").waitFor();
            assertSaved("replace only the selected alignment", bytes(centered), await save(page));
            await edit("Meter");
            assert.equal(await wrap.inputValue(), "inherited");
            await wrap.selectOption("right");
            await apply();
            await canvas.locator(".imageblock.right").waitFor();
            assertSaved("replace the interpolated wrapping", revised, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("restore the exact wrapping expression", bytes(centered), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo the wrap alone", revised, await save(page));
            await open(page, "assembled-placement-reopened", revised, heading);
            await edit("Meter");
            assert.equal(await wrap.inputValue(), "right");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
        },
    }, {
        id: "override-inherited-figure-placement",
        async run(page) {
            const heading = "Inherited drawing placement";
            const attrs = ":location: right\n:wrap-side: right\n:local-alignment: text-right\n:frame-role: th\n:inspection-role: inspection\n:mixed-role: text-right retained\n";
            const art = `image::data:image/png;base64,${testPng}`;
            const body = [
                `${art}[Alignment sample,96,72,align = "{location}",role="audit {inspection-role}",pdfwidth=80pt]`,
                "",
                "Record the first drawing's placement.",
                "",
                `${art}[Wrapping sample,96,72,float={wrap-side},opts=nofollow]`,
                "",
                "Follow the drawing while reviewing the pressure readings.",
                "",
                ":location: left",
                "",
                `${art}[Later sample,96,72,align={location}]`,
                "",
                `${art}[Role sample,96,72,role="audit {local-alignment} {frame-role} {inspection-role}"]`,
                "",
                `${art}[Mixed sample,96,72,role="audit {mixed-role}"]`,
                "",
            ].join("\n");
            const document = (text) => documentBytes(heading, attrs, text, "crlf");
            const frame = preview(page);
            const image = (name) => frame.getByRole("img", { name, exact: true });
            const figure = (name) => image(name).locator("xpath=ancestor::div[contains(concat(' ', normalize-space(@class), ' '), ' imageblock ')][1]");
            const placed = (name, role) => figure(name).locator(`xpath=self::*[contains(concat(' ', normalize-space(@class), ' '), ' ${role} ')]`);
            const form = page.getByRole("form", { name: "Edit image", exact: true });
            const alignment = form.getByLabel("Alignment", { exact: true });
            const wrapChoice = form.getByLabel("Text wrapping in HTML", { exact: true });
            const frameChoice = form.getByLabel("Thumbnail frame in HTML", { exact: true });
            const edit = async (name) => {
                await image(name).hover();
                await frame.getByRole("button", { name: "Edit image", exact: true }).click();
                await form.getByText("Size, alignment, and caption", { exact: true }).click();
            };
            const apply = () => form.getByRole("button", { name: "Apply image changes", exact: true }).click();
            const close = async () => {
                await page.keyboard.press("Escape");
                await form.waitFor({state: "hidden"});
            };
            // The text range is relative to the canvas. Compare it to the image
            // in that same frame, independent of the workspace gutters.
            const bounds = name => image(name).evaluate(img => img.getBoundingClientRect().toJSON());
            const x = async name => (await bounds(name)).x;
            const inherited = async (field, label) => {
                assert.equal(await field.inputValue(), "inherited");
                assert.equal(await field.locator("option:checked").textContent(), `${label} (document attribute)`);
            };
            const pdfX = async () => JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
import pdfplumber
with pdfplumber.open(io.BytesIO(sys.stdin.buffer.read())) as pdf:
    print(json.dumps([image["x0"] for page in pdf.pages for image in sorted(page.images, key=lambda it: it["top"])]))
`], {input: await publishedPdf(page), encoding: "utf8"}));

            const original = document(body);
            await open(page, "inherited-drawing-placement", original, heading);
            const initialX = await x("Alignment sample");
            assert(initialX > await x("Later sample") + 100, "each image follows the attribute value at its own position");
            const initialWrapX = await x("Wrapping sample");
            const note = frame.getByText(/^Follow the drawing while reviewing/);
            assert((await leadingTextBounds(note)).right < initialWrapX, "the inherited float wraps browser text");
            const initialRoleX = await x("Role sample");
            assert(await border(figure("Role sample")) >= 4, "the inherited role supplies a thumbnail frame");
            const initialPdf = publishedPdf ? await pdfX() : null;
            if (initialPdf) assert.equal(initialPdf.length, 5);

            await edit("Alignment sample");
            await inherited(alignment, "Right");
            await alignment.selectOption("center");
            await close();
            assertSaved("Escape preserves the inherited figure values", original, await save(page));
            await edit("Alignment sample");
            await inherited(alignment, "Right");
            await apply();
            await form.waitFor({state: "hidden"});
            assertSaved("applying unchanged inherited image properties preserves all bytes", original, await save(page));
            await edit("Later sample");
            await inherited(alignment, "Left");
            await close();

            await edit("Alignment sample");
            await alignment.selectOption("right");
            await apply();
            await form.waitFor({state: "hidden"});
            const frozen = document(body.replace('align = "{location}"', 'align = "right"'));
            assertSaved("explicitly keep a resolved direction without freezing other properties", frozen, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("Undo restores the exact authored reference", original, await save(page));

            await edit("Alignment sample");
            await alignment.selectOption("left");
            await apply();
            await form.waitFor({state: "hidden"});
            await placed("Alignment sample", "text-left").waitFor();
            assert(await x("Alignment sample") < initialX - 100, "explicit alignment moves the browser image");
            const alignedBody = body.replace('align = "{location}"', 'align = "left"');
            const aligned = document(alignedBody);
            const saved = await save(page);
            assertSaved("alignment override changes only the chosen value", aligned, saved);

            await open(page, "placement-override-reopened", saved, heading);
            await edit("Alignment sample");
            assert.equal(await alignment.inputValue(), "left");
            await close();
            await edit("Wrapping sample");
            await inherited(wrapChoice, "Image on right");
            await wrapChoice.selectOption("left");
            await apply();
            await form.waitFor({state: "hidden"});
            await placed("Wrapping sample", "left").waitFor();
            const wrappedBox = await bounds("Wrapping sample");
            const wrappedText = await leadingTextBounds(note);
            assert(wrappedBox.x < initialWrapX - 100 && wrappedText.left > wrappedBox.x + wrappedBox.width,
                "the explicit float moves the figure and wraps on the other side");
            const wrapped = alignedBody.replace("float={wrap-side}", "float=left");
            assertSaved("float override preserves the existing option", document(wrapped), await save(page));
            if (initialPdf) {
                const currentPdf = await pdfX();
                assert.equal(currentPdf.length, 5);
                assert(initialPdf[0] > currentPdf[0] + 100, "explicit named alignment moves the printed figure");
                assert(initialPdf[1] > currentPdf[1] + 100, "explicit named float moves the printed figure");
            }

            await edit("Role sample");
            await inherited(alignment, "Right");
            assert(await frameChoice.isChecked());
            await alignment.selectOption("center");
            await apply();
            await form.waitFor({state: "hidden"});
            await placed("Role sample", "text-center").waitFor();
            assert.equal(await figure("Role sample").evaluate((element) => getComputedStyle(element).textAlign), "center");
            const centered = wrapped.replace(' {local-alignment}', '').replace(' {inspection-role}"]', ' {inspection-role}",align=center]');
            assertSaved("alignment role replacement keeps other role references", document(centered), await save(page));
            assert(await border(figure("Role sample")) >= 4);
            await edit("Role sample");
            await frameChoice.uncheck();
            await apply();
            await form.waitFor({state: "hidden"});
            await placed("Role sample", "th").waitFor({state: "hidden"});
            assert.equal(await border(figure("Role sample")), 0);
            assert(await x("Role sample") > initialRoleX + 100, "center alignment positions the image after removing the shrink-wrapped thumbnail frame");
            const unframed = document(centered.replace(" {frame-role}", ""));
            assertSaved("frame override leaves the other role reference", unframed, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            await placed("Role sample", "th").waitFor();
            assertSaved("Undo restores the inherited thumbnail role", document(centered), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            await placed("Role sample", "th").waitFor({state: "hidden"});
            assertSaved("Redo removes only the inherited thumbnail role", unframed, await save(page));
            if (initialPdf) assert((await pdfX())[3] > initialPdf[3] + 100, "explicit alignment of the former role supplies print placement");

            await edit("Mixed sample");
            await inherited(alignment, "Right");
            await alignment.selectOption("center");
            await apply();
            await form.getByText(/document attribute also supplies other roles/i).waitFor();
            await close();
            assertSaved("mixed alias keeps both positions and unrelated roles on cancel", unframed, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "override-inherited-inline-image-size",
        async run(page) {
            const heading = "Inline image inheritance";
            const attrs = ":canvas-width: 24\n:printed-width: 18pt\n";
            const body = `*Check* image:data:image/png;base64,${testPng}[Gauge, width="{canvas-width}", pdfwidth= "{printed-width}",role=quality] _before_ using the dial.  \n\n:canvas-width: 50\n:printed-width: 42pt\n\nKeep this note.\n`;
            const document = (text) => documentBytes(heading, attrs, text, "crlf");
            const original = document(body);
            const frame = preview(page);
            const image = frame.getByRole("img", {name: "Gauge", exact: true});
            const form = page.getByRole("form", {name: "Edit inline element", exact: true});
            const width = form.getByLabel("Width (px)", {exact: true});
            const printWidth = form.getByLabel("PDF width", {exact: true});
            const edit = async () => {
                await image.hover();
                await frame.getByRole("button", {name: "Edit inline element", exact: true}).click();
                await form.getByText("Image layout", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply inline changes", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const close = async () => {
                await page.keyboard.press("Escape");
                await form.waitFor({state: "hidden"});
            };
            const pdfWidth = async () => Number(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["tests/pdf_image_width.py"], {
                input: await publishedPdf(page), encoding: "utf8",
            }));

            await open(page, "inherited-inline-size", original, heading);
            assert.equal((await image.boundingBox()).width, 24);
            if (publishedPdf) assert.equal(await pdfWidth(), 18);
            await edit();
            assert.equal(await width.inputValue(), "24");
            assert.equal(await printWidth.inputValue(), "18pt");
            assert.equal(await form.getByText("From a document attribute", {exact: true}).count(), 2);
            await width.fill("36");
            await close();
            assertSaved("inline image Cancel leaves both references intact", original, await save(page));
            await edit();
            await apply();
            assertSaved("applying inherited inline size without a change", original, await save(page));
            await edit();
            await printWidth.fill("32pt");
            await apply();
            const printOverride = body.replace('"{printed-width}"', '"32pt"');
            assertSaved("only the chosen inline print width expression changes", document(printOverride), await save(page));
            assert.equal((await image.boundingBox()).width, 24);
            if (publishedPdf) assert.equal(await pdfWidth(), 32);
            await edit();
            assert.equal(await width.inputValue(), "24");
            assert.equal(await printWidth.inputValue(), "32pt");
            assert.equal(await form.getByText("From a document attribute", {exact: true}).count(), 1);
            await width.fill("36");
            await apply();
            await frame.locator('img[alt="Gauge"][width="36"]').waitFor();
            assert.equal((await image.boundingBox()).width, 36);
            assert.equal(await frame.locator("p > strong").filter({hasText: /^Check$/}).count(), 1);
            assert.equal(await frame.locator("p > em").filter({hasText: /^before$/}).count(), 1);
            const expected = document(printOverride.replace('"{canvas-width}"', '"36"'));
            const saved = await save(page);
            assertSaved("only the chosen inline canvas width expression changes", expected, saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the inherited canvas width alone", document(printOverride), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo retains both deliberate overrides", expected, await save(page));
            await open(page, "reopened-inline-size", saved, heading);
            await edit();
            assert.equal(await width.inputValue(), "36");
            assert.equal(await printWidth.inputValue(), "32pt");
            await close();
            assertSaved("reopened inline size retains adjacent marks and exact bytes", expected, await save(page));
            if (publishedPdf) assert.equal(await pdfWidth(), 32);
        },
    }, {
        id: "override-inherited-inline-height-and-print-fallback",
        async run(page) {
            const heading = "Inline image fallback";
            const attrs = ":icon-height: 18\n:fallback-size: 20pt\n";
            const body = `Read image:data:image/png;base64,${testPng}[Gauge,24, "{icon-height}", scaledwidth="{fallback-size}",title=Keep] *now*.\n`;
            const document = (text) => documentBytes(heading, attrs, text, "crlf");
            const frame = preview(page);
            const image = frame.getByRole("img", {name: "Gauge", exact: true});
            const form = page.getByRole("form", {name: "Edit inline element", exact: true});
            const height = form.getByLabel("Height (px)", {exact: true});
            const fallback = form.getByLabel("Scaled width", {exact: true});
            const edit = async () => {
                await image.hover();
                await frame.getByRole("button", {name: "Edit inline element", exact: true}).click();
                await form.getByText("Image layout", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply inline changes", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const pdfWidth = async () => Number(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["tests/pdf_image_width.py"], {
                input: await publishedPdf(page), encoding: "utf8",
            }));

            await open(page, "inherited-inline-height-and-fallback", document(body), heading);
            assert.equal(await image.getAttribute("height"), "18");
            if (publishedPdf) assert.equal(await pdfWidth(), 20);
            await edit();
            assert.equal(await height.inputValue(), "18");
            assert.equal(await fallback.inputValue(), "20pt");
            await height.fill("20");
            await apply();
            await frame.locator('img[alt="Gauge"][height="20"]').waitFor();
            const explicitHeight = body.replace('"{icon-height}"', '"20"');
            assertSaved("inherited positional height alone is replaced", document(explicitHeight), await save(page));
            await edit();
            assert.equal(await fallback.inputValue(), "20pt");
            await fallback.fill("26pt");
            await apply();
            const expected = document(explicitHeight.replace('"{fallback-size}"', '"26pt"'));
            const saved = await save(page);
            assertSaved("inherited print fallback alone is replaced", expected, saved);
            if (publishedPdf) assert.equal(await pdfWidth(), 26);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the fallback reference and retains explicit height", document(explicitHeight), await save(page));
            await open(page, "reopened-inline-height-and-fallback", saved, heading);
            await edit();
            assert.equal(await height.inputValue(), "20");
            assert.equal(await fallback.inputValue(), "26pt");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            if (publishedPdf) assert.equal(await pdfWidth(), 26);
        },
    }, {
        id: "override-inherited-inline-image-description-and-link",
        async run(page) {
            const heading = "Inline image meaning";
            const displayName = "Pressure dial";
            const replacementName = "Pressure dial, revised";
            const originalUri = "https://example.test/gauges?kind=pressure&revision=1";
            const replacementUri = "https://example.test/manual?kind=reference&revision=2";
            const attrs = `:dial-label: ${displayName}\n:dial-target: ${originalUri}\n:frame-role: audit\n`;
            const body = `*Check* image:data:image/png;base64,${testPng}[alt = "{dial-label}", width=24, link = '{dial-target}', window=_blank, opts=nofollow, role="quality {frame-role}"] __before__ using the dial.  \n\n:dial-label: Later description\n:dial-target: https://example.test/later\n\nKeep this note.\n`;
            const document = (text) => documentBytes(heading, attrs, text, "crlf");
            const original = document(body);
            const frame = preview(page);
            const form = page.getByRole("form", {name: "Edit inline element", exact: true});
            const description = form.getByLabel("Description (optional)", {exact: true});
            const link = form.getByLabel("Image link", {exact: true});
            const image = (name) => frame.getByRole("img", {name, exact: true});
            const edit = async (name) => {
                await image(name).hover();
                await frame.getByRole("button", {name: "Edit inline element", exact: true}).click();
                await form.getByText("Image layout", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply inline changes", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const close = async () => {
                await page.keyboard.press("Escape");
                await form.waitFor({state: "hidden"});
            };
            const verifyLink = async (name, destination) => {
                const anchor = image(name).locator("xpath=ancestor::a[1]");
                await anchor.waitFor();
                assert.equal(await anchor.getAttribute("href"), destination);
                assert.equal(await anchor.getAttribute("target"), "_blank");
                assert.deepEqual((await anchor.getAttribute("rel")).split(/\s+/).sort(), ["nofollow", "noopener"]);
                const roles = (await anchor.locator("xpath=parent::span").getAttribute("class")).split(/\s+/);
                assert(roles.includes("quality") && roles.includes("audit"));
            };
            const verifyPdfLink = async (destination) => {
                if (publishedPdf) assert.deepEqual(pdfLinkReport(await publishedPdf(page)).urls, [destination]);
            };

            await open(page, "inherited-inline-image-identity", original, heading);
            await verifyLink(displayName, originalUri);
            await verifyPdfLink(originalUri);
            await edit(displayName);
            assert.equal(await description.inputValue(), displayName);
            assert.equal(await link.inputValue(), originalUri);
            assert.equal(await form.getByText("From a document attribute", {exact: true}).count(), 2);
            await description.fill("Discard this revision");
            await link.fill("https://example.test/discard");
            await close();
            assertSaved("Escape preserves both inline image references", original, await save(page));
            await edit(displayName);
            await apply();
            assertSaved("applying inherited inline image identity without a change", original, await save(page));

            await edit(displayName);
            await description.fill(replacementName);
            await apply();
            await verifyLink(replacementName, originalUri);
            const explicitDescription = body.replace('"{dial-label}"', `"${replacementName}"`);
            assertSaved("only the chosen inline description expression changes", document(explicitDescription), await save(page));
            await edit(replacementName);
            assert.equal(await description.inputValue(), replacementName);
            assert.equal(await link.inputValue(), originalUri);
            await link.fill(replacementUri);
            await apply();
            await image(replacementName).locator(`xpath=ancestor::a[@href="${replacementUri}"][1]`).waitFor();
            await verifyLink(replacementName, replacementUri);
            await verifyPdfLink(replacementUri);
            assert.equal(await frame.locator("p > strong").filter({hasText: /^Check$/}).count(), 1);
            assert.equal(await frame.locator("p > em").filter({hasText: /^before$/}).count(), 1);
            const expected = document(explicitDescription.replace("'{dial-target}'", `'${replacementUri}'`));
            const saved = await save(page);
            assertSaved("only the chosen inline destination expression changes", expected, saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the inherited destination alone", document(explicitDescription), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the inherited description and destination", original, await save(page));
            await open(page, "reopened-inline-image-identity", saved, heading);
            await verifyLink(replacementName, replacementUri);
            await edit(replacementName);
            assert.equal(await description.inputValue(), replacementName);
            assert.equal(await link.inputValue(), replacementUri);
            await close();
            assertSaved("reopened inline identity retains original source options", expected, await save(page));
            await verifyPdfLink(replacementUri);

            const positional = body.replace('alt = "{dial-label}"', "'{dial-label}'");
            await open(page, "inherited-positional-image-description", document(positional), heading);
            await verifyLink(displayName, originalUri);
            await edit(displayName);
            assert.equal(await description.inputValue(), displayName);
            await description.fill(replacementName);
            await apply();
            await verifyLink(replacementName, originalUri);
            assertSaved("positional description keeps its single quotes and inherited link",
                document(positional.replace("'{dial-label}'", `'${replacementName}'`)), await save(page));
            await verifyPdfLink(originalUri);
        },
    }, {
        id: "suppress-and-restore-template-figure-border",
        async run(page) {
            const heading = "Figure print frame";
            const attrs = ":detail-role: inspection\n:no-frame: noborder\n";
            const art = `image::data:image/png;base64,${testPng}`;
            const body = `${art}[Template figure,80,60,role="quality {detail-role} th",pdfwidth=80pt]\n\nRetain this note.\n\n${art}[Inherited figure,80,60,role="quality {no-frame} {detail-role}",pdfwidth=80pt]\n\nKeep this note.\n`;
            const document = (text) => documentBytes(heading, attrs, text, "crlf");
            const original = document(body);
            const frame = preview(page);
            const form = page.getByRole("form", {name: "Edit image", exact: true});
            const check = form.getByLabel("Hide template border in PDF", {exact: true});
            const image = (name) => frame.getByRole("img", {name, exact: true});
            const edit = async (name) => {
                await image(name).hover();
                await frame.getByRole("button", {name: "Edit image", exact: true}).click();
                await form.getByText("Size, alignment, and caption", {exact: true}).click();
            };
            const apply = async () => {
                await form.getByRole("button", {name: "Apply image changes", exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            const close = async () => {
                await page.keyboard.press("Escape");
                await form.waitFor({state: "hidden"});
            };
            const verifyPrint = async (expected) => {
                if (!publishedPdf || !process.env.PDF_TEST_IMAGE_BORDER) return;
                assert.deepEqual(pdfFigureLayout(await publishedPdf(page)).map(({frame}) => frame), expected);
            };

            await open(page, "figure-border-inherited-from-template", original, heading);
            await verifyPrint([true, false]);
            const originalSize = await dimensions(image("Template figure"));
            const thumbnail = image("Template figure").locator("xpath=ancestor::div[contains(concat(' ', normalize-space(@class), ' '), ' th ')][1]");
            const originalBorder = await border(thumbnail);
            assert(originalBorder >= 4);
            await edit("Template figure");
            assert.equal(await check.isChecked(), false);
            await check.check();
            await close();
            assertSaved("Escape leaves the template frame in effect", original, await save(page));
            await edit("Template figure");
            await check.check();
            await apply();
            const hidden = body.replace('role="quality {detail-role} th"', 'role="quality {detail-role} th noborder"');
            const saved = await save(page);
            assertSaved("only the figure print frame override is added", document(hidden), saved);
            assert.deepEqual(await dimensions(image("Template figure")), originalSize);
            assert.equal(await border(thumbnail), originalBorder);
            await verifyPrint([false, false]);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the template frame", original, await save(page));
            await verifyPrint([true, false]);

            await open(page, "reopened-figure-border", saved, heading);
            await edit("Template figure");
            assert.equal(await check.isChecked(), true);
            await check.uncheck();
            await apply();
            assertSaved("reset restores the template frame and preserves other properties", original, await save(page));
            await edit("Inherited figure");
            assert.equal(await check.isChecked(), true);
            await form.getByText(/document attribute/).waitFor();
            await check.uncheck();
            await apply();
            assertSaved("removing the inherited print override keeps other aliases",
                document(body.replace(" {no-frame}", "")), await save(page));
            await verifyPrint([true, true]);
        },
    }, {
        id: "override-one-style-in-a-shared-image-role",
        async run(page) {
            const heading = "Shared image styles";
            const attrs = ":shared-placement: text-right inspection\n:shared-frame: th noborder publication\n:meta-role: detail\n";
            const art = `image::data:image/png;base64,${testPng}`;
            const placed = 'role="quality  {shared-placement}   {meta-role}",pdfwidth=80pt]';
            const framed = 'role="quality  {shared-frame}   {meta-role}",pdfwidth=80pt]';
            const body = [
                `${art}[Align this figure,96,72,${placed}`, "",
                `${art}[Keep the inherited alignment,96,72,${placed}`, "",
                `${art}[Show this print frame,96,72,${framed}`, "",
                `${art}[Keep the inherited frames,96,72,${framed}`, "",
                "Retain this note.", "",
            ].join("\n");
            const document = (text) => documentBytes(heading, attrs, text, "crlf");
            const original = document(body);
            const frame = preview(page);
            const form = page.getByRole("form", {name: "Edit image", exact: true});
            const select = form.getByLabel("Alignment", {exact: true});
            const choose = form.getByLabel("Use current styles on this image", {exact: true});
            const printFrame = form.getByLabel("Hide template border in PDF", {exact: true});
            const thumbnail = form.getByLabel("Thumbnail frame in HTML", {exact: true});
            const image = (name) => frame.getByRole("img", {name, exact: true});
            const block = (name) => image(name).locator("xpath=ancestor::div[contains(concat(' ', normalize-space(@class), ' '), ' imageblock ')][1]");
            const classes = async (name) => (await block(name).getAttribute("class")).split(/\s+/);
            const x = async (name) => (await image(name).boundingBox()).x;
            const edit = async (name) => {
                await image(name).hover();
                await frame.getByRole("button", {name: "Edit image", exact: true}).click();
                await form.getByText("Size, alignment, and caption", {exact: true}).click();
            };
            const apply = () => form.getByRole("button", {name: "Apply image changes", exact: true}).click();
            const close = async () => {
                await page.keyboard.press("Escape");
                await form.waitFor({state: "hidden"});
            };

            await open(page, "shared-figure-styles", original, heading);
            const inheritedX = await x("Align this figure");
            assert((await classes("Align this figure")).includes("text-right"));
            const firstPrint = publishedPdf ? pdfFigureLayout(await publishedPdf(page)) : null;
            await edit("Align this figure");
            assert.equal(await select.inputValue(), "inherited");
            await select.selectOption("center");
            await apply();
            await form.getByText(/document attribute also supplies other roles/i).waitFor();
            assert.equal(await choose.isChecked(), false);
            await choose.check();
            await close();
            assertSaved("Escape preserves the untouched shared role", original, await save(page));
            await edit("Align this figure");
            assert.equal(await choose.isChecked(), false);
            await select.selectOption("center");
            await choose.check();
            await apply();
            await form.waitFor({state: "hidden"});
            await block("Align this figure").locator("xpath=self::*[contains(concat(' ', normalize-space(@class), ' '), ' text-center ')]").waitFor();
            assert(await x("Align this figure") < inheritedX - 100);
            assert((await classes("Align this figure")).includes("inspection"));
            assert((await classes("Keep the inherited alignment")).includes("text-right"));
            const centered = body.replace(placed, 'role="quality  inspection   {meta-role}",pdfwidth=80pt,align=center]');
            const centeredBytes = await save(page);
            assertSaved("only the chosen image gets explicit alignment and the current unrelated role", document(centered), centeredBytes);
            if (firstPrint) {
                const current = pdfFigureLayout(await publishedPdf(page));
                assert(current[0].x > firstPrint[0].x + 100);
                assert.equal(current[1].x, firstPrint[1].x);
            }
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the exact shared alignment role", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies only the local alignment", document(centered), await save(page));

            await open(page, "reopened-figure-styles", centeredBytes, heading);
            await edit("Align this figure");
            assert.equal(await select.inputValue(), "center");
            await close();
            await edit("Show this print frame");
            assert(await printFrame.isChecked());
            assert(await thumbnail.isChecked());
            await printFrame.uncheck();
            await choose.check();
            await apply();
            await form.waitFor({state: "hidden"});
            await block("Show this print frame").locator("xpath=self::*[not(contains(concat(' ', normalize-space(@class), ' '), ' noborder '))]").waitFor();
            assert(await border(block("Show this print frame")) >= 4);
            const frameClasses = await classes("Show this print frame");
            assert(frameClasses.includes("publication") && frameClasses.includes("detail") && !frameClasses.includes("noborder"));
            assert((await classes("Keep the inherited frames")).includes("noborder"));
            const withFrame = centered.replace(framed, 'role="quality  th publication   {meta-role}",pdfwidth=80pt]');
            assertSaved("only the selected suppression is changed from the shared frame role", document(withFrame), await save(page));
            if (firstPrint && process.env.PDF_TEST_IMAGE_BORDER) {
                const current = pdfFigureLayout(await publishedPdf(page));
                assert.deepEqual(firstPrint.map(({frame}) => frame), [true, true, false, false]);
                assert.deepEqual(current.map(({frame}) => frame), [true, true, true, false]);
            }
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the exact shared framing role", document(centered), await save(page));
        },
    }, {
        id: "override-one-style-in-a-dotted-image-role",
        async run(page) {
            const heading = "Dotted image styles";
            const attrs = ":figure-styles: text-right.inspection.noborder\n:thumbnail-style: th\n";
            const art = `image::data:image/png;base64,${testPng}`;
            const body = [
                "[#first-gauge.quality.{figure-styles}.detail%interactive]",
                `${art}[Center this gauge,96,72,opts=nofollow,pdfwidth=80pt]`, "",
                "[#second-gauge.quality.{figure-styles}.{thumbnail-style}.detail]",
                `${art}[Frame this gauge,96,72,pdfwidth=80pt]`, "",
                "Retain the inspection note.", "",
            ].join("\n");
            const document = (text) => documentBytes(heading, attrs, text, "crlf");
            const original = document(body);
            const canvas = preview(page);
            const form = page.getByRole("form", {name: "Edit image", exact: true});
            const alignment = form.getByLabel("Alignment", {exact: true});
            const copyStyles = form.getByLabel("Use current styles on this image", {exact: true});
            const printFrame = form.getByLabel("Hide template border in PDF", {exact: true});
            const thumbnail = form.getByLabel("Thumbnail frame in HTML", {exact: true});
            const first = canvas.locator("#first-gauge");
            const second = canvas.locator("#second-gauge");
            const x = async (block) => (await block.getByRole("img").boundingBox()).x;
            const edit = async (block) => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await block.getByRole("img").hover();
                await canvas.getByRole("button", {name: "Edit image", exact: true}).click();
                await form.getByText("Size, alignment, and caption", {exact: true}).click();
            };
            const apply = () => form.getByRole("button", {name: "Apply image changes", exact: true}).click();
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const print = async () => publishedPdf && process.env.PDF_GEOMETRY_PYTHON
                ? pdfFigureLayout(await publishedPdf(page)) : null;

            await open(page, "dotted-image-styles", original, heading);
            await canvas.locator("#first-gauge.quality.text-right.inspection.noborder.detail").waitFor();
            await canvas.locator("#second-gauge.quality.text-right.inspection.th.noborder.detail").waitFor();
            const firstX = await x(first);
            const secondX = await x(second);
            assert.equal(await border(first), 0);
            assert(await border(second) >= 4);
            const originalPdf = await print();
            if (originalPdf && process.env.PDF_TEST_IMAGE_BORDER) {
                assert.deepEqual(originalPdf.map(({frame}) => frame), [false, false]);
            }

            await edit(first);
            assert.equal(await alignment.inputValue(), "inherited");
            assert.equal(await thumbnail.isChecked(), false);
            assert(await printFrame.isChecked());
            await alignment.selectOption("center");
            await apply();
            await form.getByText(/document attribute also supplies other roles/i).waitFor();
            await copyStyles.check();
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape preserves imported shorthand, options, and CRLF bytes", original, await save(page));

            await edit(first);
            await alignment.selectOption("center");
            assert.equal(await copyStyles.isChecked(), false);
            await copyStyles.check();
            await apply();
            await form.waitFor({state: "hidden"});
            await canvas.locator("#first-gauge.quality.inspection.noborder.detail.text-center").waitFor();
            assert(await x(first) < firstX - 100);
            assert.equal(await x(second), secondX);
            assert.equal(await border(first), 0);
            const centered = body.replace(".{figure-styles}", ".inspection.noborder")
                .replace("opts=nofollow,pdfwidth=80pt]", "opts=nofollow,pdfwidth=80pt,align=center]");
            const saved = await save(page);
            assertSaved("only the selected shorthand alias and its alignment are changed", document(centered), saved);
            if (originalPdf) {
                const centeredPdf = await print();
                assert(centeredPdf[0].x > originalPdf[0].x + 100);
                assert.deepEqual(centeredPdf[1], originalPdf[1]);
                assert.equal(centeredPdf[0].frame, false);
            }
            await undo();
            assertSaved("Undo restores the exact alias and figure source", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies only the local placement", document(centered), await save(page));

            await open(page, "reopened-dotted-image-styles", saved, heading);
            await edit(first);
            assert.equal(await alignment.inputValue(), "center");
            assert.equal(await thumbnail.isChecked(), false);
            assert(await printFrame.isChecked());
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            await edit(second);
            assert.equal(await alignment.inputValue(), "inherited");
            assert(await thumbnail.isChecked());
            await printFrame.uncheck();
            await copyStyles.check();
            await apply();
            await form.waitFor({state: "hidden"});
            await canvas.locator("#second-gauge.quality.text-right.inspection.th.detail:not(.noborder)").waitFor();
            assert(await border(second) >= 4);
            assert.equal(await x(second), secondX);
            const framed = centered.replace(".{figure-styles}", ".text-right.inspection");
            assertSaved("one print frame changes while all other roles remain", document(framed), await save(page));
            if (originalPdf && process.env.PDF_TEST_IMAGE_BORDER) {
                assert.deepEqual((await print()).map(({frame}) => frame), [false, true]);
            }
            await undo();
            assertSaved("Undo restores the untouched print suppression", document(centered), await save(page));
        },
    }, {
        id: "override-an-interpolated-image-role",
        async run(page) {
            const heading = "Interpolated figure alignment";
            const attrs = ":leading-side: ri\n:trailing-side: ght\n:artwork-class: inspection.report\n:named-side: right publication\n";
            const art = `image::data:image/png;base64,${testPng}`;
            const body = [
                "[#first-gauge.audit.text-{leading-side}{TRAILING-SIDE}.{artwork-class}%interactive]",
                `${art}[Installation gauge,96,72,opts=nofollow,pdfwidth=80pt]`, "",
                "[#second-gauge]",
                `${art}[Inspection gauge,96,72,role="quality  text-{named-side}   detail",pdfwidth=80pt]`, "",
                "Keep this inspection note.", "",
            ].join("\n");
            const document = (text, extra = "") => documentBytes(heading, attrs + extra, text, "crlf");
            const original = document(body);
            const canvas = preview(page);
            const form = page.getByRole("form", {name: "Edit image", exact: true});
            const alignment = form.getByLabel("Alignment", {exact: true});
            const copyStyles = form.getByLabel("Use current styles on this image", {exact: true});
            const first = canvas.locator("#first-gauge");
            const second = canvas.locator("#second-gauge");
            const x = async (block) => (await block.getByRole("img").boundingBox()).x;
            const edit = async (block) => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                await block.getByRole("img").hover();
                await canvas.getByRole("button", {name: "Edit image", exact: true}).click();
                await form.getByText("Size, alignment, and caption", {exact: true}).click();
            };
            const apply = () => form.getByRole("button", {name: "Apply image changes", exact: true}).click();
            const undo = () => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            const print = async () => publishedPdf && process.env.PDF_GEOMETRY_PYTHON
                ? pdfFigureLayout(await publishedPdf(page)) : null;

            await open(page, "interpolated-figure-roles", original, heading);
            await canvas.locator("#first-gauge.audit.text-right.inspection.report").waitFor();
            await canvas.locator("#second-gauge.quality.text-right.publication.detail").waitFor();
            const firstX = await x(first);
            const secondX = await x(second);
            const before = await print();
            await edit(first);
            assert.equal(await alignment.inputValue(), "inherited", "two known fragments supply alignment");
            assert.equal(await copyStyles.isVisible(), false);
            await alignment.selectOption("center");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("Escape preserves interpolated roles, shared definitions, and CRLF bytes", original, await save(page));

            await edit(first);
            await alignment.selectOption("center");
            await apply();
            await form.waitFor({state: "hidden"});
            await canvas.locator("#first-gauge.audit.inspection.report.text-center").waitFor();
            assert(await x(first) < firstX - 100);
            assert.equal(await x(second), secondX);
            const centered = body.replace(".text-{leading-side}{TRAILING-SIDE}", "")
                .replace("opts=nofollow,pdfwidth=80pt]", "opts=nofollow,pdfwidth=80pt,align=center]");
            const saved = await save(page);
            assertSaved("only the selected interpolated shorthand changes", document(centered), saved);
            if (before) {
                const current = await print();
                assert(current[0].x > before[0].x + 100);
                assert.deepEqual(current[1], before[1]);
            }
            await undo();
            assertSaved("Undo restores both fragments of the shared alignment", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("Redo reapplies only the local placement", document(centered), await save(page));

            await open(page, "reopened-interpolated-figure-roles", saved, heading);
            await edit(first);
            assert.equal(await alignment.inputValue(), "center");
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            await edit(second);
            assert.equal(await alignment.inputValue(), "inherited");
            await alignment.selectOption("right");
            await apply();
            await form.getByText(/document attribute also supplies other roles/i).waitFor();
            await copyStyles.check();
            await apply();
            await form.waitFor({state: "hidden"});
            await canvas.locator("#second-gauge.quality.publication.detail.text-right").waitFor();
            const explicitlyPlaced = centered.replace('text-{named-side}   detail",pdfwidth=80pt]',
                'publication   detail",pdfwidth=80pt,align=right]');
            assertSaved("the chosen setting keeps the unrelated publication role and authored spacing", document(explicitlyPlaced), await save(page));
            if (before) {
                const current = await print();
                assert(current[1].x > current[0].x + 100 && current[0].x > before[0].x + 100);
            }
            await undo();
            assertSaved("Undo restores the named interpolation", document(centered), await save(page));

            const drop = ":attribute-missing: drop\n";
            const missing = body.replace("{TRAILING-SIDE}", "{TRAILING-SIDE}{unset-side}");
            await open(page, "interpolated-figure-drops-missing-role-fragment", document(missing, drop), heading);
            await canvas.locator("#first-gauge.audit.text-right.inspection.report").waitFor();
            await edit(first);
            assert.equal(await alignment.inputValue(), "inherited", "a dropped fragment leaves active alignment");
            await alignment.selectOption("center");
            await apply();
            await form.waitFor({state: "hidden"});
            await canvas.locator("#first-gauge.audit.inspection.report.text-center").waitFor();
            assertSaved("a dropped fragment is removed with only the overridden role", document(centered, drop), await save(page));
            await undo();
            assertSaved("Undo restores the original unset reference", document(missing, drop), await save(page));
        },
    }];
    if (process.env.PDF_TEST_IMAGE_BORDER) workflows.push({
        id: "apply-active-template-frames-to-images",
        async run(page) {
            const title = "Template illustration styles";
            const image = `data:image/png;base64,${testPng}`;
            const body = `image::${image}[Gauge,80,40,role="quiet {frame} detail"]\n\nCheck image:${image}[Meter,24,12,role="quiet detail"] before continuing.\n`;
            const bytes = text => documentBytes(title, ":frame: inspection-frame audit\n", text, "crlf");
            const original = bytes(body);
            const changed = body.replace("{frame} detail", "audit detail service-frame");
            const revised = bytes(changed.replace('role="quiet detail"', 'role="quiet detail inspection-frame"'));
            const canvas = preview(page);
            const gauge = canvas.getByRole("img", {name: "Gauge", exact: true});
            const meter = canvas.getByRole("img", {name: "Meter", exact: true});
            const meterContainer = canvas.locator(".image.quiet.detail");
            const select = form => form.getByLabel("Template frame in Rich text", {exact: true});
            const copy = form => form.getByLabel("Use current styles on this image", {exact: true});
            const edit = async (target, inline = false) => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                const name = inline ? "Edit inline element" : "Edit image";
                const form = page.getByRole("form", {name, exact: true});
                await target.hover();
                await canvas.getByRole("button", {name, exact: true}).click();
                await form.getByText(inline ? "Image layout" : "Size, alignment, and caption", {exact: true}).click();
                return form;
            };
            const apply = async (form, inline = false) => {
                const name = inline ? "Apply inline changes" : "Apply image changes";
                await form.getByRole("button", {name, exact: true}).click();
                await form.waitFor({state: "hidden"});
            };
            await open(page, "image-theme-role", original, title);
            assert.equal(await border(gauge), 4, "the current theme defines a three-point inspection frame");
            assert.equal(await border(meterContainer), 0);
            const printed = publishedPdf ? pdfFigureLayout(await publishedPdf(page)) : null;
            let form = await edit(gauge);
            assert.equal(await select(form).inputValue(), "inspection-frame");
            await select(form).selectOption("service-frame");
            await copy(form).check();
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel without replacing the shared frame role", original, await save(page));
            form = await edit(gauge);
            await select(form).selectOption("service-frame");
            await copy(form).check();
            await apply(form);
            assert.equal(await border(gauge), 8);
            assertSaved("switch the frame and keep all companion styles", bytes(changed), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("restore the figure's role reference", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("restore the local frame", bytes(changed), await save(page));

            form = await edit(meter, true);
            await select(form).selectOption("inspection-frame");
            await apply(form, true);
            assert.equal(await border(meterContainer), 4);
            assertSaved("set a frame on one inline image", revised, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("remove the inline frame only", bytes(changed), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("restore the inline frame", revised, await save(page));
            await open(page, "reopen-image-theme-role", revised, title);
            assert.equal(await border(gauge), 8);
            assert.equal(await border(meterContainer), 4);
            if (printed) {
                assert.equal(printed.length, 2);
                assert.equal(printed[0].frame, true);
                assert.deepEqual(pdfFigureLayout(await publishedPdf(page)), printed,
                    "rich text frames preserve the PDF template's print border");
            }
            form = await edit(meter, true);
            assert.equal(await select(form).inputValue(), "inspection-frame");
            await select(form).selectOption("");
            await apply(form, true);
            assert.equal(await border(meterContainer), 0);
            assertSaved("remove one frame without disturbing other roles", bytes(changed), await save(page));
        },
    });
    return workflows;
}

const pdfFigureLayout = (pdf) => JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
import pdfplumber
drawn = []
with pdfplumber.open(io.BytesIO(sys.stdin.buffer.read())) as pdf:
    for page in pdf.pages:
        frames = [shape for shape in [*page.curves, *page.rects]
                  if shape["linewidth"] == 3 and tuple(round(channel, 3) for channel in shape["stroking_color"] or [])
                  == (0.702, 0.110, 0.349)]
        for image in sorted(page.images, key=lambda item: item["top"]):
            framed = any(all(abs(image[key] - border[key]) < 0.1 for key in ["top", "x0", "width", "height"])
                         for border in frames)
            drawn.append({"x": image["x0"], "frame": framed})
print(json.dumps(drawn))
`], {input: pdf, encoding: "utf8"}));

const dimensions = (image) => image.evaluate((img) => [img.getBoundingClientRect().width, img.getBoundingClientRect().height]);
const border = (wrapper) => wrapper.evaluate((element) => parseFloat(getComputedStyle(element).borderLeftWidth));
const leadingTextBounds = (paragraph) => paragraph.evaluate((p) => {
    const text = document.createTreeWalker(p, NodeFilter.SHOW_TEXT).nextNode();
    const range = document.createRange();
    range.setStart(text, 0);
    range.setEnd(text, 10);
    return range.getBoundingClientRect().toJSON();
});
