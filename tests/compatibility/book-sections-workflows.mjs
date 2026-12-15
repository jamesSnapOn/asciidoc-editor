import assert from "node:assert/strict";

const bookMatter = ["Acknowledgments", "Dedication", "Colophon"];

async function openSectionForm(page, canvas, title) {
    await canvas.getByRole("heading", { name: title, exact: true }).click();
    await page.getByRole("button", { name: "Section properties", exact: true }).click();
    return page.getByRole("form", { name: "Section properties", exact: true });
}

async function applyStyle(form, style) {
    await form.getByLabel("Section style", { exact: true }).selectOption({ label: style });
    await form.getByRole("button", { name: "Apply section style", exact: true }).click();
    try {
        await form.waitFor({ state: "hidden" });
    } catch (error) {
        const alerts = await form.getByRole("alert").allTextContents();
        if (alerts.length) throw new Error(alerts.join("\n"), { cause: error });
        throw error;
    }
}

async function openAddSection(page) {
    await page.getByRole("button", { name: "Add section", exact: true }).click();
    return page.locator("form.link-panel");
}

async function addSection(form, title, style) {
    await form.getByLabel("Section style", { exact: true }).selectOption({ label: style });
    await form.getByLabel("Text", { exact: true }).fill(title);
    await form.getByRole("button", { name: "Add section", exact: true }).click();
    await form.waitFor({ state: "hidden" });
}

async function options(form) {
    return form.getByLabel("Section style", { exact: true }).locator("option").allTextContents();
}

