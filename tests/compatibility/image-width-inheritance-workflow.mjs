import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";
import {fileURLToPath} from "node:url";

const widthScript = fileURLToPath(new URL("../pdf_image_width.py", import.meta.url));

export function imageWidthInheritanceWorkflows({open, save, assertSaved, documentBytes, preview, publishedPdf, testPng, enabled}) {
    if (!enabled) return [];

    return [{
        id: "inherit-image-width-from-pdf-theme",
        async run(page) {
            const heading = "Inherit a figure’s print width";
            const template = "Inherited Image Width";
            const attrs = ":pdf-theme: inherited-image-width-theme.yml\n:pdf-themesdir: _themes\n";
            const body = `image::data:image/png;base64,${testPng}[Gauge,80,60,role=detail]\n\nRetain this note.\n`;
            const document = (attributes, text) => documentBytes(heading, attributes, text, "crlf");
            const original = document("", body);
            const withTemplate = document(attrs, body);
            const withOverride = document(attrs, body.replace("role=detail", "role=detail,pdfwidth=198pt"));
            const frame = preview(page);
            const image = frame.getByRole("img", { name: "Gauge", exact: true });
            const form = page.getByRole("form", { name: "Edit image", exact: true });
            const width = form.getByLabel("PDF width", { exact: true });
            const unit = form.getByLabel("PDF width unit", { exact: true });
            const settings = page.getByRole("form", { name: "Document settings", exact: true });
            const templatePicker = settings.getByRole("combobox", { name: "Template", exact: true });
            const openSettings = () => chooseCommand(page, "document", "Document settings");
            const editImage = async () => {
                await image.hover();
                await frame.getByRole("button", { name: "Edit image", exact: true }).click();
                await form.getByText("Size, alignment, and caption", { exact: true }).click();
            };
            const screenSize = async () => {
                await image.waitFor();
                const {width, height} = await image.boundingBox();
                assert.deepEqual({width, height}, {width: 80, height: 60});
            };
            const applyImage = async () => {
                await form.getByRole("button", { name: "Apply image changes", exact: true }).click();
                await form.waitFor({state: "hidden"});
                await screenSize();
            };
            const expectPoints = async (label, points) => {
                const pdf = await publishedPdf(page);
                const actual = Number(execFileSync(process.env.PDF_GEOMETRY_PYTHON ?? "python3", [widthScript], {
                    input: pdf, encoding: "utf8",
                }));
                assert(Math.abs(actual - points) < 0.1, `${label} expected ${points} pt, saw ${actual} pt`);
            };

            await open(page, "inherited-print-width", original, heading);
            await openSettings();
            await templatePicker.selectOption({label: template});
            await settings.getByRole("button", { name: "Apply settings", exact: true }).click();
            await settings.waitFor({state: "hidden"});
            await screenSize();
            assertSaved("inherited width is not authored into image source", withTemplate, await save(page));
            await expectPoints("selected child theme inherits its parent width", 144);

            await editImage();
            assert.equal(await width.inputValue(), "");
            await unit.selectOption("pt");
            await width.fill("198");
            await applyImage();
            const overridden = await save(page);
            assertSaved("explicit print width overrides the inherited width", withOverride, overridden);

            await open(page, "reopened-print-width-override", overridden, heading);
            await screenSize();
            await editImage();
            assert.equal(await width.inputValue(), "198");
            assert.equal(await unit.inputValue(), "pt");
            await form.getByRole("button", { name: "Cancel", exact: true }).click();
            await expectPoints("reopened override takes priority", 198);

            await editImage();
            await width.fill("");
            await applyImage();
            const reset = await save(page);
            assertSaved("reset restores the template without changing other image attributes", withTemplate, reset);

            await open(page, "reopened-inherited-print-width", reset, heading);
            await openSettings();
            assert.equal(await templatePicker.locator("option:checked").textContent(), template);
            await settings.getByRole("button", { name: "Cancel", exact: true }).click();
            await screenSize();
            await editImage();
            assert.equal(await width.inputValue(), "");
            await form.getByRole("button", { name: "Cancel", exact: true }).click();
            await expectPoints("reopened reset again uses the parent theme width", 144);
            assertSaved("reopen retains inheritance and neighboring source", withTemplate, await save(page));
        },
    }];
}
