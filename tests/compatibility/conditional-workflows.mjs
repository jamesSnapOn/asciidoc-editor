import assert from "node:assert/strict";

export function conditionalWorkflows({ open, preview, save, documentBytes, assertSaved, dragBetweenText, selectText, publishedPages }) {
    return [{
        id: "delete-a-guarded-block-from-its-rollover-action",
        async run(page) {
            const title = "Retire an optional step";
            const attributes = ":service:\n";
            const standalone = "ifdef::service[]\nRetire this *single* step.  \nendif::service[]\n\n";
            const group = "ifdef::service[]\nRetire this group step.  \n\nKeep this guarded procedure.\nendif::service[]\n";
            const before = "Keep the equipment record.\n\n";
            const after = "\nKeep the closing instructions.  \n";
            const bytes = text => documentBytes(title, attributes, text, "crlf");
            const original = bytes(before + standalone + group + after);
            const singleRemoved = bytes(before + group + after);
            const edited = bytes(before + group.replace("Retire this group step.  \n\n", "") + after);
            const canvas = preview(page);
            const remove = async (label) => {
                const block = canvas.getByText(label, { exact: true });
                await block.hover();
                await canvas.getByRole("button", { name: "Delete block", exact: true }).click();
                await block.waitFor({ state: "detached" });
            };
            await open(page, "remove-a-visible-guarded-block", original, title);
            await remove("Retire this single step.");
            assertSaved("delete the single block with its now-unused directives", singleRemoved, await save(page));
            await remove("Retire this group step.");
            assertSaved("retain the original directives for the surviving group", edited, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo only deletion of the grouped paragraph", singleRemoved, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            await open(page, "reopen-deleted-guarded-block", edited, title);
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Keep this guarded procedure\./);
                assert.doesNotMatch(text, /Retire this/);
            }
        },
    }, {
        id: "delete-one-conditional-line-from-a-paragraph",
        async run(page) {
            const title = "Remove one variant line";
            const attributes = ":technician:\n";
            const body = "Begin with the instructions. +\nifdef::technician[Insert the *calibration* tool.]\nContinue by inspecting the panel.  \n";
            const bytes = text => documentBytes(title, attributes, text, "crlf");
            const original = bytes(body);
            const edited = bytes(body.replace("ifdef::technician[Insert the *calibration* tool.]\n", ""));
            const canvas = preview(page);
            await open(page, "remove-one-guarded-line", original, title);
            await canvas.getByText("calibration", { exact: true }).waitFor();
            await page.getByRole("button", { name: "Content conditions…", exact: true }).click();
            await page.getByRole("region", { name: "Content conditions", exact: true })
                .getByRole("button", { name: "Delete conditional content", exact: true }).click();
            await canvas.getByText("calibration", { exact: true }).waitFor({ state: "detached" });
            assertSaved("the single guarded line and nothing else is removed", edited, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            await canvas.getByText("calibration", { exact: true }).waitFor();
            assertSaved("undo the complete conditional line deletion", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            await open(page, "reopen-removed-guarded-line", edited, title);
            assert.equal(await canvas.locator(".paragraph p br").count(), 1);
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Begin with the instructions\.[ \t]*\n[^\S\n]*Continue by inspecting the panel\./);
                assert.doesNotMatch(text, /calibration tool/i);
            }
        },
    }, {
        id: "reorder-two-adjacent-conditional-groups",
        async run(page) {
            const title = "Independent commissioning options";
            const before = "Check the safety equipment.\n\n";
            const service = "ifdef::service[]\nFirst *service* instruction.  \n\nSecond service instruction.\nendif::service[]\n";
            const exporter = "ifndef::skip-export[]\nExport the final *results*.\nendif::skip-export[]\n";
            const after = "\nFinish the commissioning checks.  \n";
            const bytes = text => documentBytes(title, ":skip-export:\n", text, "crlf");
            const original = bytes(before + service + "\n" + exporter + after);
            const moved = bytes(before + exporter + "\n" + service + after);
            const conditions = page.getByRole("button", { name: "Content conditions…", exact: true });
            const region = page.getByRole("region", { name: "Content conditions", exact: true });
            const variant = page.getByRole("form", { name: "Preview variant", exact: true });
            const canvas = preview(page);
            const exportText = canvas.getByText("Export the final results.", { exact: true });
            const serviceText = canvas.getByText("First service instruction.", { exact: true });
            const show = async (service, exporter) => {
                await page.getByRole("button", { name: "Preview variant…", exact: true }).click();
                await variant.getByLabel("service preview setting").selectOption(service ? "set" : "unset");
                await variant.getByLabel("skip-export preview setting").selectOption(exporter ? "unset" : "set");
                await variant.getByRole("button", { name: "Apply preview settings", exact: true }).click();
                await serviceText.waitFor({ state: service ? "visible" : "detached" });
                await exportText.waitFor({ state: exporter ? "visible" : "detached" });
            };
            await open(page, "two-conditions-before-reorder", original, title);
            await serviceText.waitFor({ state: "detached" });
            await exportText.waitFor({ state: "detached" });
            await conditions.click();
            await region.getByRole("listitem").filter({ hasText: /First.*service.*instruction/ })
                .getByRole("button", { name: "Move condition down", exact: true }).click();
            assertSaved("swap both directive pairs and the exact bodies", moved, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo both groups together", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            await open(page, "two-conditions-after-reorder", moved, title);
            await show(true, false);
            await show(false, true);
            await show(true, true);
            assert.deepEqual(await canvas.locator(".paragraph p").allTextContents(), [
                "Check the safety equipment.", "Export the final results.",
                "First service instruction.", "Second service instruction.", "Finish the commissioning checks.",
            ]);
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Export the final results\.[\s\S]*First service instruction\.[\s\S]*Second service instruction\./);
            }
        },
    }, {
        id: "delete-a-hidden-condition-and-its-content",
        async run(page) {
            const title = "Remove an optional procedure";
            const attributes = ":revision: 2\n";
            const prefix = "Keep the equipment accessible.\n\n";
            const group = "ifeval::[{revision} >= 3]\nSeries three *calibration*.  \n\nKeep the calibration card.\nendif::[]\n\n";
            const suffix = "Continue to close the panel.  \n";
            const bytes = text => documentBytes(title, attributes, text, "crlf");
            const original = bytes(prefix + group + suffix);
            const removed = bytes(prefix + suffix);
            const area = page.getByRole("region", { name: "Content conditions", exact: true });
            const button = page.getByRole("button", { name: "Content conditions…", exact: true });
            const canvas = preview(page);
            const optional = canvas.getByText("Series three calibration.", { exact: true });
            const variant = page.getByRole("form", { name: "Preview variant", exact: true });
            await open(page, "condition-before-delete", original, title);
            await optional.waitFor({ state: "detached" });
            await button.click();
            await area.getByRole("button", { name: "Delete conditional content", exact: true }).click();
            assertSaved("deleting the hidden group removes its directives and body", removed, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the entire delete", original, await save(page));
            await page.getByRole("button", { name: "Preview variant…", exact: true }).click();
            await variant.getByLabel("revision preview setting").selectOption("set");
            await variant.getByLabel("revision preview value").fill("3");
            await variant.getByRole("button", { name: "Apply preview settings", exact: true }).click();
            await optional.waitFor();
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            await optional.waitFor({ state: "detached" });
            await open(page, "condition-delete-reopened", removed, title);
            assert.deepEqual(await canvas.locator(".paragraph p").allTextContents(), [
                "Keep the equipment accessible.", "Continue to close the panel.",
            ]);
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Keep the equipment accessible\.[\s\S]*Continue to close the panel\./);
                assert.doesNotMatch(text, /Series three calibration|Keep the calibration card/);
            }
        },
    }, {
        id: "move-a-hidden-condition-with-all-its-blocks",
        async run(page) {
            const title = "Conditional commissioning sequence";
            const before = "Check the safety equipment.\n\n";
            const guarded = "ifdef::service[]\nOptional *calibration* step.  \n\nUse the supplied measuring tool.\nendif::service[]\n";
            const after = "Finish the commissioning checks.  \n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const original = bytes(before + guarded + "\n" + after);
            const moved = bytes(before + after + "\n" + guarded);
            const region = page.getByRole("region", { name: "Content conditions", exact: true });
            const conditions = page.getByRole("button", { name: "Content conditions…", exact: true });
            const choices = page.getByRole("form", { name: "Preview variant", exact: true });
            const showService = async () => {
                await page.getByRole("button", { name: "Preview variant…", exact: true }).click();
                await choices.getByLabel("service preview setting").selectOption("set");
                await choices.getByRole("button", { name: "Apply preview settings", exact: true }).click();
            };
            const canvas = preview(page);
            const optional = canvas.getByText("Optional calibration step.", { exact: true });
            await open(page, "condition-group-before-move", original, title);
            await optional.waitFor({ state: "detached" });
            await conditions.click();
            await region.getByRole("button", { name: "Move condition down", exact: true }).click();
            assertSaved("the two hidden blocks move with their original directives", moved, await save(page));
            await optional.waitFor({ state: "detached" });
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the entire hidden condition move", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            await open(page, "condition-group-after-move", moved, title);
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Finish the commissioning checks\./);
                assert.doesNotMatch(text, /Optional calibration step|supplied measuring tool/);
            }
            await showService();
            await optional.waitFor();
            assert.deepEqual(await canvas.locator(".paragraph p").allTextContents(), [
                "Check the safety equipment.", "Finish the commissioning checks.",
                "Optional calibration step.", "Use the supplied measuring tool.",
            ]);
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Finish the commissioning checks\.[\s\S]*Optional calibration step\.[\s\S]*Use the supplied measuring tool\./);
            }
            await conditions.click();
            await region.getByRole("button", { name: "Move condition up", exact: true }).click();
            assertSaved("restore the order while previewing the guarded content", original, await save(page));
        },
    }, {
        id: "move-an-entire-condition-with-its-block",
        async run(page) {
            const title = "Conditional installation steps";
            const attributes = ":technician:\n";
            const guarded = "ifdef::technician[]\n[.advanced]\nOptional *calibration* step.  \nendif::technician[]\n";
            const neighbor = "Continue with the inspection.  \n";
            const before = "Read the safety instructions.\n\n";
            const body = before + guarded + "\n" + neighbor;
            const bytes = text => documentBytes(title, attributes, text, "crlf");
            const moved = bytes(before + neighbor + "\n" + guarded);
            const canvas = preview(page);
            const optional = canvas.locator(".advanced p");
            const toolbar = page.getByRole("toolbar", {name: "This block", exact: true});
            await open(page, "move-conditional-block", bytes(body), title);
            await optional.locator("strong").click();
            await toolbar.getByText("Organize block", {exact: true}).click();
            await toolbar.getByRole("button", {name: "Move block down", exact: true}).click();
            assertSaved("move the exact condition and the styled paragraph together", moved, await save(page));
            const items = canvas.locator(".paragraph p");
            assert.equal((await items.allTextContents())[2], "Optional calibration step.");
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo movement of the complete condition", bytes(body), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-moved-conditional-block", moved, title);
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Continue with the inspection\.[\s\S]*Optional calibration step\./);
            }
            await page.getByRole("button", {name: "Preview variant…", exact: true}).click();
            const variants = page.getByRole("form", {name: "Preview variant", exact: true});
            await variants.getByLabel("technician preview setting").selectOption("unset");
            await variants.getByRole("button", {name: "Apply preview settings", exact: true}).click();
            await optional.waitFor({state: "detached"});
            await canvas.getByText("Continue with the inspection.", {exact: true}).waitFor();
            assertSaved("hide the moved branch without changing either paragraph", moved, await save(page));
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Continue with the inspection\./);
                assert.doesNotMatch(text, /Optional calibration step/);
            }
        },
    }, {
        id: "preview-and-edit-a-temporary-variant",
        async run(page) {
            const heading = "Equipment variants by delivery";
            const attributes = ":edition: customer\n:technician:\n";
            const body = 'ifeval::["{edition}" == "service"]\nService setup steps.\nendif::[]\n\nifdef::technician[]\nTechnician checklist.\nendif::[]\n\nKeep this paragraph.\n';
            const original = documentBytes(heading, attributes, body, "crlf");
            await open(page, "temporary-variant", original, heading);
            const canvas = preview(page);
            const service = canvas.getByText("Service setup steps.", { exact: true });
            const technician = canvas.getByText("Technician checklist.", { exact: true });
            const form = page.getByRole("form", { name: "Preview variant", exact: true });
            const openPicker = () => page.getByRole("button", { name: "Preview variant…", exact: true }).click();
            await technician.waitFor();
            await service.waitFor({ state: "detached" });
            await openPicker();
            await form.getByLabel("edition preview setting").selectOption("set");
            await form.getByLabel("edition preview value").fill("service");
            await form.getByLabel("technician preview setting").selectOption("unset");
            await form.getByRole("button", { name: "Apply preview settings" }).click();
            await service.waitFor();
            await technician.waitFor({ state: "detached" });
            assertSaved("choosing a preview variant preserves the document", original, await save(page));

            await service.click();
            await page.keyboard.press("End");
            await page.keyboard.insertText(" Check clearance.");
            await canvas.getByText("Service setup steps. Check clearance.", { exact: true }).waitFor();
            const edited = Buffer.from(original.toString().replace("Service setup steps.", "Service setup steps. Check clearance."));
            assertSaved("only the active branch changed", edited, await save(page));
            if (publishedPages) {
                const text = (await publishedPages(page)).join("\n");
                assert.match(text, /Service setup steps\. Check clearance\./);
                assert.doesNotMatch(text, /Technician checklist/);
            }
            await openPicker();
            assert.equal(await form.getByLabel("edition preview value").inputValue(), "service");
            await form.getByRole("button", { name: "Use document values", exact: true }).click();
            await technician.waitFor();
            await open(page, "temporary-variant-reopened", edited, heading);
            await technician.waitFor();
            await openPicker();
            await form.getByLabel("edition preview setting").selectOption("set");
            await form.getByLabel("edition preview value").fill("service");
            await form.getByRole("button", { name: "Apply preview settings", exact: true }).click();
            await canvas.getByText("Service setup steps. Check clearance.", { exact: true }).waitFor();
        },
    }, {
        id: "group-a-visible-condition-with-its-next-block",
        async run(page) {
            const heading = "Maintenance instructions";
            const intro = "Before.\n\n";
            const selected = "ifdef::service[]\nFirst step.\n\nSecond step.\nendif::service[]\n\n// reviewer\nLast step.\n";
            const after = "\nAfter.\n";
            const bytes = text => documentBytes(heading, ":service:\n", intro + text + after, "crlf");
            const before = bytes(selected);
            const grouped = bytes("ifdef::advanced[]\n" + selected + "endif::[]\n");
            await open(page, "group-existing-condition", before, heading);
            const canvas = preview(page);
            const first = canvas.getByText("First step.", {exact: true});
            const last = canvas.getByText("Last step.", {exact: true});
            const form = page.getByRole("form", {name: "Content condition", exact: true});
            await dragBetweenText(page, first, 3, last, 4);
            await page.getByRole("button", {name: "Condition on selected blocks…", exact: true}).click();
            await form.getByLabel("Attributes", {exact: true}).fill("advanced");
            await form.getByRole("button", {name: "Apply condition", exact: true}).click();
            await form.waitFor({state: "hidden"});
            await first.waitFor({state: "detached"});
            await last.waitFor({state: "detached"});
            assertSaved("include a complete existing condition and review note", grouped, await save(page));
            if (publishedPages) assert.doesNotMatch((await publishedPages(page)).join(" "), /step\./);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            await first.waitFor();
            assertSaved("restore the original conditional content", before, await save(page));
            await open(page, "reopen-group-condition", grouped, heading);
            assert.equal(await first.count(), 0);
            assert.equal(await last.count(), 0);
        },
    }, {
        id: "guard-selected-blocks-together",
        async run(page) {
            const heading = "Condition on a group";
            const attributes = ":edition:\n";
            const start = "Optional *calibration* steps.\n\n";
            const end = "Keep the meter at hand.\n";
            const body = `Before.\n\n${start}${end}\nAfter.\n`;
            const original = documentBytes(heading, attributes, body, "crlf");
            const expected = documentBytes(heading, attributes,
                body.replace(`${start}${end}`, `ifdef::technician[]\n${start}${end}endif::[]\n`), "crlf");
            await open(page, "condition-on-group", original, heading);
            const canvas = preview(page);
            const paragraphs = canvas.locator(".paragraph p");
            const form = page.getByRole("form", { name: "Content condition", exact: true });
            const first = paragraphs.filter({hasText: "Optional calibration steps."});
            const last = paragraphs.filter({hasText: "Keep the meter at hand."});
            await dragBetweenText(page, first.locator("strong"), 4, last, 8);
            await page.getByRole("button", { name: "Condition on selected blocks…", exact: true }).click();
            await form.getByLabel("Attributes", { exact: true }).fill("technician");
            await form.getByRole("button", { name: "Apply condition", exact: true }).click();
            await form.waitFor({state: "hidden"});
            await first.waitFor({state: "detached"});
            await last.waitFor({state: "detached"});
            assert.equal(await paragraphs.count(), 2);
            assertSaved("one condition owns both blocks and preserves CRLF", expected, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            await last.waitFor();
            assertSaved("undo the entire group condition", original, await save(page));
            await open(page, "condition-on-group-reopened", expected, heading);
            await page.getByRole("button", { name: "Content conditions…", exact: true }).click();
            await page.getByRole("region", { name: "Content conditions", exact: true })
                .getByRole("button", { name: /Optional.*calibration.*and 1 other block/ }).click();
            assert.equal(await form.getByLabel("Attributes", { exact: true }).inputValue(), "technician");
            await form.getByLabel("Attributes", { exact: true }).fill("edition");
            await form.getByRole("button", { name: "Apply condition", exact: true }).click();
            await last.waitFor();
            await first.locator("strong").waitFor();
            assertSaved("edit reopened condition on the complete group", Buffer.from(expected.toString().replace("ifdef::technician", "ifdef::edition")), await save(page));
        },
    }, {
        id: "author-comparison-condition",
        async run(page) {
            const heading = "Equipment variants by revision";
            const body = "Earlier paragraph.\n\nOptional assembly instructions.\n\nKeep this paragraph.\n";
            const original = documentBytes(heading, ":revision: 3\n", body, "crlf");
            const text = preview(page).getByText("Optional assembly instructions.", { exact: true });
            const form = page.getByRole("form", { name: "Content condition", exact: true });
            const openCondition = async () => {
                await text.click();
                await page.getByText("Organize block", { exact: true }).click();
                await page.getByRole("button", { name: "Content condition", exact: true }).click();
            };
            await open(page, "condition-comparison", original, heading);
            await openCondition();
            await form.getByLabel("Condition type", { exact: true }).selectOption("comparison");
            await form.getByLabel("Value type", { exact: true }).selectOption("number");
            await form.getByLabel("Left attribute", { exact: true }).fill("revision");
            await form.getByLabel("Comparison", { exact: true }).selectOption("ge");
            await form.getByLabel("Right value", { exact: true }).fill("3");
            await form.getByRole("button", { name: "Apply condition", exact: true }).click();
            await form.waitFor({ state: "hidden" });
            await text.waitFor();
            const expected = documentBytes(heading, ":revision: 3\n", body.replace(
                "Optional assembly instructions.\n", "ifeval::[{revision} >= 3]\nOptional assembly instructions.\nendif::[]\n",
            ), "crlf");
            const saved = await save(page);
            assertSaved("authored-comparison", expected, saved);

            await open(page, "condition-comparison-reopened", saved, heading);
            await openCondition();
            assert.equal(await form.getByLabel("Condition type", { exact: true }).inputValue(), "comparison");
            assert.equal(await form.getByLabel("Left attribute", { exact: true }).inputValue(), "revision");
            await form.getByLabel("Right value", { exact: true }).fill("4");
            await form.getByRole("button", { name: "Apply condition", exact: true }).click();
            await form.waitFor({ state: "hidden" });
            await text.waitFor({ state: "detached" });
            const hidden = Buffer.from(expected.toString().replace(">= 3", ">= 4"));
            assertSaved("false-comparison-stays-in-source", hidden, await save(page));

            await page.getByRole("button", { name: "Content conditions…", exact: true }).click();
            await page.getByRole("region", { name: "Content conditions", exact: true })
                .getByRole("button", { name: "Optional assembly instructions.", exact: true }).click();
            assert.equal(await form.getByLabel("Right value", { exact: true }).inputValue(), "4");
            await form.getByRole("button", { name: "Remove condition", exact: true }).click();
            await form.waitFor({ state: "hidden" });
            await text.waitFor();
            assertSaved("remove-comparison-keeps-block", original, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            await text.waitFor({ state: "detached" });
            assertSaved("undo-comparison-removal", hidden, await save(page));
        },
    }, {
        id: "author-single-line-condition",
        async run(page) {
            const heading = "Single-line assembly variant";
            const body = "Before.\n\nOptional *assembly* instructions.\n\nKeep this paragraph.\n";
            const original = documentBytes(heading, ":edition:\n", body, "crlf");
            const frame = preview(page);
            const paragraph = frame.locator("p").filter({ hasText: "Optional assembly instructions." });
            const form = page.getByRole("form", { name: "Content condition", exact: true });
            const button = page.getByRole("button", { name: "Apply condition", exact: true });
            const inspect = async () => {
                await page.getByRole("button", { name: "Content conditions…", exact: true }).click();
                await page.getByRole("region", { name: "Content conditions", exact: true })
                    .getByRole("button", { name: /Optional.*assembly.*instructions/ }).click();
            };
            const apply = async () => {
                await button.click();
                await form.waitFor({ state: "hidden" });
            };
            await open(page, "condition-single-line", original, heading);
            await paragraph.click();
            await page.getByText("Organize block", { exact: true }).click();
            await page.getByRole("button", { name: "Content condition", exact: true }).click();
            await form.getByLabel("Condition type", { exact: true }).selectOption("single-line");
            await form.getByLabel("Attributes", { exact: true }).fill("branch");
            await apply();
            await paragraph.waitFor({ state: "detached" });
            const hidden = documentBytes(heading, ":edition:\n", body.replace(
                "Optional *assembly* instructions.", "ifdef::branch[Optional *assembly* instructions.]",
            ), "crlf");
            assertSaved("authored-single-line-condition", hidden, await save(page));
            await open(page, "condition-single-line-reopened", hidden, heading);
            await inspect();
            assert.equal(await form.getByLabel("Condition type", { exact: true }).inputValue(), "single-line");
            assert.equal(await form.getByLabel("Attributes", { exact: true }).inputValue(), "branch");
            await form.getByLabel("Attributes", { exact: true }).fill("edition");
            await apply();
            await paragraph.waitFor();
            const visible = Buffer.from(hidden.toString().replace("ifdef::branch", "ifdef::edition"));
            assertSaved("reveal-single-line-condition", visible, await save(page));
            await inspect();
            await form.getByLabel("Condition type", { exact: true }).selectOption("presence");
            await apply();
            const editable = documentBytes(heading, ":edition:\n", body.replace(
                "Optional *assembly* instructions.\n",
                "ifdef::edition[]\nOptional *assembly* instructions.\nendif::[]\n",
            ), "crlf");
            assertSaved("make-single-line-body-editable", editable, await save(page));
            const formatted = paragraph.locator("strong", { hasText: "assembly" });
            await formatted.dblclick();
            await page.keyboard.insertText("setup");
            await frame.getByText("Optional setup instructions.", { exact: true }).waitFor();
            const edited = Buffer.from(editable.toString().replace("*assembly*", "*setup*"));
            assertSaved("edit-guarded-text-in-canvas", edited, await save(page));
        },
    }, {
        id: "edit-nested-conditions",
        async run(page) {
            const heading = "Nested assembly variants";
            const body = "Before.\n\nifdef::outer[]\nifdef::inner[]\nOptional assembly instructions.\nendif::inner[]\nendif::outer[]\n\nAfter.\n";
            const authored = documentBytes(heading, ":edition:\n", body);
            const text = preview(page).getByText("Optional assembly instructions.", { exact: true });
            const form = page.getByRole("form", { name: "Content condition", exact: true });
            const edit = async (target) => {
                await page.getByRole("button", { name: "Content conditions…", exact: true }).click();
                await page.getByRole("region", { name: "Content conditions", exact: true })
                    .getByRole("button", { name: new RegExp(`instructions\\. · ${target}, line`) }).click();
                assert.equal(await form.getByLabel("Attributes", { exact: true }).inputValue(), target);
                await form.getByLabel("Attributes", { exact: true }).fill("edition");
                await form.getByRole("button", { name: "Apply condition", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            await open(page, "condition-nested", authored, heading);
            await edit("inner");
            await text.waitFor({ state: "detached" });
            const inner = documentBytes(heading, ":edition:\n", body.replaceAll("::inner[]", "::edition[]"));
            const saved = await save(page);
            assertSaved("edit-nested-hidden-condition", inner, saved);
            await open(page, "condition-nested-reopened", saved, heading);
            await edit("outer");
            await text.waitFor();
            const both = Buffer.from(inner.toString().replaceAll("::outer[]", "::edition[]"));
            assertSaved("reveal-two-guarded-levels", both, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            await text.waitFor({ state: "detached" });
            assertSaved("undo-outer-guard-edit", inner, await save(page));
        },
    }, {
        id: "edit-condition-within-paragraph",
        async run(page) {
            const heading = "In-line assembly variants";
            const attributes = ":edition:\n";
            const body = "Before *notes*.\nifdef::missing[Inside *bold*.]\nAfter the note.\n\nOutside.\n";
            const authored = documentBytes(heading, attributes, body, "crlf");
            const frame = preview(page);
            const form = page.getByRole("form", { name: "Content condition", exact: true });
            const paragraph = frame.locator("p").filter({ hasText: "Before notes." });
            const inspect = async () => {
                await page.getByRole("button", { name: "Content conditions…", exact: true }).click();
                await page.getByRole("region", { name: "Content conditions", exact: true })
                    .getByRole("button", { name: /Inside.*bold/ }).click();
            };
            const apply = () => form.getByRole("button", { name: "Apply condition", exact: true }).click();
            await open(page, "condition-inside-paragraph", authored, heading);
            assert.match(await paragraph.innerText(), /Before notes\.\s+After the note\./);
            await inspect();
            assert.equal(await form.getByLabel("Condition type", { exact: true }).inputValue(), "single-line");
            await form.getByLabel("Condition type", { exact: true }).selectOption("presence");
            await apply();
            assert.match(await form.getByRole("alert").innerText(), /part of a paragraph/);
            await form.getByLabel("Condition type", { exact: true }).selectOption("single-line");
            await form.getByLabel("Attributes", { exact: true }).fill("edition");
            await apply();
            await form.waitFor({ state: "hidden" });
            await paragraph.locator("strong", { hasText: "bold" }).waitFor();
            assert.match(await paragraph.innerText(), /Before notes\.\s+Inside bold\.\s+After the note\./);
            const edited = documentBytes(heading, attributes, body.replace("ifdef::missing", "ifdef::edition"), "crlf");
            const saved = await save(page);
            assertSaved("authored-condition-inside-paragraph", edited, saved);
            await open(page, "condition-inside-paragraph-reopened", saved, heading);
            await inspect();
            await form.getByRole("button", { name: "Remove condition", exact: true }).click();
            await form.waitFor({ state: "hidden" });
            assert.match(await paragraph.innerText(), /Before notes\.\s+Inside bold\.\s+After the note\./);
            const plain = documentBytes(heading, attributes, body.replace("ifdef::missing[Inside *bold*.]", "Inside *bold*."), "crlf");
            assertSaved("remove-guard-keeps-surrounding-paragraph", plain, await save(page));
        },
    }, {
        id: "type-in-a-paragraph-with-inline-conditions",
        async run(page) {
            const heading = "In-line inspection variants";
            const attributes = ":edition:\n";
            const body = "Before *notes*.\nifdef::edition[Inside _check_.]\nifdef::missing[Keep this hidden.]\nAfter the note.\n\nOutside.\n";
            const original = documentBytes(heading, attributes, body, "crlf");
            await open(page, "conditional-text-edit", original, heading);
            const paragraph = preview(page).locator(".paragraph p").first();
            assert(await selectText(paragraph.locator("strong"), "notes", true), "text next to the guard should be editable");
            await page.keyboard.insertText("instructions");
            assert(await selectText(paragraph, "the note", true), "text after the hidden branch should be editable");
            await page.keyboard.insertText("the branch");
            const neighboring = body.replace("*notes*", "*instructions*").replace("After the note", "After the branch");
            const beforeGuard = documentBytes(heading, attributes, neighboring, "crlf");
            assertSaved("typing around a single-line conditional", beforeGuard, await save(page));

            await open(page, "conditional-text-reopened", beforeGuard, heading);
            assert(await selectText(paragraph.locator("em"), "check", true), "the active guarded text should be editable");
            await page.keyboard.insertText("review");
            const edited = documentBytes(heading, attributes, neighboring.replace("_check_", "_review_"), "crlf");
            assertSaved("typing in the active branch retains the directive", edited, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo replaces only the active branch text", beforeGuard, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("redo guarded text", edited, await save(page));
            await open(page, "conditional-text-final", edited, heading);
            assert.match(await paragraph.innerText(), /Before instructions\.\s+Inside review\.\s+After the branch\./);
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Before instructions\.\s+Inside review\.\s+After the branch\./);
                assert.doesNotMatch(printed, /Keep this hidden/);
            }
            await dragBetweenText(page, paragraph.locator("strong"), 0, paragraph.locator("em"), "review".length);
            await page.getByText("More text styles", { exact: true }).click();
            await page.getByRole("button", { name: "Clear formatting", exact: true }).click();
            const cleared = Buffer.from(edited.toString().replace("*instructions*", "instructions").replace("_review_", "review"));
            assertSaved("clear marks across an active guard while keeping its syntax", cleared, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo clearing formatting across the guard", edited, await save(page));
        },
    }, {
        id: "convert-nested-single-line-condition",
        async run(page) {
            const heading = "Variants within a hidden section";
            const body = "Before.\n\nifdef::parent[]\nifdef::child[Optional *assembly* instructions.]\nendif::parent[]\n\nAfter.\n";
            const attributes = ":edition:\n";
            const authored = documentBytes(heading, attributes, body, "crlf");
            const paragraph = preview(page).getByText("Optional assembly instructions.", { exact: true });
            const form = page.getByRole("form", { name: "Content condition", exact: true });
            const inspect = async (label) => {
                await page.getByRole("button", { name: "Content conditions…", exact: true }).click();
                await page.getByRole("region", { name: "Content conditions", exact: true })
                    .getByRole("button", { name: label }).click();
            };
            await open(page, "condition-inline-under-inactive-parent", authored, heading);
            await inspect(/Optional.*assembly.*instructions/);
            assert.equal(await form.getByLabel("Condition type", { exact: true }).inputValue(), "single-line");
            await form.getByLabel("Condition type", { exact: true }).selectOption("presence");
            await form.getByLabel("Attributes", { exact: true }).fill("edition");
            await form.getByRole("button", { name: "Apply condition", exact: true }).click();
            await form.waitFor({ state: "hidden" });
            await paragraph.waitFor({ state: "detached" });
            const converted = documentBytes(heading, attributes, body.replace(
                "ifdef::child[Optional *assembly* instructions.]\n",
                "ifdef::edition[]\nOptional *assembly* instructions.\nendif::[]\n",
            ), "crlf");
            const saved = await save(page);
            assertSaved("converting-child-keeps-parent", converted, saved);
            await open(page, "condition-nested-inline-converted", saved, heading);
            await inspect(/instructions\. · parent, line/);
            await form.getByLabel("Attributes", { exact: true }).fill("edition");
            await form.getByRole("button", { name: "Apply condition", exact: true }).click();
            await form.waitFor({ state: "hidden" });
            await paragraph.waitFor();
            assertSaved("activate-parent-after-child-conversion", Buffer.from(converted.toString().replaceAll("::parent[]", "::edition[]")), await save(page));
        },
    }, {
        id: "edit-group-comparison",
        async run(page) {
            const heading = "Service release notes";
            const body = "Before.\n\nifeval::[{revision} >= 3]\nFirst guidance.\n\nSecond guidance.\nendif::[]\n\nAfter.\n";
            const authored = documentBytes(heading, ":revision: 2\n", body);
            const frame = preview(page);
            const form = page.getByRole("form", { name: "Content condition", exact: true });
            const inspect = async () => {
                await page.getByRole("button", { name: "Content conditions…", exact: true }).click();
                await page.getByRole("region", { name: "Content conditions", exact: true })
                    .getByRole("button", { name: "First guidance. and 1 other block", exact: true }).click();
            };
            await open(page, "condition-group", authored, heading);
            await frame.getByText("First guidance.", { exact: true }).waitFor({ state: "detached" });
            await inspect();
            await form.getByLabel("Right value", { exact: true }).fill("2");
            await form.getByRole("button", { name: "Apply condition", exact: true }).click();
            await form.waitFor({ state: "hidden" });
            await frame.getByText("First guidance.", { exact: true }).waitFor();
            await frame.getByText("Second guidance.", { exact: true }).waitFor();
            const expected = documentBytes(heading, ":revision: 2\n", body.replace(">= 3", ">= 2"));
            const saved = await save(page);
            assertSaved("change-only-group-guard", expected, saved);
            await open(page, "condition-group-reopened", saved, heading);
            await inspect();
            await form.getByRole("button", { name: "Remove condition", exact: true }).click();
            await form.waitFor({ state: "hidden" });
            const plain = documentBytes(heading, ":revision: 2\n", body.replace(
                /ifeval::[^\n]*\n|endif::\[\]\n/g, "",
            ));
            assertSaved("remove-group-guard-keeps-both-blocks", plain, await save(page));
        },
    }, {
        id: "edit-text-and-boolean-conditions",
        async run(page) {
            const heading = "Release approval";
            const attributes = ":audience: public\n:approved: true\n";
            const body = "Before.\n\nifeval::[\"{audience}\" == \"internal\"]\nInternal instructions.\nendif::[]\n\nifeval::[{approved} == false]\nApproved instructions.\nendif::[]\n\nAfter.\n";
            const authored = documentBytes(heading, attributes, body);
            const frame = preview(page);
            const form = page.getByRole("form", { name: "Content condition", exact: true });
            const inspect = async (label) => {
                await page.getByRole("button", { name: "Content conditions…", exact: true }).click();
                await page.getByRole("region", { name: "Content conditions", exact: true })
                    .getByRole("button", { name: label, exact: true }).click();
            };
            const apply = async () => {
                await form.getByRole("button", { name: "Apply condition", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            };
            await open(page, "condition-text-and-bool", authored, heading);
            await inspect("Internal instructions.");
            assert.equal(await form.getByLabel("Value type", { exact: true }).inputValue(), "text");
            await form.getByLabel("Right value", { exact: true }).fill("public");
            await apply();
            await frame.getByText("Internal instructions.", { exact: true }).waitFor();
            await inspect("Approved instructions.");
            assert.equal(await form.getByLabel("Value type", { exact: true }).inputValue(), "boolean");
            await form.getByLabel("Right value", { exact: true }).selectOption("true");
            await apply();
            await frame.getByText("Approved instructions.", { exact: true }).waitFor();
            const expected = documentBytes(heading, attributes, body
                .replace('== "internal"', '== "public"').replace("== false", "== true"));
            const saved = await save(page);
            assertSaved("text-and-boolean-comparisons", expected, saved);
            await open(page, "condition-text-bool-reopened", saved, heading);
            await frame.getByText("Approved instructions.", { exact: true }).waitFor();
            await frame.getByText("Internal instructions.", { exact: true }).waitFor();
        },
    }];
}
