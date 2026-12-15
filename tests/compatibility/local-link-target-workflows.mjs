import assert from "node:assert/strict";

export function localLinkTargetWorkflows({open, preview, save, assertSaved, documentBytes, selectText,
    testPng, publishedPdf, publishedPages, pdfLinkReport}) {
    return [{
        id: "choose-named-blocks-and-bookmarks-in-a-cross-reference",
        async run(page) {
            const title = "References in a workshop manual";
            const attributes = ":listing-caption: Listing\n:xrefstyle: short\n";
            const opening = "Start with the figure, the table, the example, the bookmark, and the note.  ";
            const body = [
                opening,
                "++++\n<div class=\"imageblock\" id=\"html-figure\"><div class=\"title\">HTML impostor</div></div>\n<h2 id=\"html-heading\">HTML heading impostor</h2>\n++++",
                "<<<",
                `[#gauge-position]\n.Position of the gauge\nimage::data:image/png;base64,${testPng}[Dial,64,48,pdfwidth=17mm]`,
                "<<<",
                "[#calibration-values]\n.Calibration values\n|===\n|Pressure |Unit\n|14 |bar\n|===",
                "<<<",
                "[#valve-program]\n.Valve example\n[source,text]\n----\nrecord open\n----",
                "<<<",
                "Inspect [[service-door,At the service door]]the service door seal.  ",
                "<<<",
                "[#lockout-note]\n.Lockout reminder\n****\nKeep the key with the operator.\n****",
                "<<<",
                "[#finish]\n== Finish the work\n\nRetain this note.",
                "",
            ].join("\n\n");
            const original = documentBytes(title, attributes, body, "crlf");
            const expected = text => documentBytes(title, attributes, body.replace(opening, text), "crlf");
            const canvas = preview(page);
            const paragraph = canvas.locator(".paragraph p").first();
            const destination = page.getByRole("combobox", {name: /^Destination (?:heading|in this document)$/});
            const address = page.getByRole("textbox", {name: "Link to", exact: true});
            const generated = page.getByRole("checkbox", {name: "Use destination text", exact: true});
            const begin = async text => {
                assert(await selectText(paragraph, text, true));
                await page.getByTitle("Insert a link", {exact: true}).click();
                await destination.waitFor({timeout: 5000});
            };
            const selectDestination = async id => {
                await destination.selectOption(`#${id}`);
                assert.equal(await address.inputValue(), `#${id}`);
            };
            const hidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);

            await open(page, "choose-native-reference-targets", original, title);
            await hidden();
            assert.equal(await canvas.locator("a#service-door").evaluate(anchor =>
                anchor.parentElement.getAttribute("data-edit-inline-source")), "[[service-door,At the service door]]");
            await begin("the figure");
            const choices = await destination.locator("option").allTextContents();
            assert(choices.some(choice => /Figure 1.*Position of the gauge/.test(choice)), "Choose the figure by its displayed caption");
            assert(choices.some(choice => /Table 1.*Calibration values/.test(choice)), "Choose the table by its displayed caption");
            assert(choices.some(choice => /Listing 1.*Valve example/.test(choice)), "Choose the listing by its displayed caption");
            assert(choices.includes("At the service door"), `Choose the inline bookmark by its reference text: ${choices.join(" | ")}`);
            assert(choices.includes("Lockout reminder"), "Choose a named sidebar by its displayed title");
            assert(choices.includes("Finish the work"));
            assert(!choices.some(choice => /impostor/.test(choice)));
            assert.equal(await destination.getAttribute("aria-label"), "Destination in this document");
            await selectDestination("gauge-position");
            await generated.check();
            await page.keyboard.press("Escape");
            await destination.waitFor({state: "hidden"});
            assertSaved("cancel the figure destination choice", original, await save(page));

            const mappings = [
                ["the figure", "gauge-position", true],
                ["the table", "calibration-values", false],
                ["the example", "valve-program", false],
                ["the bookmark", "service-door", false],
                ["the note", "lockout-note", false],
            ];
            let linked = opening;
            for (const [label, id, automatic] of mappings) {
                await begin(label);
                await selectDestination(id);
                if (automatic) await generated.check();
                await page.getByRole("button", {name: "Insert link", exact: true}).click();
                linked = linked.replace(label, `xref:${id}[${automatic ? "" : label}]`);
                await paragraph.locator(`a[href="#${id}"]`).waitFor();
                assertSaved(`insert the native reference to ${id}`, expected(linked), await save(page));
            }
            let publishedDestinations;
            if (publishedPdf && publishedPages) {
                const pages = await publishedPages(page);
                const targets = new Map([
                    ["gauge-position", "Position of the gauge"],
                    ["calibration-values", "Calibration values"],
                    ["valve-program", "Valve example"],
                    ["service-door", "the service door seal"],
                    ["lockout-note", "Lockout reminder"],
                ]);
                const {links} = pdfLinkReport(await publishedPdf(page));
                const from = pages.findIndex(text => text.includes("Start with"));
                assert(from >= 0);
                publishedDestinations = new Map();
                for (const [id, label] of targets) {
                    const target = pages.findIndex(text => text.includes(label));
                    assert(target > from, `expected a separate published page for ${label}`);
                    const destination = [from, id, target];
                    assert.deepEqual(links.filter(([, name]) => name === id), [destination]);
                    publishedDestinations.set(id, destination);
                }
            }

            const listing = paragraph.locator('a[href="#valve-program"]');
            await listing.hover();
            await canvas.getByRole("button", {name: "Edit link", exact: true}).click();
            assert.equal(await destination.inputValue(), "#valve-program");
            assert.equal(await page.getByRole("textbox", {name: "Text", exact: true}).inputValue(), "the example");
            await selectDestination("service-door");
            await page.getByRole("button", {name: "Save link", exact: true}).click();
            const changed = linked.replace("xref:valve-program[the example]", "xref:service-door[the example]");
            assertSaved("retarget only the selected native link and preserve its label", expected(changed), await save(page));
            if (publishedDestinations) {
                const {links} = pdfLinkReport(await publishedPdf(page));
                const bookmark = publishedDestinations.get("service-door");
                assert.deepEqual(links.filter(([, id]) => id === "service-door"), [bookmark, bookmark]);
                assert(!links.some(([, id]) => id === "valve-program"));
            }
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("one Undo restores the original address", expected(linked), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-verified-reference-targets", expected(changed), title);
            const moved = paragraph.getByRole("link", {name: "the example", exact: true});
            await moved.press("Alt+Enter");
            assert.equal(await destination.inputValue(), "#service-door");
            await page.keyboard.press("Escape");
            assertSaved("reopen the selected bookmark without changing its spelling", expected(changed), await save(page));
            await hidden();
        },
    }];
}
