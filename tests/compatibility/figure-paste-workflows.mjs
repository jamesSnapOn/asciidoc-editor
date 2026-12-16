import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";
import {extractPdfText} from "./pdf-text.mjs";

export function figurePasteWorkflows({open, preview, save, assertSaved, documentBytes, selectText, dispatchPaste, testPng, publishedPdf, pdfLinkReport}) {
    const heading = "Gauge instructions";
    const placeholder = "Replace this paragraph.";
    const body = `${placeholder}\n\nRetain this note.\n`;
    const asset = `data:image/png;base64,${testPng}`;
    const guide = "https://example.invalid/gauge";
    const bytes = text => documentBytes(heading, "", text, "crlf");
    const original = bytes(body);
    const linkedFigure = `<figure><figcaption>Gauge position</figcaption><a href="${guide}" target="_blank"><img src="${asset}" alt="Gauge, close-up" width="80" height="60"></a></figure>`;
    const source = `.Gauge position\nimage::${asset}["Gauge, close-up",width=80,height=60,link=${guide},window=_blank]`;
    const expected = bytes(body.replace(placeholder, source));
    const severalImages = `<figure><img src="${asset}" alt="First gauge"><img src="${asset}" alt="Second gauge"><figcaption>Two gauges</figcaption></figure>`;
    const pasteOver = async (page, html, fallback, file) => {
        const paragraph = preview(page).getByText(placeholder, {exact: true});
        assert(await selectText(paragraph, placeholder, true));
        await dispatchPaste(paragraph, html, fallback, file);
    };
    return [{
        id: "paste-editable-audio-and-captioned-video",
        async run(page) {
            const videoUrl = "https://example.test/gauge.mp4";
            const audioUrl = "https://example.test/recording.ogg";
            const rich = `<figure><figcaption><strong>Gauge</strong> walkthrough</figcaption><video src="${videoUrl}" width="240" height="135" preload="none" controls loop muted></video></figure><audio src="${audioUrl}" controls loop></audio>`;
            const blocks = `.**Gauge** walkthrough\nvideo::${videoUrl}[width=240,height=135,preload=none,opts="loop,muted"]\n\naudio::${audioUrl}[opts=loop]`;
            const expected = bytes(body.replace(placeholder, blocks));
            const canvas = preview(page);
            await open(page, "paste-native-media", original, heading);
            await pasteOver(page, rich, "Gauge walkthrough and audio recording");
            assertSaved("paste two editable media macros with preserved options and caption", expected, await save(page));
            const video = canvas.locator(".videoblock");
            await video.locator('video[width="240"][height="135"][controls][loop]').waitFor({timeout: 3500});
            assert.equal(await video.locator(".title strong").textContent(), "Gauge");
            await canvas.locator('audio[controls][loop]').waitFor();
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire media paste", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-pasted-native-media", expected, heading);
            await video.press("Alt+Enter");
            const form = page.getByRole("form", {name: "Video properties", exact: true});
            assert.equal(await form.getByLabel("Video URL or path", {exact: true}).inputValue(), videoUrl);
            await form.getByLabel("Caption", {exact: true}).fill("Unapplied revision");
            await form.getByLabel("Caption", {exact: true}).press("Escape");
            assertSaved("cancel editing the caption of reopened media", expected, await save(page));
            if (publishedPdf) {
                const pdf = await publishedPdf(page);
                assert.match(extractPdfText(pdf), /Gauge walkthrough/);
                const {urls} = pdfLinkReport(pdf);
                assert(urls.includes(videoUrl) && urls.includes(audioUrl), JSON.stringify(urls));
            }
        },
    }, {
        id: "paste-a-captioned-figure",
        async run(page) {
            const canvas = preview(page);
            const image = canvas.locator(".imageblock").getByRole("img", {name: "Gauge, close-up", exact: true});
            await open(page, "paste-captioned-figure", original, heading);
            await pasteOver(page, linkedFigure, "Gauge position");
            await image.waitFor();
            assert.equal(await image.getAttribute("width"), "80");
            assert.equal(await image.getAttribute("height"), "60");
            assert.equal(await image.evaluate(async img => { await img.decode(); return img.naturalWidth; }), 8);
            assert.equal(await image.evaluate(img => img.parentElement.getAttribute("href")), guide);
            await canvas.locator(".imageblock .title").getByText("Figure 1. Gauge position", {exact: true}).waitFor();
            assertSaved("paste a real figure in place of selected text", expected, await save(page));

            if (publishedPdf) {
                const pdf = await publishedPdf(page);
                assert.match(extractPdfText(pdf), /Figure 1\. Gauge position[\s\S]*Retain this note\./);
                if (process.env.PDF_GEOMETRY_PYTHON) {
                    assert.deepEqual(pdfLinkReport(pdf).urls, [guide]);
                    const script = `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
assets = (ref.get_object() for pg in pdf.pages for ref in pg.get('/Resources', {}).get('/XObject', {}).values())
print(json.dumps([[im['/Width'], im['/Height']] for im in assets if im.get('/Subtype') == '/Image']))
`;
                    const sizes = execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", script], {input: pdf, encoding: "utf8"});
                    assert.deepEqual(JSON.parse(sizes), [[8, 6]], "the PDF embeds the same raster image");
                }
            }
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire figure paste in one operation", original, await save(page));
            await open(page, "pasted-captioned-figure-reopened", expected, heading);
            await image.hover();
            await canvas.getByRole("button", {name: "Edit image", exact: true}).click();
            const panel = page.getByRole("form", {name: "Edit image", exact: true});
            await panel.getByText("Size, alignment, and caption", {exact: true}).click();
            assert.equal(await panel.getByLabel("Caption", {exact: true}).inputValue(), "Gauge position");
            assert.equal(await panel.getByLabel("Width (px)", {exact: true}).inputValue(), "80");
            await panel.getByLabel("Caption", {exact: true}).press("Escape");
            await panel.waitFor({state: "hidden"});
            assertSaved("reopen the figure as an ordinary editable image block", expected, await save(page));
        },
    }, {
        id: "paste-a-captioned-figure-with-companion-image-file",
        async run(page) {
            const file = {name: "gauge.png", mimeType: "image/png", base64: testPng};
            const panel = page.getByRole("form", {name: "Insert image", exact: true});
            await open(page, "paste-figure-with-image-file", original, heading);
            await pasteOver(page, linkedFigure, "Gauge position", file);
            await preview(page).locator(".imageblock").getByRole("img", {name: "Gauge, close-up", exact: true}).waitFor();
            assert.equal(await panel.isVisible(), false);
            assertSaved("use the figure when a binary copy of the image is also available", expected, await save(page));

            await open(page, "paste-unrepresentable-figure-with-image-file", original, heading);
            await pasteOver(page, severalImages, "Two gauges", file);
            await panel.waitFor();
            await panel.getByRole("button", {name: "Cancel", exact: true}).click();
            await panel.waitFor({state: "hidden"});
            assertSaved("keep the image file workflow when HTML is ambiguous", original, await save(page));
        },
    }, {
        id: "send-a-mixed-clipboard-image-to-the-host-file-handler",
        async run(page) {
            await page.evaluate(async () => {
                const script = document.querySelector('link[rel="modulepreload"][href*="asciidoc-editor"]');
                const {mount} = await import(script.href);
                const host = document.createElement("div");
                host.id = "host-file-handler";
                host.style.cssText = "position: fixed; inset: 0; z-index: 10000; background: white";
                document.body.append(host);
                window.hostPasteEditor = mount(host, {
                    value: "= Host clipboard example\n\nRetain this note.\n",
                    onFile: file => {
                        window.hostPastedFile = [file.name, file.type];
                        return "image::uploaded-gauge.png[Uploaded through host]";
                    },
                });
            });
            const host = page.locator("#host-file-handler");
            const canvas = host.frameLocator(".preview > iframe");
            const paragraph = canvas.getByText("Retain this note.", {exact: true});
            await paragraph.click();
            assert.equal(await host.locator("textarea.source").isVisible(), false);
            await dispatchPaste(paragraph, linkedFigure, "Gauge position", {name: "gauge.png", mimeType: "image/png", base64: testPng});
            await canvas.getByRole("img", {name: "Uploaded through host", exact: true}).waitFor();
            assert.deepEqual(await page.evaluate(() => window.hostPastedFile), ["gauge.png", "image/png"]);
            const saved = await page.evaluate(() => window.hostPasteEditor.value());
            assert.match(saved, /Retain this note\.\n\nimage::uploaded-gauge\.png\[Uploaded through host\]/);
            assert.equal(await canvas.getByText("Gauge position", {exact: true}).count(), 0);
            await page.evaluate(() => {
                window.hostPasteEditor.destroy();
                document.getElementById("host-file-handler").remove();
            });
        },
    }, {
        id: "fall-back-for-unrepresentable-figures",
        async run(page) {
            const riskyTarget = `<figure><a href="javascript:alert(1)"><img src="${asset}" alt="Gauge miniature"></a><figcaption>Gauge miniature</figcaption></figure>`;
            const fallback = "The complete figure description.";
            for (const [index, fixture] of [severalImages, riskyTarget].entries()) {
                await open(page, `unrepresentable-figure-${index}`, original, heading);
                await pasteOver(page, fixture, fallback);
                await preview(page).getByText(fallback, {exact: true}).waitFor();
                assert.equal(await preview(page).locator(".imageblock").count(), 0);
                assertSaved("use clipboard plain text when the whole figure cannot be represented", bytes(body.replace(placeholder, fallback)), await save(page));
            }
        },
    }];
}
