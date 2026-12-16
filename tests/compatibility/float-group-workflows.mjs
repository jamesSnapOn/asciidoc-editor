import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";

export function floatGroupWorkflows({open, save, assertSaved, documentBytes, preview, testPng, dragBetweenText}) {
    return [
        { id: "group-selected-floated-figure", run: (page) => auditGrouping(page, "right", true) },
        { id: "group-floated-figure-with-next-block", run: (page) => auditGrouping(page, "left", false) },
    ];

    async function auditGrouping(page, side, select) {
        const heading = `Group a ${side}-floated figure`;
        const lead = "Begin with this introductory sentence.";
        const figure = `[#gauge.inspection]\n.Gauge position\nimage::data:image/png;base64,${testPng}[Gauge,176,208,float=${side}]`;
        const note = "Read the gauge before recording the result.";
        const next = "Keep this next paragraph outside the group.";
        const selected = [select ? lead : null, figure, note].filter(Boolean).join("\n\n");
        const document = (body) => documentBytes(heading, "", body, "crlf");
        const original = document(`${selected}\n\n${next}\n`);
        const expected = document(`[.float-group]\n--\n${selected}\n--\n\n${next}\n`);
        await open(page, "ungrouped-floating-figure", original, heading);
        const canvas = preview(page);
        const image = canvas.getByRole("img", { name: "Gauge", exact: true });
        const body = canvas.getByText(note, { exact: true });
        const outside = canvas.getByText(next, { exact: true });
        const group = canvas.locator(".openblock.float-group");

        const verifyLayout = async (grouped) => {
            const imageRect = await image.evaluate((img) => img.getBoundingClientRect().toJSON());
            const noteRect = await leadingWords(body);
            const outsideRect = await leadingWords(outside);
            assert(imageRect.width >= 170 && imageRect.height >= 120, "the figure is tall enough to reach both following paragraphs");
            assert(noteRect.top < imageRect.bottom, "the paragraph wraps beside the floated figure");
            assert(side === "right" ? noteRect.right < imageRect.left : noteRect.left > imageRect.right);
            if (grouped) {
                assert(outsideRect.top >= imageRect.bottom, "the next paragraph starts below the float");
            } else {
                assert(outsideRect.top < imageRect.bottom, "the ungrouped float reaches the next paragraph");
            }
        };

        await verifyLayout(false);
        if (select) {
            await dragBetweenText(page, canvas.getByText(lead, { exact: true }), 0, body, note.length);
            await chooseCommand(page, "document", "Group selected floats");
        } else {
            await image.click();
            await page.getByRole("button", { name: "Group with next block", exact: true }).click();
        }
        await group.locator("#gauge.inspection").waitFor();
        await group.getByText(note, { exact: true }).waitFor();
        if (select) await group.getByText(lead, { exact: true }).waitFor();
        assert.equal(await group.getByText(next, { exact: true }).count(), 0);
        await verifyLayout(true);
        const authored = await save(page);
        assertSaved("wrap only the chosen blocks and keep the following paragraph", expected, authored);

        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the complete float-group edit", original, await save(page));
        await group.waitFor({ state: "detached" });
        await verifyLayout(false);

        await open(page, "reopen-float-group", authored, heading);
        await verifyLayout(true);
        await body.click();
        await page.getByText("Organize container", { exact: true }).click();
        await page.getByRole("button", { name: "Remove wrapper", exact: true }).click();
        await group.waitFor({ state: "detached" });
        assertSaved("remove just the float group wrapper", original, await save(page));
        await verifyLayout(false);
    }
}

const leadingWords = (paragraph) => paragraph.evaluate((p) => {
    const text = p.ownerDocument.createTreeWalker(p, NodeFilter.SHOW_TEXT).nextNode();
    const range = p.ownerDocument.createRange();
    range.setStart(text, 0);
    range.setEnd(text, 10);
    return range.getBoundingClientRect().toJSON();
});
