import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";

export function retargetBlockWorkflows({open, save, assertSaved, documentBytes, preview, testPng, publishedPdf, pdfLinkReport}) {
    const figure = `[[meter]]\n.Gauge position\nimage::data:image/png;base64,${testPng}[Gauge,80,60]\n\n`;
    const remainder = "<<<\n\n[[inspection]]\n== Inspection\n\nKeep this inspection note.\n";
    return [
        { id: "delete-figure-and-retarget-incoming-links", run: retargetFigure },
        { id: "protect-figure-with-unmapped-incoming-link", run: protectUnmappedFigure },
        { id: "delete-standalone-and-attached-tables-and-redirect-links", run: retargetTable },
        { id: "delete-nested-table-and-retarget-incoming-links", run: retargetNestedTable },
        { id: "delete-table-rows-and-redirect-surviving-links", run: retargetTableRows },
        { id: "duplicate-an-anchored-psv-row-and-retarget-only-the-copy", run: duplicateAnchoredPsvRow },
        { id: "duplicate-an-anchored-psv-span-group-and-retarget-its-copy", run: duplicateAnchoredPsvSpanGroup },
        { id: "use-a-block-anchor-when-deleting-a-referenced-table-row", run: retargetTableToParagraph },
        { id: "retarget-structured-incoming-links-when-deleting-a-table-row", run: retargetStructuredTableLinks },
        { id: "retarget-a-caption-link-when-deleting-another-table-row", run: retargetTableCaption },
        { id: "retarget-links-in-other-table-cells", run: retargetLinksInOtherTableCells },
        { id: "retarget-a-dsv-cell-link-with-an-escaped-destination", run: retargetEscapedDsvCellLinks },
        { id: "retarget-a-table-row-link-to-a-named-paragraph", run: retargetTableRowToParagraph },
        { id: "protect-nested-table-with-unmapped-incoming-link", run: (page) => retargetNestedTable(page, true) },
        { id: "protect-nested-table-with-shared-owning-line", run: protectNestedTableWithSharedOwningLine },
    ];

    async function openDeletion(page, image, organized = true) {
        await image.click();
        if (organized) {
            await page.getByText("Organize block", { exact: true }).click();
            await page.getByRole("button", { name: "Delete image", exact: true }).click();
        } else {
            await page.getByRole("button", { name: "Remove", exact: true }).click();
        }
        const panel = page.getByRole("form", { name: "Delete image", exact: true });
        await panel.waitFor();
        const destination = panel.getByLabel("New link destination", { exact: true });
        const confirm = panel.getByRole("button", { name: "Delete image and move links", exact: true });
        assert(await confirm.isDisabled());
        return {panel, destination, confirm};
    }

    async function retargetFigure(page) {
        const heading = "Equipment layout revision";
        const intro = "See <<meter,*the retired gauge*>>, xref:meter[_gauge instructions_], and link:#meter[the picture,title=Gauge note].\n\n";
        const original = documentBytes(heading, "", intro + figure + remainder, "crlf");
        await open(page, "atomic-figure-retarget", original, heading);
        const canvas = preview(page);
        const image = canvas.getByRole("img", { name: "Gauge", exact: true });
        const first = await openDeletion(page, image, false);
        await first.destination.selectOption({ label: "Inspection" });
        await first.destination.press("Escape");
        await first.panel.waitFor({ state: "hidden" });
        assertSaved("cancelled deletion retains both the figure and its references", original, await save(page));

        const deletion = await openDeletion(page, image);
        await deletion.destination.selectOption({ label: "Inspection" });
        await deletion.confirm.click();
        await deletion.panel.waitFor({ state: "hidden" });
        await image.waitFor({ state: "detached" });
        const redirected = intro.replace("<<meter,", "<<inspection,").replace("xref:meter[", "xref:inspection[")
            .replace("link:#meter[", "link:#inspection[");
        const expected = documentBytes(heading, "", redirected + remainder, "crlf");
        assertSaved("redirect the three links and remove the figure in one edit", expected, await save(page));
        for (const label of ["the retired gauge", "gauge instructions", "the picture"]) {
            assert.equal(await canvas.getByRole("link", { name: label, exact: true }).getAttribute("href"), "#inspection");
        }
        await canvas.getByRole("link", { name: "the retired gauge", exact: true }).locator("strong").waitFor();
        await canvas.getByRole("link", { name: "gauge instructions", exact: true }).locator("em").waitFor();
        assert.equal(await canvas.getByRole("link", { name: "the picture", exact: true }).getAttribute("title"), "Gauge note");
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the entire reference and figure change", original, await save(page));

        await open(page, "reopen-atomic-figure-retarget", expected, heading);
        assert.equal(await image.count(), 0);
        assert.equal(await canvas.getByRole("link", { name: "the retired gauge", exact: true }).getAttribute("href"), "#inspection");
        if (publishedPdf) {
            const {links, urls} = pdfLinkReport(await publishedPdf(page));
            assert.deepEqual(links.filter(([, target]) => target === "inspection"), [[0, "inspection", 1], [0, "inspection", 1]]);
            assert(!links.some(([, target]) => target === "meter"));
            assert(urls.includes("#inspection"));
            assert(!urls.includes("#meter"));
        }
    }

    async function protectUnmappedFigure(page) {
        const heading = "Unmapped figure reference";
        const intro = "See <<meter,the gauge>>.\n\n++++\n<a href=\"#meter\">A passthrough link</a>\n++++\n\n";
        const original = documentBytes(heading, "", intro + figure + remainder, "crlf");
        await open(page, "protect-unmapped-figure-reference", original, heading);
        const canvas = preview(page);
        const raw = canvas.getByRole("link", { name: "A passthrough link", exact: true });
        assert.equal(await raw.getAttribute("href"), "#meter");
        const image = canvas.getByRole("img", { name: "Gauge", exact: true });
        const deletion = await openDeletion(page, image);
        await deletion.destination.selectOption({ label: "Inspection" });
        await deletion.confirm.click();
        await deletion.panel.getByRole("alert").waitFor();
        await deletion.destination.press("Escape");
        await deletion.panel.waitFor({ state: "hidden" });
        assertSaved("unsafe reference mapping keeps the entire document intact", original, await save(page));
        await image.waitFor();
        assert.equal(await raw.getAttribute("href"), "#meter");
        assert.equal(await canvas.getByRole("link", { name: "the gauge", exact: true }).getAttribute("href"), "#meter");
    }

    async function duplicateAnchoredPsvRow(page) {
        const title = "Duplicate a procedure row with linked bookmarks";
        const row = '| anchor:inspection[Inspection detail] *Bolt*. <<washer,_see washer_>> and link:#inspection[self].  \n| [[washer,Washer detail]] Washer. xref:inspection[check bolt] and xref:washer[]. https://example.invalid/parts#inspection[External].\n';
        const copy = '| anchor:inspection-copy-2[Inspection detail] *Bolt*. <<washer-copy,_see washer_>> and link:#inspection-copy-2[self].  \n| [[washer-copy,Washer detail]] Washer. xref:inspection-copy-2[check bolt] and xref:washer-copy[]. https://example.invalid/parts#inspection[External].\n';
        const body = `[[inspection-copy]]\n== Existing bookmark\n\nRead xref:inspection[_original bolt_] and xref:washer[original washer].  \n\n[%header,cols="2,1"]\n|===\n| Procedure | Notes\n\n${row}| Keep xref:inspection[original row].\n| Keep <<washer,original detail>>.\n|===\n\nKeep this paragraph.  \n`;
        const bytes = (source) => documentBytes(title, "", source, "crlf");
        const original = bytes(body);
        const expected = bytes(body.replace(row, row + copy));
        await open(page, "duplicate-anchored-psv-row", original, title);
        const canvas = preview(page);
        const rows = canvas.locator("table.tableblock > tbody > tr");
        await rows.first().locator("td").first().click();
        await page.getByRole("button", {name: "Duplicate row", exact: true}).click();
        await rows.nth(1).locator("#inspection-copy-2").waitFor({state: "attached"});
        assert(await rows.nth(1).locator("td").first().evaluate((element) => element.contains(element.ownerDocument.activeElement)));
        assertSaved("rewrite the duplicate anchors and its mapped links only", expected, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the entire anchored row copy", original, await save(page));
        await open(page, "reopen-anchored-psv-row-copy", expected, title);
        await rows.nth(1).locator("#washer-copy").waitFor({state: "attached"});
        for (const [label, before, copied] of [
            ["see washer", "#washer", "#washer-copy"],
            ["self", "#inspection", "#inspection-copy-2"],
            ["check bolt", "#inspection", "#inspection-copy-2"],
            ["Washer detail", "#washer", "#washer-copy"],
            ["External", "https://example.invalid/parts#inspection", "https://example.invalid/parts#inspection"],
        ]) {
            assert.equal(await rows.first().getByRole("link", {name: label, exact: true}).getAttribute("href"), before);
            assert.equal(await rows.nth(1).getByRole("link", {name: label, exact: true}).getAttribute("href"), copied);
        }
        assert.equal(await canvas.getByRole("link", {name: "original bolt", exact: true}).getAttribute("href"), "#inspection");
        assert.equal(await canvas.getByRole("link", {name: "original detail", exact: true}).getAttribute("href"), "#washer");
        if (publishedPdf) {
            const pdf = await publishedPdf(page);
            const {links, urls} = pdfLinkReport(pdf);
            for (const [id, occurrences] of [["inspection", 3], ["inspection-copy-2", 1], ["washer", 5], ["washer-copy", 3]]) {
                assert.deepEqual(links.filter(([, target]) => target === id), Array.from({length: occurrences}, () => [0, id, 0]));
            }
            assert(urls.includes("#inspection"));
            assert(urls.includes("#inspection-copy-2"));
            assert.equal(urls.filter((url) => url === "https://example.invalid/parts#inspection").length, 2);
            const tops = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io
import json
import sys
from pypdf import PdfReader

named = PdfReader(io.BytesIO(sys.stdin.buffer.read())).named_destinations
keys = ("inspection", "inspection-copy-2", "washer", "washer-copy")
print(json.dumps({key: named[key].top for key in keys}))
`], {input: pdf, encoding: "utf8"}));
            assert(tops.inspection > tops["inspection-copy-2"]);
            assert(tops.washer > tops["washer-copy"]);
        }
        const unmapped = bytes(body.replace("link:#inspection[self]", 'pass:[<a href="#inspection">Raw link</a>]'));
        await open(page, "guard-an-unmapped-link-in-the-anchored-row-copy", unmapped, title);
        await rows.first().locator("td").first().click();
        await page.getByRole("button", {name: "Duplicate row", exact: true}).click();
        await page.getByText("A link in the copied row could not be redirected safely.", {exact: true}).waitFor();
        assertSaved("keep the entire row when the copied self-link has no source mapping", unmapped, await save(page));
    }

    async function duplicateAnchoredPsvSpanGroup(page) {
        const title = "Duplicate a spanned procedure with linked bookmarks";
        const group = '.2+^| anchor:frame[Frame detail] *Frame*. <<clamp,inspect clamp>> | Technician | Opening  \n.2+| [[clamp,Clamp detail]] *Clamp*. xref:frame[inspect frame] | Middle\n| Signed | Finish  \n';
        const copy = '.2+^| anchor:frame-copy[Frame detail] *Frame*. <<clamp-copy,inspect clamp>> | Technician | Opening  \n.2+| [[clamp-copy,Clamp detail]] *Clamp*. xref:frame-copy[inspect frame] | Middle\n| Signed | Finish  \n';
        const body = "xref:frame[original frame] and xref:clamp[original clamp].\n\n"
            + '[%header%footer,cols="2,1,1"]\n|===\n| Stage | Owner | Status\n\n'
            + group + "\n| End | Sign | Review\n|===\n";
        const bytes = (source) => documentBytes(title, "", source, "crlf");
        const original = bytes(body);
        const expected = bytes(body.replace(group, group + copy));
        await open(page, "duplicate-anchored-psv-span-group", original, title);
        const canvas = preview(page);
        const finishes = canvas.getByRole("cell", {name: "Finish", exact: true});
        await finishes.first().click();
        await page.getByRole("button", {name: "Duplicate spanned rows", exact: true}).click();
        await canvas.locator("#clamp-copy").waitFor({state: "attached"});
        assert(await finishes.nth(1).evaluate((element) => element.contains(element.ownerDocument.activeElement)));
        assertSaved("duplicate the complete connected group and its source-owned references", expected, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the entire anchored rowspan group copy", original, await save(page));
        await open(page, "reopen-anchored-psv-span-group", expected, title);
        for (const [label, target] of [["inspect clamp", "clamp"], ["inspect frame", "frame"]]) {
            const links = canvas.getByRole("link", {name: label, exact: true});
            assert.equal(await links.first().getAttribute("href"), "#" + target);
            assert.equal(await links.nth(1).getAttribute("href"), "#" + target + "-copy");
        }
        assert.equal(await canvas.getByRole("link", {name: "original frame", exact: true}).getAttribute("href"), "#frame");
        assert.equal(await canvas.getByRole("link", {name: "original clamp", exact: true}).getAttribute("href"), "#clamp");
        if (publishedPdf) {
            const pdf = await publishedPdf(page);
            const {links} = pdfLinkReport(pdf);
            assert.deepEqual(links, [[0, "frame", 0], [0, "clamp", 0], [0, "clamp", 0],
                [0, "frame", 0], [0, "clamp-copy", 0], [0, "frame-copy", 0]]);
        }
    }

    async function retargetTableRows(page) {
        const heading = "Redirect links when removing table rows";
        const intro = "Read <<washer,*the washer notes*>> and xref:washer[_the inspection procedure_].\n\n";
        const ending = "\n<<<\n\n[[inspection]]\n== Inspection\n\nRead the updated instructions.\n";
        const cases = [
            {
                name: "pipe table",
                action: "Delete row",
                index: 0,
                focus: "Bolt",
                source: '[cols=2*,options=header]\n|===\n| Part | Notes\n| [[washer]]Washer | Check twice\n| Bolt | Inspect\n|===\n',
                kept: '[cols=2*,options=header]\n|===\n| Part | Notes\n| Bolt | Inspect\n|===\n',
            },
            {
                name: "shared CSV record",
                action: "Delete selected row only",
                index: 1,
                focus: "Pin",
                source: '[format=csv,cols=3*,options=header]\n|===\nPart,Notes,Action\nBolt,"Keep spare",Inspect,[[washer]]Washer\n"Discard, check",Done,Pin,Hold,Pack\n|===\n',
                kept: '[format=csv,cols=3*,options=header]\n|===\nPart,Notes,Action\nBolt,"Keep spare",Inspect\nPin,Hold,Pack\n|===\n',
            },
            {
                name: "native DSV column",
                action: "Delete column",
                label: "column",
                index: 0,
                focus: "Check twice",
                source: '[format=dsv,cols="1,2",separator="::",options=header]\n|===\nPart::Notes\n[[washer]]Washer::Check twice\nBolt::Inspect\n|===\n',
                kept: '[format=dsv,cols="1*2",separator="::",options=header]\n|===\nNotes\nCheck twice\nInspect\n|===\n',
            },
        ];
        const canvas = preview(page);
        const rows = canvas.locator("table.tableblock > tbody > tr");
        for (const {name, action, label = "row", index, focus, source, kept} of cases) {
            const panel = page.getByRole("form", {name: `Delete ${label}`, exact: true});
            const destination = panel.getByLabel("New link destination", {exact: true});
            const confirm = panel.getByRole("button", {name: `Delete ${label} and move links`, exact: true});
            const original = documentBytes(heading, "", intro + source + ending, "crlf");
            const expected = documentBytes(heading, "", intro.replace("<<washer,", "<<inspection,").replace("xref:washer[", "xref:inspection[") + kept + ending, "crlf");
            await open(page, "atomic-table-row-retarget-" + name, original, heading);
            const choose = async () => {
                await rows.nth(index).locator(":scope > td").first().click();
                await page.getByRole("button", {name: action, exact: true}).click();
                await destination.selectOption({label: "Inspection"});
            };
            await choose();
            await destination.press("Escape");
            await panel.waitFor({state: "hidden"});
            assertSaved("cancel the whole table and reference operation", original, await save(page));
            await choose();
            await confirm.click();
            await panel.waitFor({state: "hidden"});
            const selectedCell = canvas.getByRole("cell", {name: focus, exact: true});
            assert(await selectedCell.evaluate((element) => element.contains(element.ownerDocument.activeElement)), "focus returns to the surviving cell");
            const saved = await save(page);
            assertSaved("remove only the selected cells and retarget both links", expected, saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire table and reference edit", original, await save(page));
            await open(page, "reopen-atomic-table-row-retarget-" + name, saved, heading);
            for (const label of ["the washer notes", "the inspection procedure"]) {
                assert.equal(await canvas.getByRole("link", {name: label, exact: true}).getAttribute("href"), "#inspection");
            }
            await canvas.getByRole("link", {name: "the washer notes", exact: true}).locator("strong").waitFor();
            await canvas.getByRole("link", {name: "the inspection procedure", exact: true}).locator("em").waitFor();
            if (publishedPdf) {
                const {links} = pdfLinkReport(await publishedPdf(page));
                assert.deepEqual(links.filter(([, target]) => target === "inspection"), [[0, "inspection", 1], [0, "inspection", 1]]);
                assert(!links.some(([, target]) => target === "washer"));
            }
        }

        const raw = '++++\n<a href="#washer">A passthrough reference</a>\n++++\n\n';
        const linked = documentBytes(heading, "", intro + raw + cases[0].source + ending, "crlf");
        await open(page, "protect-raw-reference-to-table-row", linked, heading);
        await rows.first().locator(":scope > td").first().click();
        await page.getByRole("button", {name: "Delete row", exact: true}).click();
        const panel = page.getByRole("form", {name: "Delete row", exact: true});
        const destination = panel.getByLabel("New link destination", {exact: true});
        await destination.selectOption({label: "Inspection"});
        await panel.getByRole("button", {name: "Delete row and move links", exact: true}).click();
        await panel.getByRole("alert").waitFor();
        await destination.press("Escape");
        await panel.waitFor({state: "hidden"});
        assertSaved("an unmapped reference keeps the original row and all targets intact", linked, await save(page));
    }

    async function retargetTableRowToParagraph(page) {
        const heading = "Redirect a table link to a named paragraph";
        const intro = "Read <<washer,the washer notes>>.\n\n";
        const table = '[cols=2*,options=header]\n|===\n| Part | Notes\n| [[washer]]Washer | Check twice\n| Bolt | Inspect\n|===\n';
        const ending = "\n<<<\n\n[[followup]]\nKeep the completed inspection log.\n";
        const original = documentBytes(heading, "", intro + table + ending, "crlf");
        const expected = documentBytes(heading, "", intro.replace("<<washer,", "<<followup,") + table.replace("| [[washer]]Washer | Check twice\n", "") + ending, "crlf");
        const canvas = preview(page);
        await open(page, "atomic-table-link-to-paragraph", original, heading);
        await canvas.locator("table.tableblock > tbody > tr:first-child > td:first-child").click();
        await page.getByRole("button", {name: "Delete row", exact: true}).click();
        const panel = page.getByRole("form", {name: "Delete row", exact: true});
        await panel.getByLabel("New link destination", {exact: true}).selectOption({label: "Keep the completed inspection log."});
        await panel.getByRole("button", {name: "Delete row and move links", exact: true}).click();
        await panel.waitFor({state: "hidden"});
        const saved = await save(page);
        assertSaved("one edit removes the row and points to the surviving paragraph", expected, saved);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("one Undo restores the previous link and row", original, await save(page));
        await open(page, "reopen-table-link-to-paragraph", saved, heading);
        assert.equal(await canvas.getByRole("link", {name: "the washer notes", exact: true}).getAttribute("href"), "#followup");
        if (publishedPdf) {
            const {links} = pdfLinkReport(await publishedPdf(page));
            assert.deepEqual(links.filter(([, target]) => target === "followup"), [[0, "followup", 1]]);
        }
    }

    async function retargetTableToParagraph(page) {
        const heading = "Redirect a table link to a named paragraph";
        const intro = "Read <<washer,the washer notes>>.\n\n";
        const table = '[cols=2*,options=header]\n|===\n| Part | Notes\n| [[washer]]Washer | Check twice\n| Bolt | Inspect\n|===\n';
        const ending = "\n<<<\n\n[[followup]]\nKeep the completed inspection log.\n";
        const original = documentBytes(heading, "", intro + table + ending, "crlf");
        const expected = documentBytes(heading, "", intro.replace("<<washer,", "<<followup,") + table.replace("| [[washer]]Washer | Check twice\n", "") + ending, "crlf");
        const canvas = preview(page);
        await open(page, "atomic-table-link-to-paragraph", original, heading);
        await canvas.locator("table.tableblock > tbody > tr:first-child > td:first-child").click();
        await page.getByRole("button", {name: "Delete row", exact: true}).click();
        const panel = page.getByRole("form", {name: "Delete row", exact: true});
        await panel.getByLabel("New link destination", {exact: true}).selectOption({label: "Keep the completed inspection log."});
        await panel.getByRole("button", {name: "Delete row and move links", exact: true}).click();
        await panel.waitFor({state: "hidden"});
        const saved = await save(page);
        assertSaved("one edit removes the row and points to the surviving paragraph", expected, saved);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("one Undo restores the previous link and row", original, await save(page));
        await open(page, "reopen-table-link-to-paragraph", saved, heading);
        assert.equal(await canvas.getByRole("link", {name: "the washer notes", exact: true}).getAttribute("href"), "#followup");
        if (publishedPdf) {
            const {links} = pdfLinkReport(await publishedPdf(page));
            assert.deepEqual(links.filter(([, target]) => target === "followup"), [[0, "followup", 1]]);
        }
    }

    async function retargetStructuredTableLinks(page) {
        const heading = "Redirect structured links after table row deletion";
        const table = '[cols=2*,options=header]\n|===\n| Part | Notes\n| [[washer]]Washer | Check twice\n| Bolt | Inspect\n|===\n';
        const text = "\n[[washer-guide]]\n== <<washer,*Washer procedure*>>\n\n<<washer,_Washer notes_>>:: Record the check.\n\n[quote]\nRead <<washer,the quoted instructions>>.\n\n.Check <<washer,the caption instructions>>\nKeep this annotated paragraph.\n";
        const ending = "\n<<<\n\n[[inspection]]\n== Inspection\n\nRead the updated instructions.\n";
        const bytes = (source) => documentBytes(heading, "", source, "crlf");
        const original = bytes(table + text + ending);
        const expected = bytes(table.replace("| [[washer]]Washer | Check twice\n", "") + text.replaceAll("<<washer,", "<<inspection,") + ending);
        const canvas = preview(page);
        const panel = page.getByRole("form", {name: "Delete row", exact: true});
        const destination = panel.getByLabel("New link destination", {exact: true});
        const select = async () => {
            await canvas.locator("table.tableblock > tbody > tr:first-child > td:first-child").click();
            await page.getByRole("button", {name: "Delete row", exact: true}).click();
            await destination.selectOption({label: "Inspection"});
        };
        await open(page, "atomic-table-with-structured-incoming-links", original, heading);
        await select();
        await panel.getByRole("button", {name: "Delete row and move links", exact: true}).click();
        await panel.waitFor({state: "hidden"});
        const saved = await save(page);
        assertSaved("rewrite the four targets and keep labels, row boundaries, and markup", expected, saved);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("one Undo restores the original structured links and table", original, await save(page));
        await open(page, "reopen-structured-incoming-table-links", saved, heading);
        assert.equal(await canvas.locator("#washer-guide").count(), 1, "the structured source heading keeps its destination");
        const labels = ["Washer procedure", "Washer notes", "the quoted instructions", "the caption instructions"];
        for (const label of labels) {
            assert.equal(await canvas.getByRole("link", {name: label, exact: true}).getAttribute("href"), "#inspection");
        }
        await canvas.getByRole("link", {name: "Washer procedure", exact: true}).locator("strong").waitFor();
        await canvas.getByRole("link", {name: "Washer notes", exact: true}).locator("em").waitFor();
        if (publishedPdf) {
            const {links} = pdfLinkReport(await publishedPdf(page));
            assert.deepEqual(links.filter(([, target]) => target === "inspection"), [
                [0, "inspection", 1], [0, "inspection", 1], [0, "inspection", 1], [0, "inspection", 1],
            ]);
            assert(!links.some(([, target]) => target === "washer"));
        }
        const generatedHeading = text.replace("[[washer-guide]]\n== <<washer,*Washer procedure*>>", "== <<washer>>");
        const protectedSource = bytes(table + generatedHeading + ending);
        await open(page, "protect-a-generated-heading-target-during-table-deletion", protectedSource, heading);
        await select();
        await panel.getByRole("button", {name: "Delete row and move links", exact: true}).click();
        assert.match(await panel.getByRole("alert").innerText(), /would change a surviving destination/);
        await destination.press("Escape");
        await panel.waitFor({state: "hidden"});
        assertSaved("the unsafe heading ID change preserves the full source", protectedSource, await save(page));
    }

    async function retargetTableCaption(page) {
        const heading = "Redirect a link in a table caption";
        const selection = '[cols=2*,options=header]\n|===\n| Part | Notes\n| [[washer]]Washer | Check twice\n| Bolt | Inspect\n|===\n';
        const caption = '\n.Follow <<washer,_the washer guide_>>.\n[format=dsv,cols=2*,options=header,separator="::"]\n|===\nPart::Instructions\nPin::Retain in bin\n|===\n';
        const ending = "\n<<<\n\n[[inspection]]\n== Inspection\n\nRead the updated instructions.\n";
        const bytes = (source) => documentBytes(heading, "", source, "crlf");
        const original = bytes(selection + caption + ending);
        const expected = bytes(selection.replace("| [[washer]]Washer | Check twice\n", "") + caption.replace("<<washer,", "<<inspection,") + ending);
        const canvas = preview(page);
        const button = page.getByRole("button", {name: "Delete row", exact: true});
        const panel = page.getByRole("form", {name: "Delete row", exact: true});
        const current = canvas.locator("table.tableblock > tbody > tr:first-child > td:first-child").first();
        await open(page, "atomic-table-caption-retarget", original, heading);
        await current.click();
        await button.click();
        await panel.getByLabel("New link destination", {exact: true}).selectOption({label: "Inspection"});
        await panel.getByRole("button", {name: "Delete row and move links", exact: true}).click();
        await panel.waitFor({state: "hidden"});
        const saved = await save(page);
        assertSaved("rewrite the caption link while preserving the other DSV table", expected, saved);
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the row deletion and caption change in one action", original, await save(page));
        await open(page, "reopen-atomic-table-caption-retarget", saved, heading);
        const captionLink = canvas.getByRole("link", {name: "the washer guide", exact: true});
        assert.equal(await captionLink.getAttribute("href"), "#inspection");
        await captionLink.locator("em").waitFor();
        assert.equal(await canvas.getByRole("cell", {name: "Retain in bin", exact: true}).count(), 1);
        if (publishedPdf) {
            const {links} = pdfLinkReport(await publishedPdf(page));
            assert.deepEqual(links.filter(([, target]) => target === "inspection"), [[0, "inspection", 1]]);
        }

        const protectedSource = bytes(selection + caption.replace("Retain in bin", "<<washer,retained washers>>::Hidden tail") + ending);
        await open(page, "guard-dsv-cell-link-during-table-row-deletion", protectedSource, heading);
        await current.click();
        await button.click();
        assert.equal(await panel.count(), 0, "a link in the other table's data fields keeps its source protection");
        assertSaved("keep both tables and the unresolved atomic repair unchanged", protectedSource, await save(page));
    }

    async function retargetLinksInOtherTableCells(page) {
        const heading = "Redirect a link in another table cell";
        const first = '[cols=2*,options=header]\n|===\n| Part | Notes\n| [[washer]]Washer | Check twice\n| Bolt | Inspect\n|===\n\n';
        const ending = "\n<<<\n\n[[inspection]]\n== Inspection\n\nRead the updated instructions.\n";
        const cases = [
            ["PSV", '[cols=3*,options=header]\n|===\n| Part | Instructions | Stock\n| Pin | xref:washer[_the washer guide_]  | Keep original\n|===\n'],
            ["CSV", '[format=csv,cols=3*,options=header]\n|===\nPart,Instructions,Stock\nPin,"Read <<washer,_the washer guide_>>","Keep, original",Rivet\nInspect,Keep nearby\n|===\n'],
            ["TSV", '[format=tsv,cols=3*,options=header]\n|===\nPart\tInstructions\tStock\nPin\t"Read xref:washer[_the washer guide_]"\t"Keep ""original"""\t\t \n|===\n'],
            ["DSV", '[format=dsv,cols=3*,options=header,separator="::"]\n|===\nPart::Instructions::Stock\nPin::xref:washer[_the washer guide_]::Keep\\:: original\n|===\n'],
        ];
        const bytes = (source) => documentBytes(heading, "", source, "crlf");
        const canvas = preview(page);
        const firstCell = canvas.locator("table.tableblock > tbody > tr:first-child > td:first-child").first();
        const panel = page.getByRole("form", {name: "Delete row", exact: true});
        const destination = panel.getByLabel("New link destination", {exact: true});
        const confirm = panel.getByRole("button", {name: "Delete row and move links", exact: true});
        const choose = async (label) => {
            await firstCell.click();
            await page.getByRole("button", {name: "Delete row", exact: true}).click();
            await destination.selectOption({label});
        };
        for (const [format, table] of cases) {
            const original = bytes(first + table + ending);
            const expected = bytes(first.replace("| [[washer]]Washer | Check twice\n", "") + table.replace("xref:washer[", "xref:inspection[").replace("<<washer,", "<<inspection,") + ending);
            await open(page, `atomic-${format}-cell-retarget`, original, heading);
            await choose("Inspection");
            await confirm.click();
            await panel.waitFor({state: "hidden"});
            const saved = await save(page);
            assertSaved(`replace the ${format} cell destination and preserve every other field`, expected, saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire row and reference edit", original, await save(page));
            await open(page, `reopen-atomic-${format}-cell-retarget`, saved, heading);
            const link = canvas.getByRole("link", {name: "the washer guide", exact: true});
            assert.equal(await link.getAttribute("href"), "#inspection");
            await link.locator("em").waitFor();
            if (publishedPdf) {
                const {links} = pdfLinkReport(await publishedPdf(page));
                assert.deepEqual(links.filter(([, target]) => target === "inspection"), [[0, "inspection", 1]]);
            }
        }

    }

    async function retargetEscapedDsvCellLinks(page) {
        const heading = "Redirect an escaped table-cell destination";
        const intro = "Read <<washer,Related instructions>>.\n\n";
        const first = '[cols=2*,options=header]\n|===\n| Part | Notes\n| [[washer]]Washer | Check twice\n| Bolt | Inspect\n|===\n\n';
        const cases = [
            [":", "<<washer,_the washer guide_>>", "<<inspection\\:archive,_the washer guide_>>"],
            ["::", "xref:washer[_the washer guide_]", "xref:inspection\\::archive[_the washer guide_]"],
        ];
        const bytes = (source) => documentBytes(heading, "", source, "crlf");
        const canvas = preview(page);
        const firstCell = canvas.locator("table.tableblock > tbody > tr:first-child > td:first-child").first();
        const panel = page.getByRole("form", {name: "Delete row", exact: true});
        for (const [separator, link, escaped] of cases) {
            const target = `inspection${separator}archive`;
            const ending = `\n<<<\n\n[[${target}]]\n== Inspection\n\nRead the updated instructions.\n`;
            const metadata = separator === ":" ? "" : ',separator="::"';
            const data = `[format=dsv,cols=3*,options=header${metadata}]\n|===\nPart${separator}Instructions${separator}Stock\nPin${separator}${link}${separator}Keep\\${separator} original\n|===\n`;
            const original = bytes(intro + first + data + ending);
            const expected = bytes(intro.replace("<<washer,", `<<${target},`) + first.replace("| [[washer]]Washer | Check twice\n", "") + data.replace(link, escaped) + ending);
            await open(page, `escape-dsv-link-target-${separator.length}`, original, heading);
            await firstCell.click();
            await page.getByRole("button", {name: "Delete row", exact: true}).click();
            await panel.getByLabel("New link destination", {exact: true}).selectOption({label: "Inspection"});
            await panel.getByRole("button", {name: "Delete row and move links", exact: true}).click();
            await panel.waitFor({state: "hidden"});
            const saved = await save(page);
            assertSaved("escape only the DSV cell target and preserve every other field", expected, saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the complete row and link change", original, await save(page));
            await open(page, `reopen-escaped-dsv-target-${separator.length}`, saved, heading);
            for (const label of ["Related instructions", "the washer guide"]) {
                assert.equal(await canvas.getByRole("link", {name: label, exact: true}).getAttribute("href"), `#${target}`);
            }
            await canvas.getByRole("cell", {name: `Keep${separator} original`, exact: true}).waitFor();
            if (publishedPdf) {
                const {links} = pdfLinkReport(await publishedPdf(page));
                assert.deepEqual(links.filter(([, id]) => id === target), [[0, target, 1], [0, target, 1]]);
            }
        }
    }

    async function retargetTable(page) {
        const heading = "Equipment layout revision";
        const intro = "Read <<limits,*the tolerance chart*>> and xref:limits[_the old readings_].\n\n";
        const table = '[[limits]]\n.Tolerance chart\n[cols="1,1"]\n|===\n|Diameter |Tolerance\n|===\n';
        const redirected = intro.replaceAll("limits", "inspection");
        const canvas = preview(page);
        for (const attached of [false, true]) {
            const note = "Keep the scope note.";
            const start = attached ? "* Check both gauges\n" : "";
            const tail = attached ? `+\n${note}\n* Record the decision\n\n` : `${note}\n\n`;
            const content = start + (attached ? "+\n" : "") + table + (attached ? "" : "\n") + tail;
            const original = documentBytes(heading, "", intro + content + remainder, "crlf");
            const expected = documentBytes(heading, "", redirected + start + tail + remainder, "crlf");
            await open(page, attached ? "redirect-attached-table" : "redirect-standalone-table", original, heading);
            const edit = async () => {
                await canvas.getByRole("cell", { name: "Diameter", exact: true }).click();
                await page.getByRole("button", { name: "Delete table", exact: true }).click();
                const panel = page.getByRole("form", { name: "Delete table", exact: true });
                await panel.waitFor({ timeout: 3500 });
                await panel.getByLabel("New link destination", { exact: true }).selectOption({ label: "Inspection" });
                return panel;
            };
            let panel = await edit();
            await panel.getByLabel("New link destination", { exact: true }).press("Escape");
            await panel.waitFor({ state: "hidden" });
            assertSaved("cancel the table deletion and keep its existing links", original, await save(page));

            panel = await edit();
            await panel.getByRole("button", { name: "Delete table and move links", exact: true }).click();
            await panel.waitFor({ state: "hidden" });
            assertSaved("redirect both styled links and remove only the chosen table", expected, await save(page));
            await canvas.getByRole("table").waitFor({ state: "detached" });
            await canvas.getByRole("link", {name: "the tolerance chart", exact: true}).locator("strong").waitFor();
            await canvas.getByRole("link", {name: "the old readings", exact: true}).locator("em").waitFor();
            if (attached) await canvas.locator(".ulist li").first().getByText(note, { exact: true }).waitFor();
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the table deletion and both redirects together", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            await open(page, "reopen-redirected-table-links", expected, heading);
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            assertSaved("reopen the redirected table links", expected, await save(page));
            if (publishedPdf) {
                const { links } = pdfLinkReport(await publishedPdf(page));
                assert.deepEqual(links, [[0, "inspection", 1], [0, "inspection", 1]]);
            }
        }
    }

    async function retargetNestedTable(page, unmapped = false) {
        const heading = "Revising an enclosed tolerance table";
        const intro = "Read <<limits,*the tolerance chart*>> and xref:limits[_the old readings_].\n\n"
            + (unmapped ? '++++\n<a href="#limits">The handwritten link</a>\n++++\n\n' : "");
        const outerStart = '[cols="3a,1",options=noheader]\n|===\n| Keep the first cell note.\n\n';
        const inner = '[[limits]]\n.Tolerance chart\n[cols="1,1"]\n!===\n!Diameter !Tolerance\n!===\n\n';
        const outerEnd = 'Keep the last cell note.\n\n| Keep the neighboring cell.\n|===\n\n';
        const original = documentBytes(heading, "", intro + outerStart + inner + outerEnd + remainder, "crlf");
        const redirected = intro.replaceAll("limits", "inspection");
        const expected = documentBytes(heading, "", redirected + outerStart + outerEnd + remainder, "crlf");
        await open(page, unmapped ? "protect-nested-table-link" : "redirect-nested-table-links", original, heading);
        const canvas = preview(page);
        const outer = canvas.locator("table.tableblock").first();
        const nested = outer.locator("table.tableblock");
        const link = canvas.getByRole("link", {name: "the tolerance chart", exact: true});
        assert.equal(await link.getAttribute("href"), "#limits");

        const edit = async (organized) => {
            await nested.getByRole("cell", {name: "Diameter", exact: true}).click();
            if (organized) {
                await page.getByText("Organize cell blocks", {exact: true}).click();
                await page.getByRole("group", {name: "Tolerance chart", exact: true})
                    .getByRole("button", {name: "Delete", exact: true}).click();
            } else {
                await page.getByRole("button", {name: "Delete table", exact: true}).click();
            }
            const panel = page.getByRole("form", {name: "Delete table", exact: true});
            await panel.waitFor({timeout: 3500});
            const destination = panel.getByLabel("New link destination", {exact: true});
            await destination.selectOption({label: "Inspection"});
            return {panel, destination};
        };
        let {panel, destination} = await edit(unmapped);
        if (unmapped) {
            await panel.getByRole("button", {name: "Delete table and move links", exact: true}).click();
            await panel.getByRole("alert").waitFor();
            await destination.press("Escape");
            await panel.waitFor({state: "hidden"});
            await nested.waitFor();
            assertSaved("protect the nested table and every incoming link when a link cannot be mapped", original, await save(page));
            assert.equal(await canvas.getByRole("link", {name: "The handwritten link", exact: true}).getAttribute("href"), "#limits");
            return;
        }

        await destination.press("Escape");
        await panel.waitFor({state: "hidden"});
        assertSaved("cancel deletion without changing the enclosing table or any links", original, await save(page));
        ({panel} = await edit(true));
        await panel.getByRole("button", {name: "Delete table and move links", exact: true}).click();
        await panel.waitFor({state: "hidden"});
        await nested.waitFor({state: "detached"});
        assert.equal(await link.getAttribute("href"), "#inspection");
        await link.locator("strong").waitFor();
        await canvas.getByRole("link", {name: "the old readings", exact: true}).locator("em").waitFor();
        for (const note of ["Keep the first cell note.", "Keep the last cell note.", "Keep the neighboring cell."]) {
            await outer.getByText(note, {exact: true}).waitFor();
        }
        assertSaved("delete only the nested table and repair both styled links", expected, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("undo the nested deletion and both redirects together", original, await save(page));
        await nested.waitFor();
        await open(page, "reopen-redirected-nested-table-links", expected, heading);
        await outer.waitFor();
        assert.equal(await nested.count(), 0);
        assert.equal(await link.getAttribute("href"), "#inspection");
        if (publishedPdf) {
            const {links} = pdfLinkReport(await publishedPdf(page));
            assert.deepEqual(links, [[0, "inspection", 1], [0, "inspection", 1]]);
        }
    }

    async function protectNestedTableWithSharedOwningLine(page) {
        const heading = "Keep the owning cell delimiter";
        const body = 'See <<limits,the tolerance chart>>.\n\n[cols="3a,1",options=noheader]\n|===\n|[[limits]]\n.Tolerance chart\n!===\n!Diameter !Tolerance\n!===\n\n| Keep the neighboring cell.\n|===\n';
        const original = documentBytes(heading, "", body, "crlf");
        await open(page, "keep-the-line-shared-by-table-and-cell", original, heading);
        const canvas = preview(page);
        await canvas.getByRole("cell", {name: "Diameter", exact: true}).click();
        await page.getByRole("button", {name: "Delete table", exact: true}).click();
        await page.getByText("This block could not be identified unambiguously in the original document.", {exact: true}).waitFor();
        assertSaved("leave the nested table, its owning cell, and all links intact", original, await save(page));
        assert.equal(await canvas.getByRole("link", {name: "the tolerance chart", exact: true}).getAttribute("href"), "#limits");
        await canvas.getByRole("cell", {name: "Keep the neighboring cell.", exact: true}).waitFor();
    }
}
