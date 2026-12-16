import assert from "node:assert/strict";
import {extractPdfText} from "./pdf-text.mjs";

export function quoteCreditWorkflows({open, preview, save, assertSaved, documentBytes, selectText, publishedPdf, pdfLinkReport}) {
    return [{
        id: "restyle-a-credited-quote-without-losing-its-citation",
        async run(page) {
            const title = "Calibration readings";
            const uri = "https://example.invalid/notes";
            const citation = `${uri}[Field notes]`;
            const content = "Check the *gauge*.\n\n* Record the time.\n* Store the reading.\n";
            const quote = `.Dial\n[quote#meter.inspection%unbreakable,Avery,'${citation}']\n____\n${content}____`;
            const sidebar = `.Dial\n[#meter.inspection%unbreakable]\n****\n${content}\n— Avery, ${citation}\n****`;
            const draft = block => documentBytes(title, "", `See <<meter>>.\n\n${block}\n\nClosing note.\n`, "crlf");
            const original = draft(quote);
            const canvas = preview(page);
            const form = page.getByRole("form", {name: "Container style", exact: true});
            const choose = async () => {
                await canvas.getByText("Check the gauge.", {exact: true}).click();
                await page.getByRole("button", {name: "Container style", exact: true}).click();
                await form.getByLabel("Container type", {exact: true}).selectOption("Sidebar");
                await form.getByText(/editable final paragraph/).waitFor();
            };
            await open(page, "restyle-credited-quote", original, title);
            await choose();
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel restyling the quotation", original, await save(page));
            await choose();
            await form.getByRole("button", {name: "Apply container style", exact: true}).click();
            const container = canvas.locator(".sidebarblock#meter.inspection");
            const credit = container.locator(".paragraph p").filter({hasText: "Field notes"});
            await credit.waitFor();
            assert.equal(await credit.getAttribute("contenteditable"), "true");
            assert.equal(await credit.getByRole("link", {name: "Field notes", exact: true}).getAttribute("href"), uri);
            assert.equal(await canvas.getByRole("link", {name: "Dial", exact: true}).getAttribute("href"), "#meter");
            assertSaved("preserve the title, anchor, role, pagination and original citation", draft(sidebar), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("restore the author and citation on the original quotation", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-restyled-quote", await save(page), title);
            assert(await selectText(credit, "Avery", true));
            await page.keyboard.insertText("Maya");
            assertSaved("update the new credit without touching the rest of the sidebar", draft(sidebar.replace("Avery", "Maya")), await save(page));
            if (publishedPdf) {
                const pdf = await publishedPdf(page);
                assert.match(extractPdfText(pdf).replace(/\s+/g, " "), /Check the gauge\.[\s\S]*Store the reading\. — Maya, Field notes[\s\S]*Closing note\./);
                if (process.env.PDF_GEOMETRY_PYTHON) assert.deepEqual(pdfLinkReport(pdf).urls, [uri]);
            }
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "remove-quote-wrapper-and-keep-credit",
        async run(page) {
            const title = "Equipment observations";
            const uri = "https://example.invalid/maintenance";
            const citation = `${uri}[Maintenance guide]`;
            const children = "Keep the *gauge* still.\n\n* Record the time.\n* Store the reading.\n";
            const quote = `[quote,Avery Lane,'${citation}']\n____\n${children}____`;
            const body = `Retain the introduction.\n\n${quote}\n\nKeep this closing note.\n`;
            const bytes = text => documentBytes(title, "", text, "crlf");
            const original = bytes(body);
            const unwrapped = body.replace(quote, `${children}\n— Avery Lane, ${citation}`);
            const expected = bytes(unwrapped);
            const canvas = preview(page);
            const credit = canvas.locator(".paragraph p").filter({hasText: "Maintenance guide"});
            const form = page.getByRole("form", {name: "Remove quote wrapper and keep credit", exact: true});
            const openAction = async () => {
                await canvas.getByText("Keep the gauge still.", {exact: true}).click();
                const organize = page.getByText("Organize container", {exact: true});
                if (!await organize.evaluate(summary => summary.parentElement.open)) await organize.click();
                await page.getByRole("button", {name: "Remove quote wrapper and keep credit…", exact: true}).click();
                await form.waitFor();
            };
            const checkPublication = async author => {
                if (!publishedPdf) return;
                const pdf = await publishedPdf(page);
                const text = extractPdfText(pdf).replace(/\s+/g, " ");
                assert(text.includes(`Keep the gauge still. • Record the time. • Store the reading. — ${author}, Maintenance guide Keep this closing note.`), text);
                if (process.env.PDF_GEOMETRY_PYTHON) assert.deepEqual(pdfLinkReport(pdf).urls, [uri]);
            };

            await open(page, "remove-quote-keep-credit", original, title);
            const linkedCredit = canvas.locator(".quoteblock cite").getByRole("link", {name: "Maintenance guide", exact: true});
            assert.equal(await linkedCredit.getAttribute("href"), uri);
            await checkPublication("Avery Lane");

            await openAction();
            await page.keyboard.press("Escape");
            await form.waitFor({state: "hidden"});
            assertSaved("cancel removing the quote wrapper", original, await save(page));

            await openAction();
            await form.getByRole("button", {name: "Remove wrapper and keep credit", exact: true}).click();
            await form.waitFor({state: "hidden"});
            await canvas.locator(".quoteblock").waitFor({state: "detached"});
            assert.equal(await credit.getAttribute("contenteditable"), "true");
            assert.equal(await credit.getByRole("link", {name: "Maintenance guide", exact: true}).getAttribute("href"), uri);
            assert.equal(await canvas.locator(".ulist li").count(), 2);
            assertSaved("lift the exact quote content and its original credit as a paragraph", expected, await save(page));
            await checkPublication("Avery Lane");
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the entire quote unwrap", original, await save(page));
            await linkedCredit.waitFor();

            await open(page, "lifted-quote-credit-reopened", expected, title);
            assert(await selectText(credit, "Avery", true));
            await page.keyboard.insertText("Maya");
            const revised = bytes(unwrapped.replace("Avery Lane", "Maya Lane"));
            assertSaved("reopen and edit the author in the ordinary credit paragraph", revised, await save(page));
            assert.equal(await credit.getByRole("link", {name: "Maintenance guide", exact: true}).getAttribute("href"), uri);
        },
    }, {
        id: "remove-container-wrapper-and-keep-title",
        async run(page) {
            const heading = "Gauge instructions";
            const content = "Wake the instrument.\n\n* Record the time.\n* Store the reading.\n";
            const anchor = "[[station-check,Station check]]";
            const caption = "Check the *gauge*.";
            const container = `${anchor}\n.${caption}\n====\n${content}====`;
            const body = `See <<station-check>>.\n\n<<<\n\n${container}\n\nKeep this closing note.\n`;
            const bytes = text => documentBytes(heading, "", text, "crlf");
            const original = bytes(body);
            const unwrapped = body.replace(container, `${anchor}\n${caption}\n\n${content.trimEnd()}`);
            const expected = bytes(unwrapped);
            const frame = preview(page);
            const title = frame.locator(".paragraph#station-check > p");
            await open(page, "remove-container-keep-title", original, heading);
            const checkPdf = async (label, captioned) => {
                if (!publishedPdf) return;
                const pdf = await publishedPdf(page);
                const text = extractPdfText(pdf).replace(/\s+/g, " ");
                assert(text.includes(`${captioned ? "Example 1. " : ""}${label} Wake the instrument.`), text);
                if (process.env.PDF_GEOMETRY_PYTHON) assert.deepEqual(pdfLinkReport(pdf).links, [[0, "station-check", 1]]);
            };
            await checkPdf("Check the gauge.", true);

            await frame.getByText("Wake the instrument.", { exact: true }).click();
            await page.getByText("Organize container", { exact: true }).click();
            await page.getByRole("button", { name: "Remove wrapper and keep title", exact: true }).click();
            await title.waitFor();
            assert.equal(await title.getAttribute("contenteditable"), "true");
            assert.equal(await title.locator("strong").textContent(), "gauge");
            assert.equal(await frame.getByRole("link", { name: "Station check", exact: true }).getAttribute("href"), "#station-check");
            assertSaved("keep the original anchor, styled title and block children", expected, await save(page));
            await checkPdf("Check the gauge.", false);

            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo wrapper removal and title conversion together", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            assertSaved("redo the title conversion", expected, await save(page));

            await open(page, "container-title-reopened", expected, heading);
            assert(await selectText(title, "Check", true));
            await page.keyboard.insertText("Inspect");
            assertSaved("edit the title as a regular paragraph after reopening", bytes(unwrapped.replace("Check the *gauge*", "Inspect the *gauge*")), await save(page));
            await checkPdf("Inspect the gauge.", false);
        },
    }, {
        id: "preserve-an-automatic-title-link-when-removing-a-wrapper",
        async run(page) {
            const heading = "Inspection";
            const fragment = "[#meter]\n.Read the dial\n====\nCheck twice.\n====";
            const body = "See <<meter>>.\n\n<<<\n\n" + fragment + "\n\nAfterwards.\n";
            const draft = content => documentBytes(heading, "", content, "crlf");
            const original = draft(body);
            const unwrapped = body.replace(fragment, "[#meter,reftext=\"Read the dial\"]\nRead the dial\n\nCheck twice.");
            const frame = preview(page);
            const link = frame.getByRole("link", {name: "Read the dial", exact: true});
            await open(page, "automatic-title-link", original, heading);
            assert.equal(await link.getAttribute("href"), "#meter");
            await frame.getByText("Check twice.", {exact: true}).click();
            await page.getByText("Organize container", {exact: true}).click();
            await page.getByRole("button", {name: "Remove wrapper and keep title", exact: true}).click();
            const title = frame.locator(".paragraph#meter > p");
            await title.waitFor();
            const saved = await save(page);
            assertSaved("retain the original cross-reference label and spelling of the ID", draft(unwrapped), saved);
            assert.equal(await link.getAttribute("href"), "#meter");
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("restore the titled example and implicit label", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo the conversion", saved, await save(page));
            await open(page, "reopen-automatic-title-link", saved, heading);
            assert(await selectText(title, "Read", true));
            await page.keyboard.insertText("Inspect");
            assertSaved("keep the original link label while editing the new paragraph",
                draft(unwrapped.replace("\nRead the dial\n", "\nInspect the dial\n")), await save(page));
            assert.equal(await link.getAttribute("href"), "#meter");
            if (publishedPdf) {
                const pdf = await publishedPdf(page);
                assert.match(extractPdfText(pdf).replace(/\s+/g, " "), /See Read the dial\.[\s\S]*Inspect the dial Check twice\./);
                if (process.env.PDF_GEOMETRY_PYTHON) assert.deepEqual(pdfLinkReport(pdf).links, [[0, "meter", 1]]);
            }
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "keep-pagination-when-removing-a-titled-example",
        async run(page) {
            const title = "Calibration readings";
            const bytes = part => documentBytes(title, "", "See <<meter>>.\n\n" + part + "\n\nClosing note.\n", "crlf");
            const original = bytes("[#meter.inspection%unbreakable]\n.Read the dial\n====\nCheck twice.\n====");
            const promoted = '[#meter.inspection,reftext="Read the dial"]\nRead the dial\n\nCheck twice.';
            const grouped = bytes("[%unbreakable]\n--\n" + promoted + "\n--");
            const canvas = preview(page);
            await open(page, "keep-example-pagination", original, title);
            await canvas.getByText("Check twice.", {exact: true}).click();
            await page.getByText("Organize container", {exact: true}).click();
            await page.getByRole("button", {name: "Remove wrapper and keep title", exact: true}).click();
            const group = canvas.locator(".openblock");
            const caption = group.locator(".paragraph#meter.inspection p");
            await caption.waitFor();
            assert.equal(await caption.getAttribute("contenteditable"), "true");
            assert.equal(await group.getByText("Closing note.", {exact: true}).count(), 0);
            assertSaved("retain page flow, link label and role after removing the example", grouped, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("restore the titled example and option together", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            await open(page, "reopen-preserved-pagination", await save(page), title);
            assert.equal(await canvas.getByRole("link", {name: "Read the dial", exact: true}).getAttribute("href"), "#meter");
            if (publishedPdf) {
                const text = extractPdfText(await publishedPdf(page)).replace(/\s+/g, " ");
                assert.match(text, /Read the dial Check twice\. Closing note\./);
            }
            await caption.click();
            await page.getByText("Organize container", {exact: true}).click();
            await page.getByRole("button", {name: "Remove wrapper", exact: true}).click();
            assertSaved("remove just the remaining pagination group", bytes(promoted), await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "keep-title-roles-and-cross-reference-when-removing-a-wrapper",
        async run(page) {
            const heading = "Calibration";
            const fragment = "[#meter.inspection.detail]\n.Read the dial\n====\nCheck twice.\n====";
            const bytes = part => documentBytes(heading, "", "See <<meter>>.\n\n<<<\n\n" + part + "\n\nClosing note.\n", "crlf");
            const original = bytes(fragment);
            const expected = bytes("[#meter.inspection.detail,reftext=\"Read the dial\"]\nRead the dial\n\nCheck twice.");
            const frame = preview(page);
            const title = frame.locator(".paragraph#meter.inspection.detail > p");
            await open(page, "styled-title-link", original, heading);
            await frame.getByText("Check twice.", {exact: true}).click();
            await page.getByText("Organize container", {exact: true}).click();
            await page.getByRole("button", {name: "Remove wrapper and keep title", exact: true}).click();
            await title.waitFor();
            assert.equal(await title.getAttribute("contenteditable"), "true");
            assertSaved("carry both roles and preserve the generated link label", expected, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("restore the roles to their original example", original, await save(page));
            await open(page, "reopen-styled-title-link", expected, heading);
            assert.equal(await title.textContent(), "Read the dial");
            assert.equal(await frame.getByRole("link", {name: "Read the dial", exact: true}).getAttribute("href"), "#meter");
            if (publishedPdf) {
                const pdf = await publishedPdf(page);
                assert.match(extractPdfText(pdf).replace(/\s+/g, " "), /See Read the dial\.[\s\S]*Read the dial Check twice\./);
                if (process.env.PDF_GEOMETRY_PYTHON) assert.deepEqual(pdfLinkReport(pdf).links, [[0, "meter", 1]]);
            }
        },
    }, {
        id: "remove-titled-quote-wrapper-and-keep-credit",
        async run(page) {
            const heading = "Gauge instructions";
            const url = "https://example.invalid/field-notes";
            const citation = `${url}[Field notes]`;
            const title = "Pump observations";
            const prose = "Wake the *instrument* before measuring.";
            const quote = `.${title}\n[quote,Avery Lane,'${citation}']\n____\n${prose}\n____`;
            const body = `Retain the introduction.\n\n${quote}\n\nKeep this closing note.\n`;
            const original = documentBytes(heading, "", body, "crlf");
            const expected = documentBytes(heading, "", body.replace(quote, `${title}\n\n${prose}\n\n— Avery Lane, ${citation}`), "crlf");
            await open(page, "remove-titled-quote-keep-credit", original, heading);
            await preview(page).getByText("Wake the instrument before measuring.", { exact: true }).click();
            await page.getByText("Organize container", { exact: true }).click();
            await page.getByRole("button", { name: "Remove wrapper and keep title", exact: true }).click();
            await preview(page).locator(".quoteblock").waitFor({ state: "detached" });
            await preview(page).locator(".paragraph p").getByText(title, { exact: true }).waitFor();
            assert.equal(await preview(page).getByRole("link", { name: "Field notes", exact: true }).getAttribute("href"), url);
            assertSaved("keep both the quote title and the linked credit", expected, await save(page));
            if (publishedPdf) {
                const pdf = await publishedPdf(page);
                assert.match(extractPdfText(pdf).replace(/\s+/g, " "), /Pump observations Wake the instrument before measuring\. — Avery Lane, Field notes/);
                if (process.env.PDF_GEOMETRY_PYTHON) assert.deepEqual(pdfLinkReport(pdf).urls, [url]);
            }
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("restore the title, attribution and matching quote delimiters in one Undo", original, await save(page));
            await open(page, "titled-quote-unwrapped-reopened", expected, heading);
            assert.equal(await preview(page).getByText(title, { exact: true }).getAttribute("contenteditable"), "true");
        },
    }];
}
