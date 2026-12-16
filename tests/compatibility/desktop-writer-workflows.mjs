import assert from "node:assert/strict";
import {mkdtemp, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {extractPdfText} from "./pdf-text.mjs";

// Use Chromium's file drag path. A synthetic DataTransfer would bypass the
// desktop file handoff and could reach the editor even with a bad hit target.
async function dropFile(page, target, file) {
    await target.scrollIntoViewIfNeeded();
    const box = await target.boundingBox();
    assert(box, "the paragraph receiving the file must be visible");
    const session = await page.context().newCDPSession(page);
    try {
        const data = {items: [], files: [file], dragOperationsMask: 1};
        for (const type of ["dragEnter", "dragOver", "drop"]) {
            await session.send("Input.dispatchDragEvent", {
                type, data, x: box.x + box.width / 2, y: box.y + box.height / 2,
            });
        }
    } finally {
        await session.detach();
    }
}

async function checkRaster(image, width) {
    const size = await image.evaluate(async img => {
        await img.decode();
        return [img.naturalWidth, img.naturalHeight];
    });
    assert.deepEqual(size, [width, width * 3 / 4], "the selected raster must actually load");
}

export function desktopWriterWorkflows({open, save, preview, assertSaved, documentBytes, testPng, publishedPdf}) {
    const embedded = `data:image/png;base64,${testPng}`;
    const undo = page => page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    const redo = page => page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    return [{
        id: "drop-a-desktop-image-between-paragraphs",
        async run(page) {
            const title = "Install the cover";
            const first = "Locate the fasteners.";
            const last = "Tighten the bolts.";
            const bytes = middle => documentBytes(title, "", `${first}\n\n${middle}${last}\n`, "crlf");
            const before = bytes("");
            const expected = bytes(`image::${embedded}[Bolt positions]\n\n`);
            const frame = preview(page);
            const panel = page.getByRole("form", {name: "Insert image", exact: true});
            const description = panel.getByLabel("Description", {exact: true});
            const image = frame.getByRole("img", {name: "Bolt positions", exact: true});
            const name = "Cover fasteners.png";
            await open(page, "desktop-drop", before, title);
            const directory = await mkdtemp(join(tmpdir(), "asciidoc-drop-"));
            try {
                const file = join(directory, name);
                await writeFile(file, Buffer.from(testPng, "base64"));
                const drop = async () => {
                    // The file belongs at the pointer, not at a stale caret.
                    await frame.getByText(last, {exact: true}).click();
                    await dropFile(page, frame.getByText(first, {exact: true}), file);
                    await panel.getByText(name, {exact: true}).waitFor();
                    await panel.getByText("After the paragraph", {exact: true}).waitFor();
                    assert.equal(await description.inputValue(), "Cover fasteners");
                    assert.equal(await frame.locator(".imageblock").count(), 0);
                };
                await drop();
                await description.press("Escape");
                await panel.waitFor({state: "hidden"});
                assertSaved("cancel a real file drop without modifying the draft", before, await save(page));
                await drop();
                await description.fill("Bolt positions");
                await panel.getByRole("button", {name: "Insert image", exact: true}).click();
                await panel.waitFor({state: "hidden"});
            } finally {
                await rm(directory, {recursive: true, force: true});
            }
            await checkRaster(image, 8);
            assert.equal(await frame.locator(".imageblock + .paragraph p").innerText(), last);
            const saved = await save(page);
            assertSaved("insert at the actual drop target", expected, saved);
            await undo(page);
            assertSaved("undo only the drop", before, await save(page));
            await redo(page);
            assertSaved("redo the insertion at its original position", expected, await save(page));
            await open(page, "desktop-drop-reopened", saved, title);
            await checkRaster(image, 8);
            assertSaved("reopen without the original disk file", expected, await save(page));
        },
    }, {
        id: "replace-a-linked-or-embedded-figure-without-losing-properties",
        async run(page) {
            const title = "Set the gauge";
            const description = "Gauge, front view";
            const guide = "https://example.test/gauge";
            const bytes = target => documentBytes(title, "", [
                "Check <<dial,the dial>>.", "", ".Reading the gauge", "[#dial.instrument]",
                `image::${target}["${description}",96,72,pdfwidth=24mm,align=center,link=${guide},window=_blank,opts=nofollow]  `,
                "", "Record the pressure.", "",
            ].join("\n"), "crlf");
            // Distinct intrinsic sizes expose stale or cached pictures even
            // though the writer's explicit display dimensions stay constant.
            const small = await page.evaluate(() => {
                const canvas = document.createElement("canvas");
                canvas.width = 4;
                canvas.height = 3;
                canvas.getContext("2d").fillRect(0, 0, 4, 3);
                return canvas.toDataURL();
            });
            const data = url => Buffer.from(url.split(",")[1], "base64");
            const oldPath = "Gauge early.png";
            const newPath = "Gauge late.png";
            for (const [path, url] of [[oldPath, small], [newPath, embedded]]) {
                await page.route(`**/${encodeURIComponent(path)}`, route => route.fulfill({
                    contentType: "image/png", body: data(url),
                }));
            }
            const frame = preview(page);
            const figure = frame.locator("#dial.instrument.imageblock.text-center");
            const image = figure.getByRole("img", {name: description, exact: true});
            const form = page.getByRole("form", {name: "Edit image", exact: true});
            const address = form.getByLabel("Image URL or path", {exact: true});
            const verify = async (target, width) => {
                await checkRaster(image, width);
                assert.equal(await image.getAttribute("width"), "96");
                assert.equal(await image.getAttribute("height"), "72");
                assert.equal(await image.evaluate(img => img.closest("a")?.getAttribute("href")), guide);
                assert.match(await figure.locator(".title").innerText(), /Reading the gauge/);
                assertSaved("keep all caption, anchor, size, link, role and whitespace fields", bytes(target), await save(page));
            };
            const edit = async current => {
                await image.hover();
                await frame.getByRole("button", {name: "Edit image", exact: true}).click();
                assert.equal(await address.inputValue(), current.startsWith("data:") ? "" : current);
                if (current.startsWith("data:")) await form.getByText("Embedded image", {exact: true}).waitFor();
                assert.equal(await form.getByLabel("Description", {exact: true}).inputValue(), description);
            };
            const replace = async target => {
                if (target.startsWith("data:")) {
                    const [chooser] = await Promise.all([page.waitForEvent("filechooser"),
                        form.getByRole("button", {name: "Choose image…", exact: true}).click()]);
                    const name = "Gauge replacement.png";
                    await chooser.setFiles({name, mimeType: "image/png", buffer: data(target)});
                    await form.getByText(name, {exact: true}).waitFor();
                } else {
                    await address.fill(target);
                }
                assert.equal(await form.getByLabel("Description", {exact: true}).inputValue(), description);
            };
            await open(page, "replace-gauge", bytes(oldPath), title);
            await verify(oldPath, 4);
            await edit(oldPath);
            await replace(embedded);
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            await verify(oldPath, 4);
            let current = oldPath;
            for (const [target, width, id] of [[newPath, 8, "linked"], [small, 4, "embed"],
                [embedded, 8, "embedded"], [oldPath, 4, "link"]]) {
                await edit(current);
                await replace(target);
                await form.getByRole("button", {name: "Apply image changes", exact: true}).click();
                await form.waitFor({state: "hidden"});
                await verify(target, width);
                await undo(page);
                assertSaved("restore the prior asset in one undo", bytes(current), await save(page));
                await redo(page);
                const saved = await save(page);
                assertSaved("redo only the chosen asset", bytes(target), saved);
                await open(page, `replace-gauge-reopened-${id}`, saved, title);
                await verify(target, width);
                if (target === embedded && publishedPdf) {
                    const pdf = await publishedPdf(page);
                    assert.match(extractPdfText(pdf), /Reading the gauge[\s\S]*Record the pressure\./);
                    const images = pdf.toString("latin1").split(/\b\d+ \d+ obj\b/)
                        .map(object => object.split("stream", 1)[0])
                        .filter(object => /\/Subtype\s*\/Image\b/.test(object));
                    assert(images.some(image => /\/Width\s+8\b/.test(image) && /\/Height\s+6\b/.test(image)),
                        "the PDF must embed the 8 × 6 replacement, not the previous 4 × 3 asset");
                }
                current = target;
            }
        },
    }, {
        id: "align-paragraphs-left-center-and-justify",
        async run(page) {
            const title = "Alignment controls";
            const prose = "Check the *pressure* before installation. " +
                "Confirm that the gauge matches the recorded value and repeat the inspection after fitting the cover.  ";
            const bytes = alignment => documentBytes(title, "", [
                "Prepare the tools.", "", '[#check.inspection%unbreakable, vendor="a,b"]',
                ...(alignment ? [`[.text-${alignment}]`] : []), prose, "", "Record the result.", "",
            ].join("\n"), "crlf");
            const frame = preview(page);
            const paragraph = frame.locator("#check.paragraph.inspection p");
            const form = page.getByRole("form", {name: "Paragraph properties", exact: true});
            const choice = form.getByLabel("Alignment", {exact: true});
            const alignment = () => paragraph.evaluate(p => getComputedStyle(p).textAlign);
            await open(page, "paragraph-alignment", bytes(""), title);
            const inherited = await alignment();
            let current = "";
            for (const value of ["left", "center", "right", "justify", ""]) {
                await paragraph.click();
                await page.getByRole("button", {name: "Paragraph properties", exact: true}).click();
                assert.equal(await choice.inputValue(), current, "restore the current alignment in the form");
                await choice.selectOption(value);
                await form.getByRole("button", {name: "Apply paragraph properties", exact: true}).click();
                await form.waitFor({state: "hidden"});
                assert.equal(await alignment(), value || inherited, "apply the alignment to the rendered text");
                assert.equal(await paragraph.locator("strong").innerText(), "pressure");
                const saved = await save(page);
                assertSaved("replace only the alignment, preserving IDs, roles, options and marks", bytes(value), saved);
                await undo(page);
                assertSaved("undo just the latest alignment", bytes(current), await save(page));
                await redo(page);
                assertSaved("reapply the chosen alignment", saved, await save(page));
                await open(page, `alignment-reopened-${value || "default"}`, saved, title);
                assert.equal(await alignment(), value || inherited);
                assertSaved("reopen without rewriting the paragraph", saved, await save(page));
                current = value;
            }
        },
    }];
}
