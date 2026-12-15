import assert from "node:assert/strict";

export function partIntroductionWorkflows({open, save, assertSaved, documentBytes, preview, publishedPages}) {
    return [{
        id: "part-introduction-without-source",
        async run(page) {
            const title = "Field handbook";
            const attrs = ":doctype: book\n";
            const body = "= Preparation\n\n[#intro.field]\nRead the *preparation* notes.\n\n== Inspection\n\nInspect the equipment.\n\n= Practice\n\n[.crew]\n--\nBrief the crew.\n\n* Share the plan\n* Record the result\n--\n\n== Workshop\n\nFollow the sequence.\n";
            const original = documentBytes(title, attrs, body, "crlf");
            const paragraphBody = body.replace("Read the", "[partintro]\nRead the");
            const paragraphOnly = documentBytes(title, attrs, paragraphBody, "crlf");
            const changed = documentBytes(title, attrs, paragraphBody.replace("[.crew]\n--", "[.crew]\n[partintro]\n--"), "crlf");
            await open(page, "part-introduction", original, title);
            const canvas = preview(page);
            const paragraph = canvas.getByText("Read the preparation notes.", { exact: true });
            const containerText = canvas.getByText("Brief the crew.", { exact: true });
            const paragraphForm = page.getByRole("form", { name: "Paragraph properties", exact: true });
            const containerForm = page.getByRole("form", { name: "Container style", exact: true });
            const paragraphStyle = paragraphForm.getByLabel("Paragraph style", { exact: true });
            const containerStyle = containerForm.getByLabel("Container type", { exact: true });
            const openParagraphStyle = async (target) => {
                await target.click();
                await page.getByRole("button", { name: "Paragraph properties", exact: true }).click();
            };
            const openContainerStyle = async () => {
                await containerText.click();
                await page.getByRole("button", { name: "Container style", exact: true }).click();
            };
            const before = publishedPages ? await publishedPages(page) : null;
            await openParagraphStyle(canvas.getByText("Inspect the equipment.", { exact: true }));
            assert(!(await paragraphStyle.locator("option").allTextContents()).includes("Part introduction"));
            await page.keyboard.press("Escape");
            await openParagraphStyle(paragraph);
            await paragraphStyle.selectOption({ label: "Part introduction" });
            await paragraphForm.getByRole("button", { name: "Apply paragraph properties", exact: true }).click();
            await paragraphForm.waitFor({ state: "hidden" });
            assertSaved("mark the part's sole leading paragraph without rewriting its prose", paragraphOnly, await save(page));
            await openContainerStyle();
            await containerStyle.selectOption({ label: "Part introduction" });
            await containerForm.getByRole("button", { name: "Apply container style", exact: true }).click();
            await containerForm.waitFor({ state: "hidden" });
            assertSaved("mark an open block introduction without changing its wrapper or children", changed, await save(page));
            if (publishedPages) {
                const after = await publishedPages(page);
                assert.deepEqual(after, before);
                assert.match(after.join("\n"), /Preparation[\s\S]*Read the preparation notes\.[\s\S]*Inspection[\s\S]*Practice[\s\S]*Brief the crew\.[\s\S]*Share the plan[\s\S]*Workshop/);
            }
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo an explicit open-block introduction", paragraphOnly, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("redo an explicit open-block introduction", changed, await save(page));
            await open(page, "part-introduction-reopened", changed, title);
            assert(await paragraph.evaluate(element => element.isContentEditable));
            assert(await containerText.evaluate(element => element.isContentEditable));
            await openParagraphStyle(paragraph);
            assert.equal(await paragraphStyle.inputValue(), "part-introduction");
            await paragraphStyle.selectOption({ label: "Ordinary" });
            await paragraphForm.getByRole("button", { name: "Apply paragraph properties", exact: true }).click();
            await paragraphForm.waitFor({ state: "hidden" });
            await openContainerStyle();
            assert.equal(await containerStyle.inputValue(), "Part introduction");
            await containerStyle.selectOption({ label: "Open block" });
            await containerForm.getByRole("button", { name: "Apply container style", exact: true }).click();
            await containerForm.waitFor({ state: "hidden" });
            assertSaved("restore both automatically inferred introductions after reopen", original, await save(page));

            const multiple = documentBytes(title, attrs, body.replace("== Inspection", "Second opening paragraph.\n\n== Inspection"), "crlf");
            await open(page, "part-introduction-multiple-blocks", multiple, title);
            await openParagraphStyle(paragraph);
            assert(!(await paragraphStyle.locator("option").allTextContents()).includes("Part introduction"));
            await page.keyboard.press("Escape");
            assertSaved("keep both implicitly grouped introductory paragraphs", multiple, await save(page));
        },
    }];
}
