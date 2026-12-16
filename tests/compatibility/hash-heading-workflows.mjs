import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {extractPdfText} from "./pdf-text.mjs";

export function hashHeadingWorkflows({open, save, assertSaved, preview, selectText, publishedPdf, pdfLinkReport}) {
    return [
        { id: "edit-and-move-imported-hash-headings", run: auditHashHeadings },
        { id: "keep-incoming-links-when-editing-an-implicit-heading", run: retainHeadingDestination },
        { id: "author-deep-section-levels", run: authorDeepHeadings },
    ];

    async function retainHeadingDestination(page) {
        const title = "Equipment reference";
        const canvas = preview(page);
        const heading = canvas.locator("h2#_original_settings");
        const link = canvas.getByRole("link", {name: "Read the settings", exact: true});
        for (const [markup, revised] of [
            ["== Original settings", "== Revised settings [[_original_settings]]"],
            ["##\tOriginal settings\t##", "##\tRevised settings [[_original_settings]]\t##"],
        ]) {
            const body = `= ${title}\n\nSee <<_original_settings,Read the settings>>.\n\n${markup}\n\nKeep this note.\n`;
            const bytes = text => Buffer.from(text.replaceAll("\n", "\r\n"));
            const original = bytes(body);
            const updated = bytes(body.replace(markup, revised));
            await open(page, "revise-implicit-heading", original, title);
            assert(await selectText(heading, "Original settings", true));
            await page.keyboard.insertText("Revised settings");
            await heading.getByText("Revised settings", {exact: true}).waitFor();
            assertSaved("typing keeps the existing destination address in the selected heading", updated, await save(page));
            assert.equal(await link.getAttribute("href"), "#_original_settings");
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("Undo restores the original implicit heading spelling", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-implicit-heading", updated, title);
            await heading.getByText("Revised settings", {exact: true}).waitFor();
            if (publishedPdf) assert(pdfLinkReport(await publishedPdf(page)).links.some(([, id]) => id === "_original_settings"));
        }
    }

    async function auditHashHeadings(page) {
        const heading = "Gauge handbook";
        const revisedHeading = "Installation handbook";
        const preamble = "Read <<inspection,the gauge chapter>> and <<wiring,the wiring note>> before continuing.\n\n";
        const first = "##\t*Gauge* setup [[inspection]]\t##\n\nThis paragraph stays with its heading.\n\n### Verify the wiring [[wiring]] ###\n\nKeep this nested note.\n";
        const second = "[#separate]\n== Independent note\n\nThis paragraph keeps its original syntax.\n";
        const bytes = (title, firstBlock, secondBlock) => Buffer.from(
            `#  ${title} #\n:toc:\n\n${preamble}${firstBlock}\n${secondBlock}`.replaceAll("\n", "\r\n"),
        );
        const original = bytes(heading, first, second);
        await open(page, "import-hash-headings", original, heading);
        const canvas = preview(page);
        const title = canvas.getByRole("heading", { level: 1, name: heading, exact: true });
        const section = canvas.locator("h2#inspection");
        await section.getByText("Gauge", {exact: true}).waitFor();
        assert(await selectText(title, heading, true), "the hash document title is editable in the canvas");
        await page.keyboard.insertText(revisedHeading);
        const revisedTitle = bytes(revisedHeading, first, second);
        assertSaved("typing in a hash document title keeps its marker and padding", revisedTitle, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the document title edit", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        assertSaved("redo the document title edit", revisedTitle, await save(page));

        assert(await selectText(section, "setup", true), "the hash section title is editable in the canvas");
        await page.keyboard.insertText("verification");
        const revisedFirst = first.replace("*Gauge* setup", "*Gauge* verification");
        const revised = bytes(revisedHeading, revisedFirst, second);
        await canvas.getByRole("link", { name: "Gauge verification", exact: true }).waitFor();
        assert(await section.evaluate(heading => {
            const document = heading.ownerDocument;
            const selection = document.getSelection();
            if (document.activeElement !== heading || !selection?.isCollapsed || !heading.contains(selection.focusNode)) {
                return false;
            }
            const before = document.createRange();
            before.selectNodeContents(heading);
            before.setEnd(selection.focusNode, selection.focusOffset);
            return before.toString() === "Gauge verification";
        }), "updating the contents keeps the active caret in the edited heading");
        assertSaved("keep hash markers, tabs, inline marks and adjacent bodies", revised, await save(page));
        assert.equal(await canvas.getByRole("link", { name: "the gauge chapter", exact: true }).getAttribute("href"), "#inspection");
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the section title edit alone", revisedTitle, await save(page));

        await open(page, "reopen-hash-title-edits", revised, revisedHeading);
        assert(await selectText(section, "verification", false));
        await page.getByRole("button", { name: "Move section down", exact: true }).click();
        const reordered = bytes(revisedHeading, second, revisedFirst);
        assertSaved("move the hash section and child as a subtree", reordered, await save(page));
        assert.equal(await canvas.getByRole("link", { name: "the gauge chapter", exact: true }).getAttribute("href"), "#inspection");
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo moving the hash section", revised, await save(page));

        await open(page, "relevel-reordered-hash-heading", reordered, revisedHeading);
        const child = canvas.getByRole("heading", { level: 3, name: "Verify the wiring", exact: true });
        await child.click();
        await chooseCommand(page, "style", { title: "Heading (== in AsciiDoc)" });
        const promotedFirst = revisedFirst.replace("### Verify the wiring [[wiring]] ###", "## Verify the wiring [[wiring]] ##");
        const promoted = bytes(revisedHeading, second, promotedFirst);
        assertSaved("the H1 button promotes the hash title, both markers and its anchor", promoted, await save(page));
        await canvas.locator("h2#wiring").waitFor();
        assert.equal(await canvas.getByRole("link", { name: "the wiring note", exact: true }).getAttribute("href"), "#wiring");
        assert.equal(await canvas.locator(".sect1").filter({has: section}).locator("#wiring").count(), 0);
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the entire hash heading promotion", reordered, await save(page));
        await child.waitFor();

        await section.click();
        await chooseCommand(page, "style", { title: "Heading (==== in AsciiDoc)" });
        await page.getByText("This level would change the heading hierarchy or a link target.", { exact: true }).waitFor();
        assertSaved("refuse a depth that would detach the existing child", reordered, await save(page));

        await open(page, "publish-releveled-hash-heading", promoted, revisedHeading);
        await canvas.locator("h2#wiring").waitFor();
        if (publishedPdf) {
            const pdf = await publishedPdf(page);
            const text = extractPdfText(pdf);
            assert.match(text, /Installation handbook/);
            assert.match(text, /Independent note[\s\S]*Gauge verification[\s\S]*Verify the wiring/);
            const names = new Set(pdfLinkReport(pdf).links.map(([, name]) => name));
            assert(names.has("inspection") && names.has("wiring"));
        }
    }

    async function authorDeepHeadings(page) {
        const heading = "Equipment assembly";
        const body = "== Assembly\n\n=== Parts\n\n==== Mounting\n\nBracket seating\n\nVerify the torque\n";
        const bytes = (source) => Buffer.from(`= ${heading}\n\n${source}`.replaceAll("\n", "\r\n"));
        const original = bytes(body);
        const fourth = body.replace("Bracket seating", "===== Bracket seating");
        const fifth = fourth.replace("Verify the torque", "====== Verify the torque");
        await open(page, "author-deep-section-levels", original, heading);
        const canvas = preview(page);
        await canvas.getByText("Bracket seating", { exact: true }).click();
        await chooseCommand(page, "style", { title: "Heading (===== in AsciiDoc)" });
        await canvas.getByRole("heading", { level: 5, name: "Bracket seating", exact: true }).waitFor();
        assertSaved("the H4 control authors a fourth-level section", bytes(fourth), await save(page));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the fourth-level section", original, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        assertSaved("redo the fourth-level section", bytes(fourth), await save(page));

        await canvas.getByText("Verify the torque", { exact: true }).click();
        await chooseCommand(page, "style", { title: "Heading (====== in AsciiDoc)" });
        await canvas.getByRole("heading", { level: 6, name: "Verify the torque", exact: true }).waitFor();
        const saved = await save(page);
        assertSaved("the H5 control authors the deepest legal section", bytes(fifth), saved);
        await open(page, "reopen-deep-section-levels", saved, heading);
        await canvas.locator(".sect1 .sect2 .sect3 .sect4 .sect5 h6").filter({hasText: /^Verify the torque$/}).waitFor();
        if (publishedPdf) {
            const text = extractPdfText(await publishedPdf(page));
            assert.match(text, /Assembly[\s\S]*Parts[\s\S]*Mounting[\s\S]*Bracket seating[\s\S]*Verify the torque/);
        }
    }
}
