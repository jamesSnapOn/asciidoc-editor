import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";

const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="48" height="36" onload="document.documentElement.setAttribute('data-svg-script','ran')">
<rect x="2" y="2" width="44" height="32" fill="#128f74"/>
</svg>`;
const initialFallback = "safe preview.png";
const nextFallback = "alternate-preview.png";
const title = "SVG inspection";
const attributes = ":imagesdir: assets\n";
const body = `[[gas-flow]]\n.Gas flow\nimage::graphics/broken.svg[Flow view,48,36,opts="noopener,interactive",fallback="${initialFallback}",role=diagram]\n\nimage::graphics/live.svg[Working SVG,48,36,opts=interactive,fallback=unused.png]\n\nKeep this note.\n`;

async function supplyAssets(page, testPng) {
    let healthyFallbacks = 0;
    await page.route("**/assets/graphics/broken.svg", route => route.fulfill({
        contentType: "image/svg+xml", body: "This response is not SVG",
    }));
    await page.route("**/assets/graphics/live*.svg", route => route.fulfill({
        contentType: "image/svg+xml", body: svg,
    }));
    const png = Buffer.from(testPng, "base64");
    const fallback = route => route.fulfill({ contentType: "image/png", body: png });
    await page.route("**/assets/safe%20preview.png", fallback);
    await page.route("**/assets/alternate-preview.png", fallback);
    await page.route("**/assets/unused.png", fallback);
    await page.route("**/assets/unused-draft.png", route => {
        healthyFallbacks++;
        return fallback(route);
    });
    return () => healthyFallbacks;
}

async function checkFallback(page, image, target) {
    const displayed = image.and(page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe").locator(`img[src$="${target}"]`));
    await displayed.waitFor();
    // The URL changes before it decodes. Wait for the raster itself to be ready.
    await displayed.evaluate(img => img.decode());
    assert.equal(await displayed.evaluate(img => img.naturalWidth), 8);
}

async function editFigure(page, canvas, image, fallback) {
    await image.hover();
    await canvas.getByRole("button", {name: "Edit image", exact: true}).click();
    const form = page.getByRole("form", {name: "Edit image", exact: true});
    assert.equal(await form.getByLabel("Image URL or path", {exact: true}).inputValue(), "graphics/broken.svg");
    assert.equal(await form.getByLabel("Description", {exact: true}).inputValue(), "Flow view");
    await form.getByText("SVG display", {exact: true}).click();
    assert.equal(await form.getByLabel("SVG display mode", {exact: true}).inputValue(), "interactive");
    assert.equal(await form.getByLabel("Fallback image URL or path", {exact: true}).inputValue(), fallback);
    return form;
}

export function svgFallbackWorkflows({open, preview, save, assertSaved, documentBytes, testPng, publishedPdf, composed}) {
    const cases = [{
        id: "show-and-edit-a-failed-svg-through-its-fallback",
        async run(page) {
            const healthyFallbacks = await supplyAssets(page, testPng);
            const draft = body.replace("graphics/live.svg", "graphics/live-draft.svg").replace("unused.png", "unused-draft.png");
            const original = documentBytes(title, attributes, draft, "crlf");
            const updated = documentBytes(title, attributes, draft.replace(initialFallback, nextFallback), "crlf");
            await open(page, "svg-fallback", original, title);
            const canvas = preview(page);
            const fallback = canvas.locator(".imageblock").getByRole("img", {name: "Flow view"});
            const primary = canvas.locator(".imageblock").getByRole("img", {name: "Working SVG"});
            await checkFallback(page, fallback, "safe%20preview.png");
            await primary.evaluate(img => img.decode());
            assert((await primary.getAttribute("src")).endsWith("assets/graphics/live-draft.svg"));
            assert.equal(healthyFallbacks(), 0);
            assert.equal(await canvas.locator(".imageblock object, .imageblock svg").count(), 0);
            assert(await primary.evaluate(img => !img.ownerDocument.documentElement.hasAttribute("data-svg-script")));
            await canvas.getByText("Figure 1. Gas flow", {exact: true}).waitFor();
            const initialForm = await editFigure(page, canvas, fallback, initialFallback);
            await initialForm.getByRole("button", {name: "Cancel", exact: true}).click();
            assertSaved("opening fallback properties leaves the SVG target, options, alt, and bytes intact", original, await save(page));
            const form = await editFigure(page, canvas, fallback, initialFallback);
            await form.getByLabel("Fallback image URL or path", {exact: true}).fill(nextFallback);
            await form.getByRole("button", { name: "Apply image changes", exact: true }).click();
            await checkFallback(page, fallback, nextFallback);
            assertSaved("only the authored fallback setting changes", updated, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            await checkFallback(page, fallback, "safe%20preview.png");
            assertSaved("undo restores the prior fallback without changing the registered SVG", original, await save(page));
            await open(page, "svg-fallback-reopened", updated, title);
            await checkFallback(page, fallback, nextFallback);
            const reopened = await editFigure(page, canvas, fallback, nextFallback);
            await reopened.getByRole("button", {name: "Cancel", exact: true}).click();
            assertSaved("reopen the figure and its fallback properties", updated, await save(page));
        },
    }];
    if (publishedPdf) cases.push({
        id: "publish-the-primary-svg-with-an-authored-fallback",
        async run(page) {
            const data = `data:image/svg+xml;base64,${Buffer.from(svg).toString("base64")}`;
            const fallback = `data:image/png;base64,${testPng}`;
            const source = documentBytes("Publish the vector fixture", "",
                `.Gas flow\nimage::${data}[Flow view,48,36,opts=interactive,fallback="${fallback}"]\n\nKeep this note.\n`);
            await open(page, "publish-primary-svg", source, "Publish the vector fixture");
            const picture = preview(page).locator(".imageblock").getByRole("img", {name: "Flow view"});
            await picture.evaluate(img => img.decode());
            assert.equal(await picture.getAttribute("src"), data);
            assertSaved("publishing keeps both asset registrations untouched", source, await save(page));
            const pdf = await publishedPdf(page);
            const text = execFileSync(process.env.PDFTOTEXT ?? "pdftotext", ["-layout", "-", "-"], {input: pdf, encoding: "utf8"});
            assert.match(text, /Figure 1\. Gas flow[\s\S]*Keep this note\./);
            if (process.env.PDF_GEOMETRY_PYTHON) {
                const script = `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
