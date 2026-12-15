import assert from "node:assert/strict";
import {extractPdfText} from "./pdf-text.mjs";
import {execFileSync} from "node:child_process";

const title = "Measure the sample";
const attributes = ":stem: latexmath\n";
const inlineExpression = String.raw`\frac{a}{b}`;
const displayExpression = "sqrt(4) = 2";
const body = `Measure *length* at stem:[${inlineExpression}] and check _units_.\n\n.Ratio\n[asciimath.text-center]\n++++\n${displayExpression}\n++++\n\nRetain this note.\n`;
const endpoint = "**/api/math-preview";

function formulas(canvas) {
    return {
        inline: canvas.locator('[data-edit-inline-macro][aria-label="Equation"]'),
        display: canvas.locator(".stemblock[data-edit-equation]"),
    };
}

async function editInline(page, host, text, next) {
    await host.press("Alt+Enter");
    const form = page.getByRole("form", {name: "Edit inline element", exact: true});
    const expression = form.getByRole("textbox", {name: "Equation", exact: true});
    assert.equal(await expression.inputValue(), text);
    await expression.fill(next);
    await form.getByRole("button", {name: "Apply inline changes", exact: true}).click();
    await form.waitFor({state: "hidden"});
}

async function verifyGraphic(host, layout, expression) {
    const image = host.locator(`img[data-math-preview="${layout}"]`);
    await image.waitFor();
    assert.equal(await image.getAttribute("alt"), expression);
    const dimensions = await image.evaluate(img => [img.naturalWidth, img.naturalHeight]);
    assert(dimensions.every(size => size > 1));
    const url = await image.getAttribute("src");
    const svg = Buffer.from(url.replace("data:image/svg+xml;base64,", ""), "base64").toString();
    assert.match(svg, /^<svg\b/);
    assert.match(svg, /<path\b/);
    return url;
}

