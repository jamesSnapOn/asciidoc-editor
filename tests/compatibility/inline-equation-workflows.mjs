import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {extractPdfText} from "./pdf-text.mjs";
import { execFileSync } from "node:child_process";

export function inlineEquationWorkflows({ open, preview, save, selectText, assertSaved, publishedPdf }) {
    return [{
        id: "author-inline-equation-and-edit-neighboring-prose",
        async run(page) {
            const heading = "Measure the sample";
            const body = "Measure *length* at quantity and check _units_.\n\n.Ratio\n[asciimath]\n++++\nsqrt(4) = 2\n++++\n\nRetain this note.\n";
            const original = `= ${heading}\n\n${body}`;
            const inserted = original.replace(`${heading}\n`, `${heading}\n:stem:\n`)
                .replace("quantity", "asciimath:[a < b]");
            const edited = inserted.replace("asciimath:[a < b]", String.raw`latexmath:[\frac{a}{b}]`);
            const frame = preview(page);
            const paragraph = frame.locator(".paragraph p").filter({ hasText: "Measure length" });
            const equation = frame.locator('[data-edit-inline-macro][aria-label="Equation"]');
            const create = page.getByRole("form", { name: "Insert inline element", exact: true });
            const edit = page.getByRole("form", { name: "Edit inline element", exact: true });
            const expression = (form) => form.getByRole("textbox", { name: "Equation", exact: true });
            const notation = (form) => form.getByRole("combobox", { name: "Notation", exact: true });
            const hidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);

            await open(page, "inline-equation-draft", Buffer.from(original), heading);
            await hidden();
            assert.equal(await selectText(paragraph, "quantity", true), true);
            await chooseCommand(page, "insert", "Insert inline element…");
            await create.getByRole("combobox", { name: "Element type", exact: true }).selectOption({ label: "Equation" });
            await expression(create).fill("a < b");
            await notation(create).selectOption({ label: "AsciiMath" });
            await create.getByRole("button", { name: "Insert", exact: true }).click();
            await equation.waitFor();
            assert.equal(await equation.textContent(), String.raw`\$a < b\$`);
            assertSaved("inline-equation-inserted", Buffer.from(inserted), await save(page));

            await equation.hover();
            await frame.getByRole("button", { name: "Edit inline element", exact: true }).click();
            assert.equal(await expression(edit).inputValue(), "a < b");
            assert.equal(await notation(edit).inputValue(), "asciimath");
            await expression(edit).fill("discarded");
            await expression(edit).press("Escape");
            await edit.waitFor({ state: "hidden" });
            assertSaved("inline-equation-cancelled", Buffer.from(inserted), await save(page));

            await equation.press("Alt+Enter");
            await notation(edit).selectOption({ label: "LaTeX" });
            await expression(edit).fill(String.raw`\frac{a}{b}`);
            await edit.getByRole("button", { name: "Apply inline changes", exact: true }).click();
            assert.equal(await equation.textContent(), String.raw`\(\frac{a}{b}\)`);
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assert.equal(await equation.textContent(), String.raw`\$a < b\$`);
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            const saved = await save(page);
            assertSaved("inline-equation-edited", Buffer.from(edited), saved);

            await open(page, "inline-equation-reopened", saved, heading);
            await hidden();
            assert.equal(await equation.textContent(), String.raw`\(\frac{a}{b}\)`);
            assert.equal(await paragraph.locator("strong").textContent(), "length");
            assert.equal(await paragraph.locator("em").textContent(), "units");
            assert.equal(await selectText(paragraph, " at", false), true);
            await page.keyboard.press("ArrowLeft");
            await page.keyboard.press("ArrowRight");
            await page.keyboard.insertText(" precisely");
            assert.equal(await selectText(paragraph, " and check", false), true);
            await page.keyboard.press("ArrowLeft");
            await page.keyboard.press("ArrowRight");
            await page.keyboard.insertText(" both");
            assertSaved("inline-equation-neighbors-edited", Buffer.from(edited.replace(" at ", " at precisely ")
                .replace(" and check ", " and check both ")), await save(page));
            await hidden();
            if (process.env.VERIFY_MATH_PDF === "1") {
                const [pdf] = await Promise.all([
                    page.waitForResponse((response) => new URL(response.url()).pathname === "/api/pdf-preview"
                        && response.request().method() === "POST", { timeout: 60000 }),
                    page.getByRole("button", { name: "PDF preview", exact: true }).click(),
                ]);
                assert.equal(pdf.status(), 200, pdf.ok() ? "" : await pdf.text());
                const bytes = await pdf.body();
                const text = extractPdfText(bytes);
                assert.match(text, /Measure length at precisely\s+and check both units\./);
                assert.match(text, /Retain this note\./);
                assert.doesNotMatch(text, /frac|sqrt/);
                const canvas = execFileSync(process.env.PDFTOCAIRO ?? "pdftocairo", ["-svg", "-", "-"], {
                    input: bytes, encoding: "utf8",
                }).split("</defs>")[1];
                assert.ok(canvas?.match(/<path\b/g)?.length >= 5, "both formulas should add vector paths to the page");
                await hidden();
            }
        },
    }, {
        id: "build-and-revise-equations-without-typing-notation",
        async run(page) {
            const heading = "Calibration";
            const initial = "= Calibration\n\nMeasure the ratio here.\n\nNext instruction.\n";
            await open(page, "visual-equations", Buffer.from(initial), heading);
            const canvas = preview(page);
            const paragraph = canvas.getByText("Measure the ratio here.", {exact: true});
            assert(await selectText(paragraph, "ratio", true));
            const button = name => page.getByRole("button", {name, exact: true});
            const select = (name, label) => page.getByRole("combobox", {name, exact: true}).selectOption({label});
            const input = name => page.getByRole("textbox", {name, exact: true});
            const sample = page.locator(".equation-sample math");
            await chooseCommand(page, "insert", "Insert inline element…");
            await select("Element type", "Equation");
            await select("Notation", "LaTeX");
            await button("Build visually").click();
            await select("Expression type", "Fraction");
            await input("Numerator").fill("x");
            await select("Denominator type", "Square root");
            await input("Under the root").fill("2");
            assert.equal(await sample.locator("mfrac msqrt").textContent(), "2");
            await button("Insert").click();
            const expected = initial.replace("= Calibration\n", "= Calibration\n:stem:\n")
                .replace("the ratio here.", String.raw`the latexmath:[\frac{x}{\sqrt{2}}] here.`);
            assertSaved("insert a nested visual fraction", Buffer.from(expected), await save(page));
            const inline = canvas.locator('[data-edit-inline-macro][aria-label="Equation"]');
            await inline.press("Alt+Enter");
            await button("Build visually").click();
            assert.equal(await input("Under the root").inputValue(), "2");
            await input("Under the root").fill("3");
            await input("Under the root").press("Escape");
            assertSaved("cancel a change inside a fraction", Buffer.from(expected), await save(page));
            await canvas.getByText("Next instruction.", {exact: true}).click();
            await chooseCommand(page, "insert", "Insert equation…");
            await select("Notation","AsciiMath");
            await button("Build visually").click();
            await select("Expression type","Power");
            await input("Base").fill("v");
            await input("Exponent").fill("2");
            assert.equal(await sample.locator("msup").textContent(),"v2");
            await page.getByRole("form",{name:"Insert equation",exact:true})
                .getByRole("button",{name:"Insert equation",exact:true}).click();
            const display = canvas.locator(".stemblock");
            await display.waitFor();
            const withPower = await save(page);
            assert.match(withPower.toString(), /\n\(v\)\^\(2\)\n/);
            await open(page,"visual-equations-reopened",withPower,heading);
            await display.press("Alt+Enter");
            await button("Build visually").click();
            assert.equal(await input("Base").inputValue(), "v");
            await input("Exponent").fill("3");
            await button("Apply equation changes").click();
            const updated = Buffer.from(withPower.toString().replace("(v)^(2)", "(v)^(3)"));
            assertSaved("edit just the displayed exponent", updated, await save(page));
            await page.getByTitle("Undo (ctrl+Z)",{exact:true}).click();
            assertSaved("undo visual exponent edit", withPower, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)",{exact:true}).click();
            assertSaved("redo visual exponent edit", updated, await save(page));
            if (process.env.VERIFY_MATH_PDF === "1") {
                await inline.locator('img[data-math-preview="inline"]').waitFor();
                await display.locator('img[data-math-preview="display"]').waitFor();
                const bytes = await publishedPdf(page);
                const text = extractPdfText(bytes);
                assert.doesNotMatch(text,/sqrt|frac|\(v\)\^/);
                assert.match(text,/Measure the\s+here\./);
            }
        },
    }];
}