export function bookSectionsWorkflows({open, save, assertSaved, documentBytes, preview, dragBetweenText, publishedPages}) {
    return [{
        id: "drag-across-a-list-to-offscreen-paragraphs",
        async run(page) {
            const title = "Long inspection";
            const intro = "Measure the pressure.";
            const last = "Close the valve.";
            const steps = Array.from({length: 24}, (_, index) => "* Check gauge " + (index + 1) + ".").join("\n");
            const selected = [intro, steps, last].join("\n\n");
            const bytes = body => documentBytes(title, "", body + "\n\nOutside the group.\n", "crlf");
            const original = bytes(selected);
            const bounded = async (label, operation, milliseconds = 1500) => {
                let timer;
                try {
                    return await Promise.race([operation, new Promise((_, reject) => {
                        timer = setTimeout(() => reject(new Error("Offscreen drag stalled during " + label)), milliseconds);
                    })]);
                } finally {
                    clearTimeout(timer);
                }
            };
            await open(page, "offscreen-keep-group", original, title);
            const canvas = preview(page);
            const first = canvas.getByText(intro, {exact: true});
            const end = canvas.getByText(last, {exact: true});
            const iframe = await page.locator(".preview > iframe").boundingBox();
            const point = async paragraph => {
                const rect = await paragraph.boundingBox();
                return {x: rect.x + 52, y: rect.y + rect.height / 2};
            };
            const from = await point(first);
            const bottom = iframe.y + iframe.height;
            assert((await point(end)).y > bottom, "the final paragraph starts below the visible canvas");
            // Hold at the frame edge without further move events. Chromium
            // clips native selection at the first editable host.
            const pointer = await bounded("pointer setup", page.context().newCDPSession(page));
            const send = (type, x, y, button, buttons) => bounded(type + " at " + Math.round(y), pointer.send("Input.dispatchMouseEvent", {
                type, x, y, button, buttons, clickCount: 1,
            }));
            let released = false;
            try {
                await send("mouseMoved", from.x, from.y, "none", 0);
                await send("mousePressed", from.x, from.y, "left", 1);
                for (let step = 1; step <= 16; step++) {
                    await send("mouseMoved", from.x, from.y + (bottom - 6 - from.y) * step / 16, "left", 1);
                }
                const deadline = Date.now() + 3500;
                for (;;) {
                    const state = await bounded("checking the scroll position", end.evaluate(el => {
                        const doc = el.ownerDocument;
                        const viewport = doc.scrollingElement;
                        return {top: viewport.scrollTop, max: viewport.scrollHeight - viewport.clientHeight,
                            focused: doc.hasFocus(), selection: doc.getSelection().toString().slice(-60)};
                    }));
                    if (state.top >= state.max - 1) break;
                    if (Date.now() > deadline) throw new Error("Drag stopped before the final paragraph " + JSON.stringify(state));
                    await new Promise(resolve => setTimeout(resolve, 75));
                }
                const to = await bounded("locating final paragraph", point(end));
                await send("mouseMoved", to.x, to.y, "left", 1);
                await send("mouseReleased", to.x, to.y, "left", 0);
                released = true;
            } finally {
                if (!released) await send("mouseReleased", from.x, bottom - 6, "left", 0).catch(() => {});
                await bounded("pointer cleanup", pointer.detach()).catch(() => {});
            }
            assert(await bounded("checking the final selection",
                end.evaluate(el => el.contains(el.ownerDocument.getSelection().getRangeAt(0).endContainer))));
            await page.getByRole("button", {name: "Keep selection together in PDF", exact: true}).click();
            await canvas.locator(".openblock").getByText(last, {exact: true}).waitFor();
            assertSaved("include each selected block across the scroll", bytes("[%unbreakable]\n--\n" + selected + "\n--"), await save(page));
            await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
            assertSaved("undo the offscreen selection edit", original, await save(page));
            assert.equal(await page.locator("textarea.source").isVisible(), false);
        },
    }, {
        id: "extend-a-pdf-group-to-include-the-preceding-paragraph",
        async run(page) {
            const title = "Calibration readings";
            const beginning = "Record these readings.";
            const items = ".Readings\n* First\n* Second";
            const bytes = body => documentBytes(title, "", body + "\n\nLeave this outside.\n", "crlf");
            const grouped = bytes("[%unbreakable]\n--\n" + beginning + "\n\n" + items + "\n--");
            const canvas = preview(page);
            for (const metadata of ["", "[%unbreakable]\n"]) {
                const original = bytes(beginning + "\n\n" + metadata + "--\n" + items + "\n--");
                await open(page, "extend-pdf-group", original, title);
                await canvas.getByText(beginning, {exact: true}).click();
                await page.getByText("Organize block", {exact: true}).click();
                await page.getByRole("button", {name: "Keep with next block in PDF", exact: true}).click();
                const group = canvas.locator(".openblock");
                await group.getByText(beginning, {exact: true}).waitFor();
                assert.equal(await group.count(), 1);
                assert.equal(await group.locator(".ulist li").count(), 2);
                assert.equal(await group.getByText("Leave this outside.", {exact: true}).count(), 0);
                assertSaved("extend one group without nesting open blocks or changing the list", grouped, await save(page));
                await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
                assertSaved("restore the exact original grouping", original, await save(page));
                await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
                assertSaved("redo grouping", grouped, await save(page));
                await open(page, "extended-pdf-group-reopened", grouped, title);
                await group.getByText(beginning, {exact: true}).waitFor();
                assert.equal(await page.locator("textarea.source").isVisible(), false);
            }
            if (publishedPages) {
                const pages = await publishedPages(page);
                assert(pages.some(text => text.includes(beginning) && text.includes("Second")));
            }
        },
    }, {
        id: "keep-selected-neighboring-blocks-together-in-pdf",
        async run(page) {
            const title = "Gauge report";
            const canvas = preview(page);
            for (const selectRange of [false, true]) {
                const attrs = ":pdf-theme: default\n:pdf-page-size: " + (selectRange ? "[420,320]" : "[360,300]") + "\n:pdf-page-margin: 28\n";
                const lead = Array.from({length: selectRange ? 6 : 5}, (_, i) => "Preparation line " + (i + 1) + ".").join(" +\n");
                const intro = "Measure the pressure.";
                const steps = "* Use the blue scale.\n* Note the display.\n* Record both values.\n* Check the result.";
                const last = "Close the valve.";
                const group = [intro, steps, ...(selectRange ? [last] : [])].join("\n\n");
                const bytes = selection => documentBytes(title, attrs, [lead, selection, ...(selectRange ? [] : [last]), "Outside the group.\n"].join("\n\n"), "crlf");
                const original = bytes(group);
                const grouped = bytes("[%unbreakable]\n--\n" + group + "\n--");
                const first = canvas.getByText(intro, {exact: true});
                const end = canvas.getByText(last, {exact: true});
                const shell = canvas.locator(".openblock");
                const placement = async () => {
                    const pages = await publishedPages(page);
                    return [intro, selectRange ? last : "Check the result."].map(label => pages.findIndex(text => text.includes(label)));
                };
                await open(page, "keep-neighboring-blocks", original, title);
                if (publishedPages) assert.deepEqual(await placement(), [0, 1]);
                if (selectRange) {
                    // This page starts with six hard lines. Scroll the
                    // four-item list into the middle of the normal canvas
                    // before measuring either end of the drag.
                    await canvas.locator(".ulist").evaluate(el => el.scrollIntoView({block: "center", behavior: "instant"}));
                    for (const paragraph of [first, end]) {
                        assert(await paragraph.evaluate(el => {
                            const rect = el.getBoundingClientRect();
                            return rect.top >= 0 && rect.bottom < el.ownerDocument.defaultView.innerHeight;
                        }), "the selected paragraph is fully visible inside the editor");
                    }
                    await dragBetweenText(page, first, 3, end, 6);
                    assert(await end.evaluate(el => el.contains(el.ownerDocument.getSelection().getRangeAt(0).endContainer)),
                        "the selection extends through the list into the final paragraph");
                    await page.getByRole("button", {name: "Keep selection together in PDF", exact: true}).click();
                } else {
                    await first.click();
                    await page.getByText("Organize block", {exact: true}).click();
                    await page.getByRole("button", {name: "Keep with next block in PDF", exact: true}).click();
                }
                await shell.getByText(intro, {exact: true}).waitFor();
                assert.equal(await shell.locator("li").count(), 4);
                assert.equal(await shell.getByText(last, {exact: true}).count(), Number(selectRange));
                const saved = await save(page);
                assertSaved("enclose exactly the requested paragraphs and list", grouped, saved);
                if (publishedPages) assert.deepEqual(await placement(), [1, 1]);
                await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
                assertSaved("undo grouping", original, await save(page));
                await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
                assertSaved("redo grouping", grouped, await save(page));
                await open(page, "reopen-neighboring-blocks", saved, title);
                await first.click();
                await page.getByText("Organize container", {exact: true}).click();
                await page.getByRole("button", {name: "Remove wrapper", exact: true}).click();
                await shell.waitFor({state: "detached"});
                assertSaved("remove the pagination group only", original, await save(page));
                if (publishedPages) assert.deepEqual(await placement(), [0, 1]);
                assert.equal(await page.locator("textarea.source").isVisible(), false);
            }
        },
    }, {
        id: "keep-an-ordinary-paragraph-or-list-together-in-pdf",
        async run(page) {
            const title = "Gauge report";
            const attrs = ":pdf-theme: default\n:pdf-page-size: [360,300]\n:pdf-page-margin: 28\n";
            const lead = Array.from({length: 5}, (_, index) => `Preparation line ${index + 1}.`).join(" +\n") + "\n\n";
            const note = "Check the last note.  \n";
            const canvas = preview(page);
            for (const list of [false, true]) {
                const lines = Array.from({length: 7}, (_, index) => `${list ? "* " : ""}Read measurement ${index + 1}.`);
                const block = lines.join(list ? "\n" : " +\n") + "\n";
                const original = documentBytes(title, attrs, `${lead}${block}\n${note}`, "crlf");
                const grouped = documentBytes(title, attrs, `${lead}[%unbreakable]\n--\n${block}--\n\n${note}`, "crlf");
                const at = canvas.locator(list ? ".ulist" : ".paragraph p").filter({hasText: "Read measurement 1."});
                const form = page.getByRole("form", {name: "Block properties", exact: true});
                const settings = async () => {
                    await at.click();
                    await page.getByRole("button", {name: "Block properties", exact: true}).click();
                    return form.getByLabel("Keep together in PDF", {exact: true});
                };
                const apply = async () => {
                    await form.getByRole("button", {name: "Apply block properties", exact: true}).click();
                    try {
                        await form.waitFor({state: "hidden"});
                    } catch (error) {
                        const alerts = await form.getByRole("alert").allTextContents();
                        if (alerts.length) throw new Error(alerts.join("\n"), {cause: error});
                        throw error;
                    }
                };
                const placement = async () => {
                    const pages = await publishedPages(page);
                    return [pages.findIndex(text => text.includes("Read measurement 1.")),
                        pages.findIndex(text => text.includes("Read measurement 7."))];
                };
                await open(page, "measure-a-split-block", original, title);
                if (publishedPages) assert.deepEqual(await placement(), [0, 1]);
                await (await settings()).check();
                await apply();
                if (publishedPages) assert.deepEqual(await placement(), [1, 1]);
                assertSaved("wrap only the selected paragraph or list for publication", grouped, await save(page));
                await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
                assertSaved("undo the layout grouping as one operation", original, await save(page));
                await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
                await open(page, "reopen-layout-group", grouped, title);
                const selected = await settings();
                assert.equal(await selected.isChecked(), true);
                await selected.uncheck();
                await selected.press("Escape");
                assertSaved("cancel removing the layout group", grouped, await save(page));
                await (await settings()).uncheck();
                await apply();
                assertSaved("remove only the layout wrapper", original, await save(page));
                if (publishedPages) assert.deepEqual(await placement(), [0, 1]);
                assert.equal(await page.locator("textarea.source").isVisible(), false);
            }
        },
    }, {
        id: "keep-a-section-or-discrete-heading-with-its-next-block-in-pdf",
        async run(page) {
            const title = "Gauge report";
            const heading = "Gauge observations";
            const attrs = ":pdf-theme: default\n:pdf-page-size: [360,300]\n:pdf-page-margin: 28\n";
            const lead = "Read <<checking,the findings>>.\n\nPreparation line 1. +\nPreparation line 2. +\nPreparation line 3.\n\n";
            const content = `== ${heading}  \n\n[source%unbreakable,text]\n----\nRead each measurement.\nRecord the displayed value.\nConfirm that the gauge is steady.\nCompare the reference mark.\nFinish the test.\n----\n`;
            const pdfPages = async () => {
                if (!publishedPages) return null;
                const pages = await publishedPages(page);
                return [pages.findIndex(text => text.includes(heading)),
                    pages.findIndex(text => text.includes("Read each measurement."))];
            };
            const canvas = preview(page);
            for (const style of ["[.check]\n", "[discrete.check]\n"]) {
                const prefix = `${lead}[[checking]]\n${style}`;
                const original = documentBytes(title, attrs, prefix + content, "crlf");
                const revised = documentBytes(title, attrs, prefix + "[%breakable]\n" + content, "crlf");
                await open(page, "measure-orphaned-heading", original, title);
                if (publishedPages) assert.deepEqual(await pdfPages(), [0, 1]);
                const show = () => openSectionForm(page, canvas, heading);
                const toggle = form => form.getByLabel("Keep heading with next content in PDF", {exact: true});
                let form = await show();
                await toggle(form).check({timeout: 3500});
                await toggle(form).press("Escape");
                await form.waitFor({state: "hidden"});
                assertSaved("cancel the pagination setting", original, await save(page));

                form = await show();
                assert.equal(await toggle(form).isChecked(), false);
                await toggle(form).check();
                await applyStyle(form, style.startsWith("[discrete") ? "Discrete heading" : "Section");
                assertSaved("add only the heading's pagination option", revised, await save(page));
                assert.equal(await canvas.getByRole("link", {name: "the findings", exact: true}).getAttribute("href"), "#checking");
                if (publishedPages) assert.deepEqual(await pdfPages(), [1, 1]);

                await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
                assertSaved("undo the added heading option", original, await save(page));
                await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
                await open(page, "reopen-heading-pagination", revised, title);
                form = await show();
                assert.equal(await toggle(form).isChecked(), true);
                await toggle(form).uncheck();
                await applyStyle(form, style.startsWith("[discrete") ? "Discrete heading" : "Section");
                assertSaved("restore template pagination while keeping the authored style and anchor", original, await save(page));
                if (publishedPages) assert.deepEqual(await pdfPages(), [0, 1]);
                assert.equal(await page.locator("textarea.source").isVisible(), false);
            }
        },
    }, {
        id: "article-abstract-without-source",
        async run(page) {
            const title = "Field checklist";
            const body = "Original preamble.\n\n[[scope]]\n== Scope\n\nScope statement.\n\n== Work\n\nWork statement.\n";
            const original = documentBytes(title, "", body, "crlf");
            const changed = documentBytes(title, "", body.replace("== Scope", "[abstract]\n== Scope"), "crlf");
            const inserted = documentBytes(title, "", body.replace("[[scope]]", "[abstract]\n== Summary\n\n[[scope]]"), "crlf");
            await open(page, "article-abstract", original, title);
            const canvas = preview(page);
            let form = await openSectionForm(page, canvas, "Work");
            const later = await options(form);
            assert(!later.includes("Abstract"));
            for (const style of bookMatter) assert(!later.includes(style));
            await page.keyboard.press("Escape");
            form = await openSectionForm(page, canvas, "Scope");
            await applyStyle(form, "Abstract");
            await canvas.locator("#scope").waitFor();
            assertSaved("style the existing first article section", changed, await save(page));
            if (publishedPages) {
                assert.match((await publishedPages(page)).join("\n"),
                    /Original preamble\.[\s\S]*Scope[\s\S]*Scope statement\.[\s\S]*Work[\s\S]*Work statement\./);
            }
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the article section style", original, await save(page));
            form = await openAddSection(page);
            for (const style of bookMatter) assert(!(await options(form)).includes(style));
            await addSection(form, "Summary", "Abstract");
            await canvas.getByRole("heading", { name: "Summary", exact: true }).waitFor();
            assertSaved("add the article abstract before the first section and below the preamble", inserted, await save(page));
            await open(page, "article-abstract-reopened", inserted, title);
            form = await openSectionForm(page, canvas, "Summary");
            assert.equal(await form.getByLabel("Section style", { exact: true }).inputValue(), "Abstract");
        },
    }, {
        id: "book-matter-without-source",
        async run(page) {
            const title = "Workshop book";
            const attrs = ":doctype: book\n";
            const body = "[[keep]]\n== Instructions\n\nInstructions remain intact.\n";
            const original = documentBytes(title, attrs, body);
            const added = documentBytes(title, attrs, "[dedication]\n== For the field crew\n\n" + body);
            const changed = documentBytes(title, attrs, "[acknowledgments]\n== For the field crew\n\n" + body);
            await open(page, "book-matter", original, title);
            const canvas = preview(page);
            let form = await openAddSection(page);
            for (const style of bookMatter) assert((await options(form)).includes(style));
            await addSection(form, "For the field crew", "Dedication");
            await canvas.getByRole("heading", { name: "For the field crew", exact: true }).waitFor();
            assertSaved("add the single-part dedication before the first chapter", added, await save(page));
            form = await openSectionForm(page, canvas, "For the field crew");
            await applyStyle(form, "Acknowledgments");
            assertSaved("change dedication to acknowledgments", changed, await save(page));
            await open(page, "book-matter-reopened", changed, title);
            form = await openSectionForm(page, canvas, "For the field crew");
            assert.equal(await form.getByLabel("Section style", { exact: true }).inputValue(), "Acknowledgments");
            await page.keyboard.press("Escape");
            if (publishedPages) {
                assert.match((await publishedPages(page)).join("\n"), /For the field crew[\s\S]*Instructions[\s\S]*Instructions remain intact\./);
            }
        },
    }, {
        id: "multipart-book-matter-without-source",
        async run(page) {
            const title = "Workshop volumes";
            const attrs = ":doctype: book\n";
            const body = "= Preparation\n\n[[first]]\n== First chapter\n\nPreparation text.\n\n= Practice\n\n[[second]]\n== Second chapter\n\nPractice text.\n";
            const original = documentBytes(title, attrs, body, "crlf");
            const appendedBody = body + "\n[colophon]\n= Publishing record\n";
            const appended = documentBytes(title, attrs, appendedBody, "crlf");
            const expected = documentBytes(title, attrs, appendedBody.replace("== First chapter", "[abstract]\n== First chapter"), "crlf");
            await open(page, "multipart-book-matter", original, title);
            const canvas = preview(page);
            let form = await openSectionForm(page, canvas, "Preparation");
            const partOptions = await options(form);
            assert(!partOptions.includes("Abstract"));
            for (const style of bookMatter) assert(!partOptions.includes(style));
            await page.keyboard.press("Escape");
            form = await openAddSection(page);
            await addSection(form, "Publishing record", "Colophon");
            await canvas.getByRole("heading", { name: "Publishing record", exact: true }).waitFor();
            assertSaved("add a top-level colophon after both book parts", appended, await save(page));
            form = await openSectionForm(page, canvas, "First chapter");
            const chapterOptions = await options(form);
            for (const style of bookMatter) assert(!chapterOptions.includes(style));
            await applyStyle(form, "Abstract");
            assertSaved("style a chapter abstract inside its existing part", expected, await save(page));
            if (publishedPages) {
                assert.match((await publishedPages(page)).join("\n"),
                    /Preparation[\s\S]*First chapter[\s\S]*Preparation text\.[\s\S]*Practice[\s\S]*Second chapter[\s\S]*Practice text\.[\s\S]*Publishing record/);
            }
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the chapter abstract without moving the colophon", appended, await save(page));
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo the colophon without moving either part", original, await save(page));
        },
    }, {
        id: "preface-appendix-and-glossary-without-source",
        async run(page) {
            const title = "Calibration handbook";
            const attrs = ":doctype: book\n:sectnums:\n";
            const body = "[[setup]]\n== Before you start\n\nRead the setup notes.\n\n== Procedure\n\nZero the gauge.\n\n[[definitions]]\n== Technical terms\n\n[glossary]\nCalibration:: Check the gauge against the reference.\n";
            const original = documentBytes(title, attrs, body, "crlf");
            const withPreface = body.replace("== Before you start", "[preface]\n== Before you start");
            const withGlossary = withPreface.replace("== Technical terms", "[glossary]\n== Technical terms");
            const withAppendix = withGlossary + "\n[appendix]\n== Verification aids\n";
            const expected = documentBytes(title, attrs, withAppendix, "crlf");
            await open(page, "reference-sections", original, title);
            const canvas = preview(page);
            let form = await openSectionForm(page, canvas, /Before you start/);
            await applyStyle(form, "Preface");
            await canvas.locator("#setup").waitFor();
            assertSaved("format a book preface and preserve its anchor and prose",
                documentBytes(title, attrs, withPreface, "crlf"), await save(page));
            form = await openSectionForm(page, canvas, /Technical terms/);
            await applyStyle(form, "Glossary");
            await canvas.locator("#definitions").waitFor();
            assertSaved("format a glossary without rewriting its term and definition",
                documentBytes(title, attrs, withGlossary, "crlf"), await save(page));
            form = await openAddSection(page);
            const offered = await options(form);
            for (const style of ["Preface", "Glossary", "Appendix"]) assert(offered.includes(style));
            await addSection(form, "Verification aids", "Appendix");
            await canvas.getByRole("heading", { name: /Verification aids/ }).waitFor();
            assertSaved("append a numbered appendix without disturbing the preface or glossary", expected, await save(page));
            if (publishedPages) {
                assert.match((await publishedPages(page)).join("\n"),
                    /Before you start[\s\S]*Read the setup notes\.[\s\S]*1\.\s+Procedure[\s\S]*Zero the gauge\.[\s\S]*Technical terms[\s\S]*Calibration[\s\S]*Check the gauge against the reference\.[\s\S]*Appendix A:\s*Verification aids/);
            }
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo only the appended appendix", documentBytes(title, attrs, withGlossary, "crlf"), await save(page));
            await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
            await open(page, "reference-sections-reopened", await save(page), title);
            for (const [heading, style] of [
                [/Before you start/, "Preface"],
                [/Technical terms/, "Glossary"],
                [/Verification aids/, "Appendix"],
            ]) {
                form = await openSectionForm(page, canvas, heading);
                assert.equal(await form.getByLabel("Section style", { exact: true }).inputValue(), style);
                await form.getByRole("button", { name: "Cancel", exact: true }).click();
                await form.waitFor({ state: "hidden" });
            }
            assertSaved("reopen all three source-backed section styles", expected, await save(page));
            const appendix = canvas.getByRole("heading", { name: /Verification aids/ });
            assert(await appendix.evaluate(element => element.isContentEditable));
            await appendix.click();
            await page.keyboard.press("End");
            await page.keyboard.insertText(" and tools");
            assertSaved("edit the appendix title without importing the generated caption into source",
                documentBytes(title, attrs, withAppendix.replace("Verification aids", "Verification aids and tools"), "crlf"),
                await save(page));
        },
    }, {
        id: "custom-appendix-heading-without-source",
        async run(page) {
            const title = "Field handbook";
            const attrs = ":appendix-caption: Supplement\n:sectlinks:\n";
            const body = "[appendix#settings]\n== *Settings* reference\n\nKeep this explanation.\n";
            const original = documentBytes(title, attrs, body, "crlf");
            const revised = documentBytes(title, attrs, body.replace("reference", "reference card"), "crlf");
            await open(page, "custom-appendix-caption", original, title);
            const canvas = preview(page);
            const heading = canvas.locator("h2#settings");
            await heading.getByText("Settings", { exact: true }).waitFor();
            assert.match(await heading.innerText(), /Supplement A:\s*Settings reference/);
            assert(await heading.evaluate(element => element.isContentEditable));
            const text = heading.getByRole("link", { name: /Supplement A:/ });
            assert.equal(await text.getAttribute("href"), "#settings");
            await heading.click();
            await page.keyboard.press("End");
            await page.keyboard.insertText(" card");
            assertSaved("edit a linked, formatted appendix title while keeping its custom caption", revised, await save(page));
            if (publishedPages) {
                assert.match((await publishedPages(page)).join("\n"), /Supplement A:\s*Settings reference card[\s\S]*Keep this explanation\./);
            }
            await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
            assertSaved("undo an appendix title change", original, await save(page));
        },
    }];
}
