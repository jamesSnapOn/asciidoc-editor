import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";

export function descriptionPasteWorkflows({open, preview, save, assertSaved, documentBytes, selectText, dispatchPaste, publishedPages}) {
    return [{
        id: "paste-a-link-with-options-into-an-existing-sentence",
        async run(page) {
            const title = "Inspection schedule";
            const bytes = text => documentBytes(title, "", `Use the ${text} for this step.  \n\nRetain this note.\n`, "crlf");
            const source = 'link:guide.html[**service** guide,window=manual,title="Inspect, then close",opts=noopener]';
            const html = '<a href="guide.html" title="Inspect, then close" target="manual" rel="noopener author"'
                + ' data-edit-link-label-suffix=",role=fake]"><strong>service</strong> guide</a>';
            const canvas = preview(page);
            const destination = canvas.locator("#content .paragraph > p").first();
            const link = destination.getByRole("link", {name: "service guide", exact: true});
            const check = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assert.equal(await link.getAttribute("title"), "Inspect, then close");
                assert.equal(await link.getAttribute("target"), "manual");
                assert.equal(await link.getAttribute("rel"), "noopener");
                assert.equal(await link.locator("strong").textContent(), "service");
            };
            await open(page, "inline-pasted-link-options", bytes("placeholder"), title);
            assert(await selectText(destination, "placeholder", true));
            await dispatchPaste(destination, html, "service guide");
            await check();
            const saved = await save(page);
            assertSaved("paste the label, formatting and only supported options", bytes(source), saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the inline paste", bytes("placeholder"), await save(page));
            await open(page, "reopen-inline-pasted-link-options", saved, title);
            await check();
            assert(await selectText(link.locator("strong"), "service", true));
            await page.keyboard.insertText("repair");
            assertSaved("rewrite the label without losing its options", bytes(source.replace("service", "repair")), await save(page));
        },
    }, {
        id: "paste-rich-links-with-their-reading-options",
        async run(page) {
            const title = "Reference materials";
            const bytes = text => documentBytes(title, "", `${text}\n\nRetain this note.  \n`, "crlf");
            const placeholder = "Replace these references.";
            const linked = '<a href="guide.html" title="Service manual" target="reference" rel="noopener nofollow"><strong>Open</strong> guide</a>';
            const html = `<p>First: ${linked}.</p><p>Then <a href="guide.html" title="Inspection record">read the record</a>.</p>`;
            const source = 'First: link:guide.html[**Open** guide,window=reference,title=Service manual,opts="nofollow,noopener"].\n\n'
                + 'Then link:guide.html[read the record,title=Inspection record].';
            const canvas = preview(page);
            const first = canvas.getByRole("link", {name: "Open guide", exact: true});
            const second = canvas.getByRole("link", {name: "read the record", exact: true});
            const check = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assert.equal(await first.getAttribute("href"), "guide.html");
                assert.equal(await first.getAttribute("title"), "Service manual");
                assert.equal(await first.getAttribute("target"), "reference");
                assert.deepEqual(new Set((await first.getAttribute("rel")).split(" ")), new Set(["nofollow", "noopener"]));
                assert.equal(await second.getAttribute("title"), "Inspection record");
                assert.equal(await second.getAttribute("target"), null);
            };
            await open(page, "paste-link-options", bytes(placeholder), title);
            const destination = canvas.getByText(placeholder, {exact: true});
            assert(await selectText(destination, placeholder, true));
            await dispatchPaste(destination, html, "First: Open guide.\n\nThen read the record.");
            await check();
            const saved = await save(page);
            assertSaved("paste two independent sets of options for one address", bytes(source), saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire reference paste", bytes(placeholder), await save(page));
            await open(page, "reopen-pasted-link-options", saved, title);
            await check();
            await first.press("Alt+Enter");
            await page.getByText("Link behavior", {exact: true}).click();
            assert.equal(await page.getByRole("textbox", {name: "Window name", exact: true}).inputValue(), "reference");
            assert.equal(await page.getByRole("textbox", {name: "Link tooltip", exact: true}).inputValue(), "Service manual");
            assert(await page.getByRole("checkbox", {name: "Keep the linked window independent", exact: true}).isChecked());
            await page.keyboard.press("Escape");
            assertSaved("cancel without changing either link", saved, await save(page));
        },
    }, {
        id: "paste-multiword-scripts-and-nonbreaking-measurements",
        async run(page) {
            const title = "Allowable values";
            const placeholder = "Replace this paragraph.";
            const bytes = text => documentBytes(title, "", `${text}\n\nRetain this note.  \n`, "crlf");
            const html = "<p>Use 12&nbsp;mm <sup>upper limit</sup>.</p>"
                + '<p>Record 9&nbsp;mm <span style="vertical-align: sub">lower limit</span>.</p>';
            const source = "Use 12&#160;mm ^upper&#32;limit^.\n\nRecord 9&#160;mm ~lower&#32;limit~.";
            const canvas = preview(page);
            const check = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assert.equal(await canvas.locator(".paragraph sup").textContent(), "upper limit");
                assert.equal(await canvas.locator(".paragraph sub").textContent(), "lower limit");
                assert.deepEqual(await canvas.locator(".paragraph p").allTextContents(), [
                    "Use 12\u00a0mm upper limit.", "Record 9\u00a0mm lower limit.", "Retain this note.",
                ]);
            };
            await open(page, "paste-multiword-scripts", bytes(placeholder), title);
            const destination = canvas.getByText(placeholder, {exact: true});
            assert(await selectText(destination, placeholder, true));
            await dispatchPaste(destination, html, "Use 12\u00a0mm upper limit.\n\nRecord 9\u00a0mm lower limit.");
            const saved = await save(page);
            assertSaved("paste both scripts and distinct spacing", bytes(source), saved);
            await check();
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("one undo restores the original paragraph", bytes(placeholder), await save(page));
            await open(page, "reopen-multiword-scripts", saved, title);
            await check();
            assert(await selectText(canvas.locator(".paragraph sub"), "lower", true));
            await page.keyboard.insertText("minimum");
            assertSaved("edit the reopened script and preserve the units", bytes(source.replace("lower", "minimum")), await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n").replace(/\s+/gu, "");
                // Text extraction can sort a raised phrase before its
                // baseline and a lowered phrase after the final stop.
                assert.match(printed, /(?:upperlimitUse12mm\.|Use12mmupperlimit\.|Use12mm\.upperlimit)/);
                assert.match(printed, /Record9mm(?:minimumlimit\.|\.minimumlimit)/);
            }
        },
    }, {
        id: "paste-a-mixed-style-link-with-nested-steps-and-a-table",
        async run(page) {
            const title = "Inspection schedule";
            const placeholder = "Replace this instruction.";
            const bytes = text => documentBytes(title, "", `${text}\n\nRetain this note.  \n`, "crlf");
            const linked = '<a href="guide.html"><strong>Quick</strong> start <em>guide</em></a>';
            const html = `<p>Open the ${linked} first.</p>`
                + '<ol><li>Check the gauge.<ul><li>Read the dial.</li></ul></li><li>Record results.</li></ol>'
                + '<table><thead><tr><th>Part</th><th>Schedule</th></tr></thead><tbody>'
                + '<tr><td>Dial</td><td><a href="schedule.html">Check <strong>daily</strong></a></td></tr></tbody></table>';
            const source = "Open the link:guide.html[**Quick** start __guide__] first.\n\n"
                + ". Check the gauge.\n** Read the dial.\n. Record results.\n\n"
                + '[cols="2*",options="header"]\n|===\n| Part | Schedule\n| Dial | link:schedule.html[Check **daily**]\n|===';
            const canvas = preview(page);
            const first = canvas.locator('.paragraph a[href="guide.html"]');
            const daily = canvas.locator('table.tableblock a[href="schedule.html"]');
            const verify = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assert.deepEqual(await first.allTextContents(), ["Quick start guide"]);
                assert.equal(await first.locator("strong").textContent(), "Quick");
                assert.equal(await first.locator("em").textContent(), "guide");
                assert.deepEqual(await daily.allTextContents(), ["Check daily"]);
                assert.equal(await daily.locator("strong").textContent(), "daily");
                await canvas.locator("ol > li ul > li").getByText("Read the dial.", {exact: true}).waitFor();
            };
            await open(page, "mixed-style-link-paste", bytes(placeholder), title);
            const destination = canvas.getByText(placeholder, {exact: true});
            assert(await selectText(destination, placeholder, true));
            await dispatchPaste(destination, html, "Open the Quick start guide first.\nCheck the gauge.\nRead the dial.\nRecord results.\nPart\tSchedule\nDial\tCheck daily");
            const saved = await save(page);
            assertSaved("paste the mixed document in a single transaction", bytes(source), saved);
            await verify();
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire paste once", bytes(placeholder), await save(page));
            await open(page, "reopen-mixed-style-link-paste", saved, title);
            await verify();
            assert(await selectText(first, "start", true));
            await page.keyboard.insertText("setup");
            assertSaved("edit the middle of the original link after reopen", bytes(source.replace("start", "setup")), await save(page));
            if (publishedPages) {
                assert.match((await publishedPages(page)).join("\n"), /Quick setup guide[\s\S]*Read the dial\.[\s\S]*Check daily/);
            }
        },
    }, {
        id: "paste-one-mixed-style-link-into-a-sentence",
        async run(page) {
            const title = "Inspection sheet";
            const bytes = label => documentBytes(title, "", `Open the ${label} today.  \n\nKeep this note.\n`, "crlf");
            const canvas = preview(page);
            const destination = canvas.locator("#content .paragraph > p").first();
            const link = destination.locator('a[href="guide.html"]');
            await open(page, "inline-mixed-style-link", bytes("placeholder"), title);
            assert(await selectText(destination, "placeholder", true));
            await dispatchPaste(destination, '<a href="guide.html"><strong>Quick</strong> start <em>guide</em></a>', "Quick start guide");
            assert.equal(await page.locator("textarea.source").isVisible(), false);
            assert.deepEqual(await link.allTextContents(), ["Quick start guide"]);
            const saved = await save(page);
            assertSaved("retain one destination and all marks in the sentence", bytes("link:guide.html[**Quick** start __guide__]"), saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the inline paste", bytes("placeholder"), await save(page));
            await open(page, "reopen-inline-mixed-style-link", saved, title);
            assert.deepEqual(await link.allTextContents(), ["Quick start guide"]);
            assert(await selectText(link.locator("em"), "guide", true));
            await page.keyboard.insertText("manual");
            assertSaved("edit the final mark in the link", bytes("link:guide.html[**Quick** start __manual__]"), await save(page));
        },
    }, {
        id: "paste-numbered-steps-and-a-divider",
        async run(page) {
            const title = "Equipment checks";
            const placeholder = "Paste the steps here.";
            const body = `${placeholder}\n\nRetain this note.\n`;
            const source = "[loweralpha%reversed,start=4]\n. Check the panel.\n[lowerroman,start=3]\n.. Inspect the threads.\n.. Record the fit.\n. Secure the housing.\n\n'''\n\nEnd of procedure.";
            const html = '<ol type="a" start="4" reversed><li>Check the panel.<ol style="list-style-type: lower-roman" start="3"><li>Inspect the threads.</li><li>Record the fit.</li></ol></li><li>Secure the housing.</li></ol><hr><p>End of procedure.</p>';
            const bytes = text => documentBytes(title, "", text, "crlf");
            const current = bytes(body);
            const inserted = bytes(body.replace(placeholder, source));
            const canvas = preview(page);
            const ordered = canvas.locator('ol[type="a"][start="4"][reversed]');
            const nested = ordered.locator('ol[type="i"][start="3"]');
            await open(page, "paste-numbered-procedure", current, title);
            const destination = canvas.getByText(placeholder, {exact: true});
            assert(await selectText(destination, placeholder, true));
            await dispatchPaste(destination, html, "Check the panel. Inspect the threads. Record the fit. Secure the housing. End of procedure.");
            await ordered.waitFor({timeout: 3500});
            assert.equal(await ordered.locator(":scope > li").count(), 2);
            assert.equal(await nested.locator(":scope > li").count(), 2);
            await canvas.locator("hr").waitFor();
            assertSaved("preserve numbering, hierarchy and the divider from the clipboard", inserted, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire pasted procedure", current, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-numbered-procedure", inserted, title);
            const line = nested.getByText("Inspect the threads.", {exact: true});
            assert(await selectText(line, "threads", true));
            await page.keyboard.insertText("seals");
            assertSaved("edit a reopened step and keep its numbering", bytes(body.replace(placeholder, source.replace("threads", "seals"))), await save(page));
            if (publishedPages) {
                const out = (await publishedPages(page)).join("\n");
                assert.match(out, /d\.\s+Check the panel\.[\s\S]*iii\.\s+Inspect the seals\.[\s\S]*iv\.\s+Record the fit\.[\s\S]*c\.\s+Secure the housing\.[\s\S]*End of procedure\./);
            }
        },
    }, {
        id: "paste-editable-description-list",
        async run(page) {
            const title = "Equipment glossary";
            const placeholder = "Paste the glossary here.";
            const body = `${placeholder}\n\nRetain this note.\n`;
            const bytes = text => documentBytes(title, "", text, "crlf");
            const original = bytes(body);
            const source = "Pressure regulator::\nValve:: Maintains **steady** pressure.\n+\nCheck __daily__.\n+\n" +
                "* Verify the seal.\n* Inspect the dial.\nGauge:: Shows pressure.\n+\nCalibration::: Adjust every year.\n" +
                "Housing:: Keeps parts clean.";
            const expected = bytes(body.replace(placeholder, source));
            const html = '<dl><div><dt>Pressure regulator</dt><dt>Valve</dt><dd>Maintains <strong>steady</strong> pressure.</dd>' +
                '<dd><p>Check <em>daily</em>.</p><ul><li>Verify the seal.</li><li>Inspect the dial.</li></ul></dd></div>' +
                '<div><dt>Gauge</dt><dd>Shows pressure.<dl><dt>Calibration</dt><dd>Adjust every year.</dd></dl></dd></div>' +
                '<div><dt>Housing</dt><dd>Keeps parts clean.</dd></div></dl>';
            const text = "Pressure regulator\nValve\nMaintains steady pressure.\nCheck daily.\nVerify the seal.\nInspect the dial.\n" +
                "Gauge\nShows pressure.\nCalibration\nAdjust every year.\nHousing\nKeeps parts clean.";
            const canvas = preview(page);
            const list = canvas.locator(".dlist > dl").first();
            const definitions = list.locator(":scope > dd");

            await open(page, "paste-description-list", original, title);
            const destination = canvas.getByText(placeholder, {exact: true});
            assert(await selectText(destination, placeholder, true));
            await dispatchPaste(destination, html, text);
            await list.waitFor();
            assert.equal(await definitions.count(), 3);
            assert.equal(await definitions.first().locator("strong").textContent(), "steady");
            assert.equal(await definitions.first().locator("em").textContent(), "daily");
            assert.equal(await definitions.first().locator("ul > li").count(), 2);
            assert.equal(await definitions.nth(1).locator("dl dt").first().textContent(), "Calibration");
            assertSaved("paste grouped terms and definition blocks", expected, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire glossary paste", original, await save(page));

            await open(page, "reopen-pasted-description-list", expected, title);
            const term = list.locator(":scope > dt").filter({hasText: "Pressure regulator"});
            await term.hover();
            await canvas.getByRole("button", {name: "Edit description term", exact: true}).click();
            const form = page.getByRole("form", {name: "Description term", exact: true});
            assert.equal(await form.getByLabel("Term", {exact: true}).inputValue(), "Pressure regulator");
            await form.getByLabel("Term", {exact: true}).fill("Regulating valve");
            await form.getByRole("button", {name: "Apply term", exact: true}).click();
            const markedDefinition = definitions.first().locator("strong");
            assert(await selectText(markedDefinition, "steady", true));
            await page.keyboard.insertText("stable");
            const edited = bytes(body.replace(placeholder, source.replace("Pressure regulator", "Regulating valve").replace("**steady**", "**stable**")));
            assertSaved("edit the shared definition and one term without changing the others", edited, await save(page));
            await open(page, "reopen-edited-description-list", edited, title);
            await list.locator(":scope > dt").getByText("Regulating valve", {exact: true}).waitFor();
            assert.equal(await markedDefinition.textContent(), "stable");
            assertSaved("reopen the edited glossary without changing any bytes", edited, await save(page));

            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Regulating valve\s+Valve\s+Maintains stable pressure\./);
                assert.match(printed, /Check daily\.[\s\S]*Verify the seal\.[\s\S]*Inspect the dial\./);
                assert.match(printed, /Gauge\s+Shows pressure\.[\s\S]*Calibration\s+Adjust every year\./);
                assert.match(printed, /Housing\s+Keeps parts clean\.[\s\S]*Retain this note\./);
            }
        },
    }, {
        id: "keep-blocks-after-a-nested-pasted-description-list",
        async run(page) {
            const title = "Glossary with a procedure";
            const placeholder = "Paste the procedure here.";
            const body = `${placeholder}\n\nRetain this note.\n`;
            const html = "<dl><dt>Valve</dt><dd><p>Opening the valve:</p><ul><li>Remove the cover.</li></ul>" +
                "<p>Close the inspection.</p><dl><dt>Calibration</dt><dd>Adjust every year.</dd></dl>" +
                "<p>Record completed work.</p></dd></dl>";
            const source = "Valve:: Opening the valve:\n+\n--\n* Remove the cover.\n--\n+\n" +
                "Close the inspection.\n+\n--\nCalibration::: Adjust every year.\n--\n+\nRecord completed work.";
            await open(page, "paste-description-list-siblings", documentBytes(title, "", body, "crlf"), title);
            const canvas = preview(page);
            const destination = canvas.getByText(placeholder, {exact: true});
            assert(await selectText(destination, placeholder, true));
            await dispatchPaste(destination, html,
                "Valve\nOpening the valve:\nRemove the cover.\nClose the inspection.\nCalibration\nAdjust every year.\nRecord completed work.");
            const definition = canvas.locator(".dlist > dl > dd").first();
            await definition.waitFor();
            assert.equal(await definition.locator("ul > li > p").textContent(), "Remove the cover.");
            const following = definition.locator(":scope > .paragraph > p");
            assert.deepEqual(await following.allTextContents(), ["Close the inspection.", "Record completed work."]);
            await definition.locator(".dlist dt").getByText("Calibration", {exact: true}).waitFor();
            for (const paragraph of await following.all()) {
                assert.equal(await paragraph.getAttribute("contenteditable"), "true");
            }
            assertSaved("attach following paragraphs to the description, outside the nested bullet",
                documentBytes(title, "", body.replace(placeholder, source), "crlf"), await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Remove the cover\.[\s\S]*Close the inspection\.[\s\S]*Calibration\s+Adjust every year\.[\s\S]*Record completed work\./);
            }
        },
    }, {
        id: "preserve-punctuation-in-pasted-description-terms",
        async run(page) {
            const title = "Gauge terms";
            const placeholder = "Paste the terms here.";
            const original = documentBytes(title, "", `${placeholder}\n`, "crlf");
            const expected = documentBytes(title, "", "Pressure&#58;:: Shows pressure.\nValve:: Maintains pressure.\n", "crlf");
            await open(page, "paste-description-term-punctuation", original, title);
            const canvas = preview(page);
            const destination = canvas.getByText(placeholder, {exact: true});
            assert(await selectText(destination, placeholder, true));
            await dispatchPaste(destination,
                "<dl><dt>Pressure:</dt><dd>Shows pressure.</dd><dt>Valve</dt><dd>Maintains pressure.</dd></dl>",
                "Pressure:\nShows pressure.\nValve\nMaintains pressure.");
            const list = canvas.locator(".dlist > dl").first();
            await list.waitFor();
            assert.deepEqual(await list.locator(":scope > dt").allTextContents(), ["Pressure:", "Valve"]);
            assertSaved("keep the term's literal colon distinct from the delimiter", expected, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the pasted terms in one step", original, await save(page));
            await open(page, "reopen-description-term-punctuation", expected, title);
            await list.getByText("Pressure:", {exact: true}).waitFor();
            assertSaved("reopen the term punctuation byte for byte", expected, await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Pressure:\s+Shows pressure\.\s+Valve\s+Maintains pressure\./);
            }
        },
    }, {
        id: "edit-visible-colons-in-imported-description-terms",
        async run(page) {
            const title = "Calibration glossary";
            const body = "Pressure&#x3A;::\n**Gauge pressure**:: Shows *static* pressure.\n\n" +
                "Valve: ::  Maintains pressure.  \nFlow:: Displays flow.\n\nKeep this note.\n";
            const bytes = value => documentBytes(title, "", value, "crlf");
            const original = bytes(body);
            await open(page, "description-term-punctuation-form", original, title);
            const canvas = preview(page);
            const terms = canvas.locator(".dlist > dl > dt");
            const form = page.getByRole("form", {name: "Description term", exact: true});
            const field = form.getByLabel("Term", {exact: true});
            const apply = form.getByRole("button", {name: "Apply term", exact: true});
            const openTerm = async name => {
                await terms.getByText(name, {exact: true}).hover();
                await canvas.getByRole("button", {name: "Edit description term", exact: true}).click();
            };

            await openTerm("Pressure:");
            assert.equal(await field.inputValue(), "Pressure:");
            await apply.click();
            assertSaved("apply an unchanged visible colon without replacing the hexadecimal spelling", original, await save(page));
            await openTerm("Pressure:");
            await field.fill("Measured pressure:");
            await apply.click();
            const first = body.replace("Pressure&#x3A;", "Measured pressure&#x3A;");
            assertSaved("rename a grouped term and preserve its original literal colon and formatting", bytes(first), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the term rename exactly", original, await save(page));

            await open(page, "reopen-description-term-punctuation-form", bytes(first), title);
            await openTerm("Valve:");
            assert.equal(await field.inputValue(), "Valve:");
            await field.fill("Regulating valve:");
            await apply.click();
            const edited = bytes(first.replace("Valve: ::", "Regulating valve: ::"));
            assertSaved("retain the imported space before the list marker", edited, await save(page));
            await open(page, "reopen-edited-description-term-punctuation-form", edited, title);
            await terms.getByText("Regulating valve:", {exact: true}).waitFor();
            assert.equal(await terms.locator("strong").textContent(), "Gauge pressure");
            assertSaved("reopen the renamed terms with exact definition and mark bytes", edited, await save(page));
            await openTerm("Flow");
            await field.fill("Flow rate:");
            await apply.click();
            const final = bytes(first.replace("Valve: ::", "Regulating valve: ::").replace("Flow::", "Flow rate&#58;::"));
            assertSaved("type a new literal colon without changing the delimiter", final, await save(page));
            await open(page, "reopen-new-description-term-punctuation", final, title);
            await openTerm("Flow rate:");
            assert.equal(await field.inputValue(), "Flow rate:");
            await apply.click();
            assertSaved("apply the newly added visible colon without a source rewrite", final, await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Measured pressure:\s+Gauge pressure\s+Shows static pressure\./);
                assert.match(printed, /Regulating valve:\s+Maintains pressure\.[\s\S]*Flow rate:\s+Displays flow\.[\s\S]*Keep this note\./);
            }
        },
    }, {
        id: "insert-description-list-with-literal-term-colon",
        async run(page) {
            const title = "Equipment readings";
            const introduction = "Keep this note.";
            const original = documentBytes(title, "", `${introduction}\n`, "crlf");
            const expected = documentBytes(title, "", `${introduction}\n\nPressure&#58;:: Shows pressure.\n`, "crlf");
            await open(page, "insert-description-term-punctuation", original, title);
            const canvas = preview(page);
            await canvas.getByText(introduction, {exact: true}).click();
            await chooseCommand(page, "insert", "Insert block…");
            const insert = page.getByRole("form", {name: "Insert block", exact: true});
            await insert.getByLabel("Block type", {exact: true}).selectOption({label: "Description list"});
            await insert.getByLabel("Term", {exact: true}).fill("Pressure:");
            await insert.getByLabel("Definition", {exact: true}).fill("Shows pressure.");
            await insert.getByRole("button", {name: "Insert", exact: true}).click();
            const term = canvas.locator(".dlist dt");
            await term.waitFor();
            assert.equal(await term.textContent(), "Pressure:");
            assertSaved("insert a literal colon from the description list form", expected, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the description list insertion once", original, await save(page));
            await open(page, "reopen-inserted-description-term-punctuation", expected, title);
            await term.getByText("Pressure:", {exact: true}).waitFor();
            assertSaved("reopen the inserted definition and colon exactly", expected, await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Keep this note\.[\s\S]*Pressure:\s+Shows pressure\./);
            }
        },
    }, {
        id: "paste-malformed-description-list-as-text",
        async run(page) {
            const title = "Glossary notes";
            const placeholder = "Paste the note here.";
            const text = "A definition with no term.";
            const body = `${placeholder}\n\nRetain this note.\n`;
            const bytes = value => documentBytes(title, "", value, "crlf");
            await open(page, "paste-malformed-description-list", bytes(body), title);
            const canvas = preview(page);
            const destination = canvas.getByText(placeholder, {exact: true});
            assert(await selectText(destination, placeholder, true));
            await dispatchPaste(destination, "<dl><dd>HTML for an orphaned definition.</dd></dl>", text);
            await canvas.getByText(text, {exact: true}).waitFor();
            assert.equal(await canvas.locator(".dlist").count(), 0);
            assertSaved("paste the clipboard’s plain text when the definition has no term",
                bytes(body.replace(placeholder, text)), await save(page));
        },
    }];
}