vector = False
fallback = False
for page in pdf.pages:
    for operands, operator in page.get_contents().operations:
        if operator in (b'rg', b'scn') and len(operands) == 3:
            vector |= all(abs(float(a) - b / 255.0) < .01 for a, b in zip(operands, (18, 143, 116)))
    for link in page.get('/Resources', {}).get('/XObject', {}).values():
        asset = link.get_object()
        fallback |= asset.get('/Subtype') == '/Image' and (asset.get('/Width'), asset.get('/Height')) == (8, 6)
print(json.dumps(dict(vector=vector, fallback=fallback)))
`;
                assert.deepEqual(JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", script], {input: pdf, encoding: "utf8"})),
                    {vector: true, fallback: false});
            }
        },
    });
    // Serve tests/fixtures/svg-fallback/manual.adoc for the optional assembled project check.
    if (composed) cases.push({
        id: "keep-svg-inert-in-the-assembled-project-canvas",
        async run(page) {
            await supplyAssets(page, testPng);
            const canvas = preview(page);
            await canvas.getByRole("heading", {name: title, exact: true}).waitFor();
            const assemble = page.getByRole("button", {name: "Show included references", exact: true, pressed: true});
            const references = page.getByRole("button", {
              name: "Show included references",
              exact: true, pressed: false,
            });
            if (await references.isVisible()) await references.click();
            await assemble.click();
            await references.waitFor();
            await canvas.getByText("This paragraph came from the included topic.", {exact: true}).waitFor();
            assert.equal(await canvas.locator(".imageblock object, .imageblock svg").count(), 0);
            const first = canvas.locator(".imageblock").getByRole("img", {name: "Flow view"});
            await checkFallback(page, first, "safe%20preview.png");
            const primary = canvas.locator(".imageblock").getByRole("img", {name: "Working SVG"});
            await primary.evaluate(img => img.decode());
            assert(await primary.evaluate(img => !img.ownerDocument.documentElement.hasAttribute("data-svg-script")));
            const included = canvas.locator(".imageblock").getByRole("img", {name: "Included flow"});
            await checkFallback(page, included, nextFallback);
            assert.equal(await canvas.locator(".imageblock object, .imageblock svg").count(), 0);
        },
    });
    return cases;
}
