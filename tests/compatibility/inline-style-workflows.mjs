import { chooseCommand } from "./editor-workflow.mjs";
import assert from "node:assert/strict";

export function inlineStyleWorkflows({open, save, assertSaved, documentBytes, preview, selectText, publishedPages}) {
    const monospace = "Monospace (ctrl+E)";
    const partialWords = [
        ["bold", "Bold (ctrl+B)", "strong, b", "spec", "**"],
        ["italic", "Italic (ctrl+I)", "em, i", "inspec", "__"],
        ["monospace", monospace, "code", "tion", "``"],
    ].map(([style, command, selector, selected, delimiter]) => ({
        id: `format-part-of-a-word-as-${style}`, command, selector, selected,
        before: "Complete the inspection first.",
        after: `Complete the ${"inspection".replace(selected, delimiter + selected + delimiter)} first.`,
        marked: [selected], printed: "inspection",
    }));

    const scripts = [
        ["Superscript", "sup", "^"],
        ["Subscript", "sub", "~"],
    ].map(([command, selector, marker]) => ({
        id: `format-two-words-as-${command.toLowerCase()}`, command, selector,
        selected: "upper limit",
        before: "Measure the upper limit today.",
        after: `Measure the ${marker}upper&#32;limit${marker} today.`,
        marked: ["upper limit"], printed: "upper limit",
    }));

    // The local change must leave the entire link active, with the original
    // emphasis both inside and outside the selected range.
    const linked = [
        ["remove-part-of-a-highlight", "Highlight", "mark", "#abcdef#", "##ab##cd##ef##"],
        ["remove-part-of-a-code-span", monospace, "code", "`abcdef`", "``ab``cd``ef``"],
        ["add-code-inside-an-italic-link", monospace, "code", "abcdef", "ab``cd``ef"],
    ].map(([id, command, tag, before, after]) => ({
        id, command, selector: `a em ${tag}`, selected: "cd",
        before: `Read link:guide.html[_use ${before} here_] and *retain this*.`,
        after: `Read link:guide.html[_use ${after} here_] and *retain this*.`,
        marked: before === "abcdef" ? ["cd"] : ["ab", "ef"], printed: "abcdef", link: true,
    }));

    const formatting = [...partialWords, ...scripts, ...linked].map(test => ({
        id: test.id,
        async run(page) {
            const heading = "Inspection report";
            const bytes = text => documentBytes(heading, "", `${text}  \n\nKeep **this** note.\n`, "crlf");
            const original = bytes(test.before);
            const expected = bytes(test.after);
            const para = preview(page).locator(".paragraph > p").first();
            const check = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assert(await para.evaluate(p => p.isContentEditable), "the paragraph stays writable");
                assert.deepEqual(await para.locator(test.selector).allTextContents(), test.marked);
                if (test.link) {
                    const link = para.getByRole("link", {name: "use abcdef here", exact: true});
                    assert.equal(await link.getAttribute("href"), "guide.html");
                    assert.equal(await link.locator("em").textContent(), "use abcdef here");
                    assert.equal(await para.locator("strong").textContent(), "retain this");
                }
            };

            await open(page, test.id, original, heading);
            assert(await selectText(para, test.selected, true), `select the text in ${test.id}`);
            if (test.command.includes("(ctrl+")) {
                await page.getByTitle(test.command, {exact: true}).click();
            } else {
                await page.getByTitle("More text styles", {exact: true}).click();
                await page.getByRole("button", {name: test.command, exact: true}).click();
            }
            const saved = await save(page);
            assertSaved(test.id, expected, saved);
            await check();
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved(`undo ${test.id}`, original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved(`redo ${test.id}`, expected, await save(page));
            await open(page, "other-report", documentBytes("Other report", "", "Separate draft.\n"), "Other report");
            await open(page, `reopen-${test.id}`, saved, heading);
            await check();
            assertSaved(`reopen ${test.id}`, expected, await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert(printed.replace(/\s+/gu, "").includes(test.printed.replaceAll(" ", "")), printed);
                assert.doesNotMatch(printed, /[\^~`*#_]/u);
            }
        },
    }));

    const fieldMarks = [
        ["formatting", monospace, "code", "`"],
        ["bold", "Bold (ctrl+B)", "strong", "*"],
        ["italic", "Italic (ctrl+I)", "em", "_"],
        ["highlight", "Highlight", "mark", "##"],
        ["underline", "Underline", "u, span.underline", "##", "[.underline]"],
        ["strikethrough", "Strikethrough", "s, strike, span.line-through", "##", "[.line-through]"],
    ].map(([style, command, selector, delimiter, role = ""]) => ({
        id: `toggle-${style}-across-live-fields`,
        async run(page) {
            const title = "Calibration conditions";
            const phrase = "calibrate {instrument} at 20{deg}C";
            const bytes = (label, instrument = "gauge") =>
                documentBytes(title, `:instrument: ${instrument}\n`, `Please ${label} today.  \n\nRetain this note.\n`, "crlf");
            const marked = role + delimiter + phrase + delimiter;
            const toggle = async () => {
                if (command.includes("(ctrl+")) {
                    await page.getByTitle(command, {exact: true}).click();
                    return;
                }
                const button = page.getByRole("button", {name: command, exact: true});
                if (!await button.isVisible()) await page.getByTitle("More text styles", {exact: true}).click();
                await button.click();
            };
            const canvas = preview(page);
            const paragraph = canvas.locator(".paragraph p").first();
            const selectPhrase = async () => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                const selection = await paragraph.evaluate(host => {
                    host.focus();
                    const doc = host.ownerDocument;
                    const nodes = doc.createTreeWalker(host, NodeFilter.SHOW_TEXT);
                    const range = doc.createRange();
                    while (nodes.nextNode()) {
                        const text = nodes.currentNode;
                        if (text.data.includes("calibrate")) range.setStart(text, text.data.indexOf("calibrate"));
                        if (text.data.includes("C")) range.setEnd(text, text.data.indexOf("C") + 1);
                    }
                    doc.getSelection().removeAllRanges();
                    doc.getSelection().addRange(range);
                    return doc.getSelection().toString();
                });
                assert.match(selection, /^calibrate (gauge|valve) at 20°C$/);
            };
            const check = async instrument => {
                const mark = paragraph.locator(selector);
                assert.deepEqual(await mark.allTextContents(), [`calibrate ${instrument} at 20°C`]);
                assert.equal(await mark.locator('[data-edit-inline-source="{instrument}"]').textContent(), instrument);
                assert.equal(await mark.locator('[data-edit-inline-source="{deg}"]').textContent(), "°");
            };
            await open(page, "select-fields-and-text", bytes(phrase), title);
            await selectPhrase();
            await toggle();
            await check("gauge");
            const saved = await save(page);
            assertSaved("one continuous mark around both source references", bytes(marked), saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo without flattening either field", bytes(phrase), await save(page));
            await open(page, "reopen-formatted-fields", saved, title);
            await check("gauge");
            await selectPhrase();
            await toggle();
            assert.equal(await paragraph.locator(selector).count(), 0);
            assertSaved("toggle off the entire mark including the fields", bytes(phrase), await save(page));
            await open(page, "republish-with-new-fields", bytes(marked, "valve"), title);
            await check("valve");
            if (publishedPages) {
                assert.match((await publishedPages(page)).join("\n"), /calibrate valve at 20°C/);
            }
        },
    }));

    return [...formatting, ...fieldMarks, {
        id: "toggle-bold-across-literal-and-character-references",
        async run(page) {
            const title = "Bench settings";
            const phrase = "set pass:specialchars[*A* <B>] at 20&#176;C with 12&nbsp;mm clearance";
            const displayed = "set *A* <B> at 20°C with 12\u00a0mm clearance";
            const bytes = text => documentBytes(title, "", `Please ${text} here.  \n\nRetain this note.\n`, "crlf");
            const paragraph = preview(page).locator(".paragraph p").first();
            const toggle = async host => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assert.equal(await host.evaluate(element => {
                    element.closest("[contenteditable=true]").focus();
                    const doc = element.ownerDocument;
                    const range = doc.createRange();
                    range.setStart(element.firstChild, element.firstChild.data.indexOf("set"));
                    range.setEnd(element.lastChild, element.lastChild.data.indexOf("clearance") + "clearance".length);
                    doc.getSelection().removeAllRanges();
                    doc.getSelection().addRange(range);
                    return doc.getSelection().toString().replaceAll("\u00a0", " ");
                }), displayed.replaceAll("\u00a0", " "));
                await page.getByTitle("Bold (ctrl+B)", {exact: true}).click();
            };
            const check = async () => {
                const mark = paragraph.locator("strong");
                assert.deepEqual(await mark.allTextContents(), [displayed]);
                assert.equal(await mark.locator('[aria-label="Literal text"]').textContent(), "*A* <B>");
                assert.equal(await mark.locator('[data-edit-inline-source="&#176;"]').textContent(), "°");
                assert.equal(await mark.locator('[data-edit-inline-source="&nbsp;"]').textContent(), "\u00a0");
            };
            await open(page, "select-literal-and-characters", bytes(phrase), title);
            await toggle(paragraph);
            const saved = await save(page);
            assertSaved("one continuous mark around literal and authored characters", bytes(`*${phrase}*`), saved);
            await check();
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo without flattening the literal or references", bytes(phrase), await save(page));
            await open(page, "reopen-formatted-literal-and-characters", saved, title);
            await check();
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n").replace(/\s+/gu, " ");
                assert.match(printed, /set \*A\* <B> at 20°C with 12 mm clearance/);
            }
            await toggle(paragraph.locator("strong"));
            assert.equal(await paragraph.locator("strong").count(), 0);
            assertSaved("remove the formatting without rewriting a reference", bytes(phrase), await save(page));
        },
    }, {
        id: "edit-links-with-adjacent-and-space-separated-fields",
        async run(page) {
            const title = "Compatibility chart";
            const line = word => `Read link:guide.html[See {model}{revision} ${word} {model} {revision} today,role=nav].`;
            const bytes = (first, last) => documentBytes(title, ":model: LX\n:revision: 4\n",
                `${line(first)}  \n\n:revision: 8\n\n${line(last)}\n\nRetain this note.\n`, "crlf");
            const links = preview(page).locator(".paragraph a.nav");
            const check = async (first, last) => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assert.deepEqual(await links.allTextContents(), [
                    `See LX4 ${first} LX 4 today`, `See LX8 ${last} LX 8 today`,
                ]);
                assert.deepEqual(await links.locator('[data-edit-inline-source="{revision}"]').allTextContents(),
                    ["4", "4", "8", "8"]);
                assert.deepEqual(await links.locator('[data-edit-inline-source="{model}"]').allTextContents(),
                    ["LX", "LX", "LX", "LX"]);
            };
            await open(page, "adjacent-fields", bytes("or", "or"), title);
            await check("or", "or");
            assert(await selectText(links.first(), "or", true));
            await page.keyboard.insertText("and");
            const saved = await save(page);
            assertSaved("change only the first link and preserve both field spellings", bytes("and", "or"), saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the label change", bytes("or", "or"), await save(page));
            await open(page, "reopen-adjacent-fields", saved, title);
            await check("and", "or");
            assert(await selectText(links.last(), "or", true));
            await page.keyboard.insertText("versus");
            assertSaved("keep both local values and the adjacent fields intact", bytes("and", "versus"), await save(page));
            await check("and", "versus");
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /See LX4 and LX 4 today/);
                assert.match(printed, /See LX8 versus LX 8 today/);
            }
        },
    }, {
        id: "edit-a-label-with-two-identical-live-fields",
        async run(page) {
            const title = "Comparison guide";
            const bytes = (word, second = "Series 4") => documentBytes(title,
                `:primary: Series 4\n:alternate: ${second}\n`,
                `Read link:guide.html[Compare {primary} ${word} {alternate} today,role=nav] first.  \n\nRetain this note.\n`, "crlf");
            const link = preview(page).locator(".paragraph a.nav");
            const check = async (word, second) => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assert.equal(await link.textContent(), `Compare Series 4 ${word} ${second} today`);
                assert.equal(await link.locator('[data-edit-inline-source="{primary}"]').textContent(), "Series 4");
                assert.equal(await link.locator('[data-edit-inline-source="{alternate}"]').textContent(), second);
            };
            await open(page, "identical-live-link-fields", bytes("with"), title);
            await check("with", "Series 4");
            assert(await selectText(link, "with", true), "select the literal word between repeated values");
            await page.keyboard.insertText("against");
            assertSaved("preserve the two independent fields", bytes("against"), await save(page));
            await chooseCommand(page, "document", "Document attributes");
            const form = page.getByRole("form", {name: "Document attributes", exact: true});
            await form.getByLabel("Name", {exact: true}).fill("alternate");
            await form.getByLabel("Value", {exact: true}).fill("Series 5");
            await form.getByRole("button", {name: "Apply attribute", exact: true}).click();
            await form.getByRole("button", {name: "Close", exact: true}).click();
            await check("against", "Series 5");
            const saved = await save(page);
            assertSaved("change only the second live value in the form", bytes("against", "Series 5"), saved);
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo only the value change", bytes("against"), await save(page));
            await open(page, "reopen-live-comparison", saved, title);
            await check("against", "Series 5");
            if (publishedPages) assert.match((await publishedPages(page)).join("\n"), /Compare Series 4 against Series 5 today/);
        },
    }, {
        id: "format-a-label-around-a-live-attribute",
        async run(page) {
            const title = "Service references";
            const options = ',role=nav, window=_blank, title="Service handbook"';
            const text = label => `Read link:guide.html[${label}${options}] today.  \n\nKeep {series} here.\n`;
            const bytes = (label, series = "Series 4") =>
                documentBytes(title, `:series: ${series}\n`, text(label), "crlf");
            const original = bytes("Open {series} handbook");
            const formatted = bytes("Open {series} `handbook`");
            const canvas = preview(page);
            const link = canvas.locator(".paragraph a.nav");
            const check = async (series, label) => {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                assert.equal(await link.textContent(), label);
                assert.equal(await link.getAttribute("href"), "guide.html");
                assert.equal(await link.getAttribute("target"), "_blank");
                assert.equal(await link.getAttribute("title"), "Service handbook");
                assert.equal(await link.locator('[data-edit-inline-source="{series}"]').textContent(), series);
            };
            await open(page, "computed-link-label", original, title);
            await check("Series 4", "Open Series 4 handbook");
            assert(await selectText(link, "handbook", true), "select only the authored word after the field");
            await page.getByTitle(monospace, {exact: true}).click();
            assertSaved("format a label without flattening the field", formatted, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the style and retain all options", original, await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
            assertSaved("redo the label edit", formatted, await save(page));
            await open(page, "reopen-computed-link-label", formatted, title);
            await check("Series 4", "Open Series 4 handbook");
            assert.equal(await link.locator("code").textContent(), "handbook");
            assert(await selectText(link, "Open", true));
            await page.keyboard.insertText("View");
            assertSaved("revise the word before the field", bytes("View {series} `handbook`"), await save(page));
            await open(page, "same-link-with-new-value", bytes("View {series} `handbook`", "Revision B"), title);
            await check("Revision B", "View Revision B handbook");
            if (publishedPages) {
                assert.match((await publishedPages(page)).join("\n"), /View Revision B handbook/);
            }
        },
    }, {
        id: "edit-plain-paragraphs-with-padded-soft-wraps",
        async run(page) {
            const title = "Workshop checklist";
            const body = "== Settings\nChoose these settings: \n* Select model\n* Select color\n* Confirm details.\n\n"
                + "+\nChoose a fresh point. \n..Use the arrows to continue.\n\n"
                + "Read the label  \nthen record the value.\n\nLeave this alone.  \n";
            const bytes = text => documentBytes(title, "", text, "crlf");
            const paragraphs = preview(page).locator("#content .paragraph > p");
            const edits = [
                ["Select model", "Select size"],
                ["fresh", "different"],
                ["then", "and"],
            ];
            let current = body;
            await open(page, "padded-plain-paragraphs", bytes(current), title);
            for (const [before, after] of edits) {
                assert.equal(await page.locator("textarea.source").isVisible(), false);
                const paragraph = paragraphs.filter({hasText: before});
                assert(await selectText(paragraph, before, true), `edit ${before} inside the paragraph`);
                await page.keyboard.insertText(after);
                const revised = current.replace(before, after);
                assertSaved("keep all original wraps, padding and punctuation", bytes(revised), await save(page));
                await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
                assertSaved("restore the wording and every whitespace byte", bytes(current), await save(page));
                await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
                assertSaved("redo the word edit", bytes(revised), await save(page));
                current = revised;
            }
            await open(page, "reopen-padded-plain-paragraphs", bytes(current), title);
            for (const [, after] of edits) {
                assert(await selectText(paragraphs.filter({hasText: after}), after, true));
            }
            assertSaved("reopen without changing adjacent paragraphs", bytes(current), await save(page));
            if (publishedPages) {
                const printed = (await publishedPages(page)).join("\n");
                assert.match(printed, /Select size[\s\S]*different point[\s\S]*and record the value/);
            }
        },
    }];
}