export function mathCanvasWorkflows({open, preview, save, assertSaved, documentBytes, publishedPdf, enabled}) {
    const bytes = text => documentBytes(title, attributes, text, "crlf");
    if (!enabled) return [{
        id: "keep-equation-notation-without-a-mathematical-profile",
        async run(page) {
            let requests = 0;
            page.on("request", (request) => {
                if (new URL(request.url()).pathname === "/api/math-preview") requests++;
            });
            await open(page, "equations-without-profile", bytes(body), title);
            const canvas = preview(page);
            const {inline, display} = formulas(canvas);
            await inline.waitFor();
            assert((await inline.innerText()).includes(inlineExpression));
            assert((await display.innerText()).includes(displayExpression));
            const next = String.raw`\frac{x}{y}`;
            await editInline(page, inline, inlineExpression, next);
            assert((await inline.innerText()).includes(next));
            const displayForm = page.getByRole("form", {name: "Edit equation", exact: true});
            await display.press("Alt+Enter");
            assert.equal(await displayForm.getByLabel("Expression", {exact: true}).inputValue(), displayExpression);
            await displayForm.getByRole("button", {name: "Cancel", exact: true}).click();
            assertSaved("editable equation notation is retained without a configured publisher", bytes(body.replace(inlineExpression, next)), await save(page));
            assert.equal(await canvas.locator("img[data-math-preview]").count(), 0);
            assert.equal(requests, 0);
        },
    }];
    return [{
        id: "typeset-inline-and-displayed-equations-in-rich-text",
        async run(page) {
            const original = bytes(body);
            const nextInline = String.raw`\frac{x}{y}`;
            const nextDisplay = "sqrt(9) = 3";
            const revised = bytes(body.replace(inlineExpression, nextInline).replace(displayExpression, nextDisplay));
            await open(page, "typeset-equations-draft", original, title);
            const canvas = preview(page);
            const {inline, display} = formulas(canvas);
            const firstInline = await verifyGraphic(inline, "inline", inlineExpression);
            const firstDisplay = await verifyGraphic(display, "display", displayExpression);
            assert.notEqual(firstInline, firstDisplay);
            assert(!(await inline.innerText()).includes(inlineExpression));
            assert(!(await display.innerText()).includes(displayExpression));
            await display.getByText("Ratio", {exact: true}).waitFor();
            assertSaved("show graphics without changing authored notation", original, await save(page));
            await editInline(page, inline, inlineExpression, nextInline);
            assert.notEqual(await verifyGraphic(inline, "inline", nextInline), firstInline);
            await display.press("Alt+Enter");
            const form = page.getByRole("form", {name: "Edit equation", exact: true});
            const expression = form.getByLabel("Expression", {exact: true});
            assert.equal(await expression.inputValue(), displayExpression);
            await expression.fill(nextDisplay);
            await form.getByRole("button", {name: "Apply equation changes", exact: true}).click();
            assert.notEqual(await verifyGraphic(display, "display", nextDisplay), firstDisplay);
            assertSaved("edit both typeset equations through their visual controls", revised, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assert.equal(await verifyGraphic(display, "display", displayExpression), firstDisplay);
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await verifyGraphic(display, "display", nextDisplay);
            await open(page, "typeset-equations-reopened", revised, title);
            await verifyGraphic(display, "display", nextDisplay);
            await verifyGraphic(inline, "inline", nextInline);
            const paragraph = inline.locator("..");
            assert.equal(await paragraph.locator("strong").textContent(), "length");
            assert.equal(await paragraph.locator("em").textContent(), "units");
            assert(await paragraph.evaluate(element => element.isContentEditable));
            assertSaved("reopen the same source with both mathematical graphics", revised, await save(page));

            const pdf = await publishedPdf(page);
            const text = extractPdfText(pdf);
            assert.match(text, /Measure length at\s+and check units\.[\s\S]*Ratio[\s\S]*Retain this note\./);
            assert.doesNotMatch(text, /frac|sqrt/);
            const svg = execFileSync(process.env.PDFTOCAIRO ?? "pdftocairo", ["-svg", "-", "-"], {input: pdf, encoding: "utf8"});
            assert(svg.split("</defs>")[1]?.match(/<path\b/g)?.length >= 5, "published equations are vector geometry");
        },
    }, {
        id: "retain-readable-math-and-ignore-a-stale-graphic",
        async run(page) {
            const next = String.raw`\frac{x}{y}`;
            const unavailable = String.raw`\frac{m}{n}`;
            let release;
            const held = new Promise(resolve => { release = resolve; });
            await page.route(endpoint, async (route) => {
                const request = route.request().postDataJSON();
                if (request.source === unavailable) {
                    return route.fulfill({status: 503, json: {error: "Equation rendering unavailable"}});
                }
                if (request.source !== inlineExpression) return route.continue();
                await held;
                await route.continue();
            });
            const {inline} = formulas(preview(page));
            try {
                await Promise.all([
                    page.waitForRequest(request => new URL(request.url()).pathname === "/api/math-preview"
                        && request.postDataJSON().source === inlineExpression, {timeout: 10000}),
                    open(page, "equations-with-late-graphic", bytes(body), title),
                ]);
                assert((await inline.innerText()).includes(inlineExpression));
                await editInline(page, inline, inlineExpression, next);
                const now = await verifyGraphic(inline, "inline", next);
                const oldRequest = page.waitForResponse(response => new URL(response.url()).pathname === "/api/math-preview"
                    && response.request().postDataJSON().source === inlineExpression);
                release();
                assert((await oldRequest).ok());
                assert.equal(await verifyGraphic(inline, "inline", next), now);
            } finally {
                release();
            }
            assertSaved("an older equation response cannot replace the edited formula", bytes(body.replace(inlineExpression, next)), await save(page));
            const failure = page.waitForResponse(response => new URL(response.url()).pathname === "/api/math-preview"
                && response.request().postDataJSON().source === unavailable);
            await editInline(page, inline, next, unavailable);
            assert.equal((await failure).status(), 503);
            assert((await inline.innerText()).includes(unavailable));
            assert.equal(await inline.locator("img[data-math-preview]").count(), 0);
            await inline.press("Alt+Enter");
            const form = page.getByRole("form", {name: "Edit inline element", exact: true});
            assert.equal(await form.getByRole("textbox", {name: "Equation", exact: true}).inputValue(), unavailable);
            await form.getByRole("button", {name: "Cancel", exact: true}).click();
            assertSaved("an unavailable graphic leaves readable and editable notation", bytes(body.replace(inlineExpression, unavailable)), await save(page));
        },
    }];
}
