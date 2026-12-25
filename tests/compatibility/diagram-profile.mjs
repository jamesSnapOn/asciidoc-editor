import { projectService, editorDist, publisherArgs } from "./project-service.mjs";
import {writeProfileResults} from "./profile-report.mjs";
import { chooseCommand, openCommandMenu, guardProjectSource } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import {extractPdfText, pdfChecks} from "./pdf-text.mjs";
import {available, hasGem, skipSuite} from "./tools.mjs";

// Optional: diagrams need the asciidoctor-diagram gem and Java for PlantUML.
if (!pdfChecks || !await hasGem("asciidoctor-diagram") || !available("java", ["-version"])) {
    skipSuite(import.meta.filename, "Asciidoctor PDF, Poppler's pdftotext, the asciidoctor-diagram gem and Java");
}
import {execFileSync, spawn} from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const playwrightModule = process.env.PLAYWRIGHT_MODULE;
const { chromium } = await import(playwrightModule
    ? pathToFileURL(resolve(playwrightModule)).href
    : "playwright");
const root = await mkdtemp(join(tmpdir(), "asciidoc-diagram-profile-"));
const document = "manual.adoc";
const opaque = ".Imported exchange\n[plantuml,legacy,svg]\n----\n@startuml\nAlice -> Bob: Keep this message\n@enduml\n----\n";
const original = "= Manual\n\nRetain this note.\n\n" + opaque;
const sessions = [];
let browser;
try {
    await writeFile(join(root, document), original);
    const url = await start(["--require", "asciidoctor-diagram"]);
    browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? "chrome" });
    const context = await browser.newContext({ acceptDownloads: true, serviceWorkers: "block" });
    await guardProjectSource(context);
    const page = await context.newPage();
    await page.goto(url.href);
    await sourceHidden(page);
    await canvas(page).getByText("Retain this note.", { exact: true }).click();
    await canvas(page).getByText(/PlantUML|plantuml/).waitFor();
    await chooseCommand(page, "insert", "Insert sequence diagram…");
    const insert = page.getByRole("form", { name: "Insert sequence diagram", exact: true });
    await insert.getByLabel("Title", { exact: true }).fill("Shift review");
    await insert.getByLabel("Participant 1", { exact: true }).fill("Writer");
    await insert.getByLabel("Participant 2", { exact: true }).fill("Reviewer");
    await insert.getByLabel("Message 1", { exact: true }).fill("Review the draft");
    await insert.getByRole("button", { name: "Add message", exact: true }).click();
    await insert.getByLabel("Sender for message 2", { exact: true }).selectOption({ label: "Reviewer" });
    await insert.getByLabel("Recipient for message 2", { exact: true }).selectOption({ label: "Writer" });
    await insert.getByLabel("Message 2", { exact: true }).fill("Send changes");
    await insert.getByLabel("Dashed reply for message 2", { exact: true }).check();
    await insert.getByRole("button", { name: "Insert diagram", exact: true }).click();
    const image = canvas(page).getByRole("img", { name: "Shift review", exact: true });
    assert.match(await svg(image), /Review the draft/);
    assert.match(await svg(image), /Send changes/);
    await sourceHidden(page);

    await image.hover();
    await canvas(page).getByRole("button", { name: "Edit sequence diagram", exact: true }).click();
    const edit = page.getByRole("form", { name: "Edit sequence diagram", exact: true });
    assert.equal(await edit.getByLabel("Message 1", { exact: true }).inputValue(), "Review the draft");
    await edit.getByLabel("Message 1", { exact: true }).fill("Cancel this change");
    await edit.getByLabel("Message 1", { exact: true }).press("Escape");
    await edit.waitFor({ state: "hidden" });
    assert.match(await svg(image), /Review the draft/);

    await canvas(page).locator("[data-edit-diagram-settings]").press("Alt+Enter");
    await edit.getByLabel("Message 1", { exact: true }).fill("Review updated instructions");
    await edit.getByRole("button", { name: "Apply diagram changes", exact: true }).click();
    assert.match(await svg(image), /Review updated instructions/);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assert.match(await svg(image), /Review the draft/);
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    assert.match(await svg(image), /Review updated instructions/);
    await sourceHidden(page);

    const [download] = await Promise.all([
        page.waitForEvent("download"),
        page.getByRole("button", { name: /^(Save \.adoc|Download a copy)$/ }).click(),
    ]);
    const saved = await readFile(await download.path(), "utf8");
    assert.ok(saved.includes(opaque));
    assert.match(saved, /p1 -> p2 : Review updated instructions/);
    assert.match(saved, /p2 --> p1 : Send changes/);
    assert.ok(saved.indexOf("Retain this note.") < saved.indexOf(".Shift review"));
    assert.ok(saved.indexOf(".Shift review") < saved.indexOf(".Imported exchange"));

    await page.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
        name: "sequence.adoc", mimeType: "text/plain", buffer: Buffer.from(saved),
    });
    assert.match(await svg(image), /Review updated instructions/);
    await sourceHidden(page);
    const [pdf] = await Promise.all([
        page.waitForResponse((response) =>
            new URL(response.url()).pathname === "/api/pdf-preview" && response.request().method() === "POST"),
        page.getByRole("button", { name: "PDF preview", exact: true }).click(),
    ]);
    assert.equal(pdf.status(), 200, pdf.ok() ? "" : await pdf.text());
    const printed = extractPdfText(await pdf.body());
    assert.match(printed, /Figure 1\. Shift review/);
    assert.match(printed, /Review updated instructions/);
    assert.match(printed, /Send changes/);
    assert.match(printed, /Keep this message/);
    assert.deepEqual(await readdir(root), [document]);
    assert.equal(await readFile(join(root, document), "utf8"), original);

    await page.getByRole("button", { name: "Back to editor", exact: true }).click();
    await image.click();
    await page.getByText("Organize block", { exact: true }).click();
    await page.getByRole("button", { name: "Delete diagram", exact: true }).click();
    await image.waitFor({ state: "hidden" });
    const [withoutDiagram] = await Promise.all([
        page.waitForEvent("download"),
        page.getByRole("button", { name: /^(Save \.adoc|Download a copy)$/ }).click(),
    ]);
    assert.equal(await readFile(await withoutDiagram.path(), "utf8"), original);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assert.match(await svg(image), /Review updated instructions/);
    await sourceHidden(page);

    const disabledPage = await context.newPage();
    await disabledPage.goto((await start([])).href);
    await disabledPage.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
        name: "sequence.adoc", mimeType: "text/plain", buffer: Buffer.from(saved),
    });
    await canvas(disabledPage).getByText(/Sequence diagram preview requires/).waitFor();
    await assertDiagramUnavailable(disabledPage, "Insert sequence diagram…");
    await sourceHidden(disabledPage);
    console.log("Sequence diagram passed with Source hidden in Chrome and pinned Asciidoctor SVG and PDF renderers.");
    await sequenceParticipants(await context.newPage(), url);

    if (process.env.TEST_GRAPHVIZ === "1") {
        await directedDiagram(await context.newPage(), url, disabledPage);
    }
    if (process.env.TEST_GRAPHVIZ === "1" || process.env.TEST_NESTED_GRAPHVIZ === "1") {
        await nestedGraphviz(await context.newPage(), url);
    }
    if (process.env.TEST_GRAPHVIZ === "1" || process.env.TEST_GRAPH_ARROWS === "1") {
        await graphArrowFormatting(await context.newPage(), url);
    }
    if (process.env.TEST_GRAPHVIZ === "1" || process.env.TEST_GRAPH_NODE_APPEARANCE === "1") {
        await graphNodeAppearance(await context.newPage(), url);
    }
    if (process.env.TEST_GRAPHVIZ === "1" || process.env.TEST_GRAPH_RECORDS === "1") {
        await graphRecordFields(await context.newPage(), url);
        await graphRecordConnections(await context.newPage(), url);
    }
} finally {
    await browser?.close();
    await Promise.all(sessions.map(async (server) => {
        if (server.exitCode !== null || server.signalCode !== null || !server.pid) return;
        const stopped = once(server, "exit");
        server.kill();
        await stopped;
    }));
    await rm(root, { recursive: true, force: true });
}

const diagramChecks = [["sequence",!process.exitCode]];
if (process.env.TEST_GRAPHVIZ === "1") diagramChecks.push(["graphviz",!process.exitCode]);
await writeProfileResults("diagram", diagramChecks, true);

async function assertDiagramUnavailable(page, name) {
    const menu = await openCommandMenu(page, "insert");
    await menu.getByRole("button", { name: "Insert block…", exact: true }).waitFor();
    assert.equal(await menu.getByRole("button", { name, exact: true }).count(), 0);
    await menu.locator(":scope > summary").click();
}

async function sequenceParticipants(page, url) {
    const raw = ["= Equipment guide", "", "Leave this note unchanged.  ", "", ".Data handoff",
        "[plantuml,format=svg]", "----", "@startuml", 'participant "Writer" as p1',
        'participant "Repository" as p2', "p1 -> p2 : Save draft", "@enduml", "----", ""].join("\r\n");
    const expected = raw.replace('participant "Writer"', 'actor "Writer"')
        .replace('participant "Repository"', 'database "Repository"');
    const upload = (bytes) => page.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
        name: "participant-types.adoc", mimeType: "text/plain", buffer: Buffer.from(bytes),
    });
    const save = async () => {
        const [download] = await Promise.all([page.waitForEvent("download"),
            page.getByRole("button", { name: /^(Save \.adoc|Download a copy)$/ }).click()]);
        return readFile(await download.path(), "utf8");
    };
    const surface = canvas(page);
    const image = surface.getByRole("img", { name: "Data handoff", exact: true });
    const form = page.getByRole("form", { name: "Edit sequence diagram", exact: true });
    const kind = index => form.getByRole("combobox", { name: `Kind for participant ${index}`, exact: true });
    const edit = () => surface.locator('[data-edit-diagram-settings="plantuml"]').press("Alt+Enter");
    await page.goto(url.href);
    await upload(raw);
    await sourceHidden(page);
    await edit();
    await kind(1).selectOption({ label: "Actor" });
    await kind(1).press("Escape");
    assert.equal(await save(), raw);
    await edit();
    await kind(1).selectOption({ label: "Actor" });
    await kind(2).selectOption({ label: "Database" });
    await form.getByRole("button", { name: "Apply diagram changes", exact: true }).click();
    assert.equal(await save(), expected);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assert.equal(await save(), raw);
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    await upload(expected);
    const markup = await svg(image);
    assert.match(markup, /<ellipse/);
    assert.match(markup, /Repository/);
    const printed = extractPdfText(await publishedGraph(page));
    assert.match(printed, /Data handoff/);
    assert.match(printed, /Save draft/);
    await edit();
    assert.equal(await kind(1).inputValue(), "actor");
    assert.equal(await kind(2).inputValue(), "database");
    await kind(2).press("Escape");
    await sourceHidden(page);
    console.log("PlantUML participant types passed with Source hidden in Chrome and pinned Asciidoctor SVG and PDF renderers.");
}

async function directedDiagram(page, url, disabledPage) {
    const outsideForm = ".Imported diagram\n[graphviz,format=svg]\n----\n"
        + 'digraph {\n  n1 [label="Draft", shape=diamond, color=red];\n  n2 [label="Archive"];\n  n1 -> n2;\n}\n----\n';
    const initial = "= Procedures\r\n\r\nKeep this paragraph.  \r\n\r\n"
        + outsideForm.replaceAll("\n", "\r\n");
    const open = async (target, content) => {
        await target.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
            name: "workflow.adoc", mimeType: "text/plain", buffer: Buffer.from(content),
        });
        await sourceHidden(target);
    };
    const save = async () => {
        const [download] = await Promise.all([
            page.waitForEvent("download"),
            page.getByRole("button", { name: /^(Save \.adoc|Download a copy)$/ }).click(),
        ]);
        return readFile(await download.path(), "utf8");
    };
    await page.goto(url.href);
    await open(page, initial);
    const surface = canvas(page);
    await surface.getByText("Keep this paragraph.", { exact: true }).click();
    await surface.getByText(/graphviz diagram\. See publishing preview/i).waitFor();
    await chooseCommand(page, "insert", "Insert directed diagram…");
    const insert = page.getByRole("form", { name: "Insert directed diagram", exact: true });
    await insert.getByLabel("Title", { exact: true }).fill("Review flow");
    await insert.getByLabel("Node 1", { exact: true }).fill("Intake");
    await insert.getByLabel("Node 2", { exact: true }).fill("Review");
    await insert.getByRole("button", { name: "Add node", exact: true }).click();
    await insert.getByLabel("Node 3", { exact: true }).fill("File copy");
    await insert.getByLabel("Arrow label 1", { exact: true }).fill("Check draft");
    await insert.getByRole("button", { name: "Add arrow", exact: true }).click();
    await insert.getByLabel("From for arrow 2", { exact: true }).selectOption({ label: "Review" });
    await insert.getByLabel("To for arrow 2", { exact: true }).selectOption({ label: "File copy" });
    await insert.getByRole("button", { name: "Insert diagram", exact: true }).click();
    const image = surface.getByRole("img", { name: "Review flow", exact: true });
    assert.match(await svg(image), /Check draft/);
    assert.match(await svg(image), /File copy/);
    const inserted = initial.replace(outsideForm.replaceAll("\n", "\r\n"),
        [".Review flow", "[graphviz,format=svg]", "----", "digraph {", '  n1 [label="Intake"];',
            '  n2 [label="Review"];', '  n3 [label="File copy"];', '  n1 -> n2 [label="Check draft"];',
            "  n2 -> n3;", "}", "----", "", ""].join("\r\n") + outsideForm.replaceAll("\n", "\r\n"));
    assert.equal(await save(), inserted);
    assert.equal(await surface.locator('[data-edit-diagram-settings="graphviz"]').count(), 1);
    await sourceHidden(page);

    await image.hover();
    await surface.getByRole("button", { name: "Edit directed diagram", exact: true }).click();
    const edit = page.getByRole("form", { name: "Edit directed diagram", exact: true });
    assert.equal(await edit.getByLabel("Arrow label 1", { exact: true }).inputValue(), "Check draft");
    await edit.getByLabel("Arrow label 1", { exact: true }).fill("Discard this change");
    await edit.getByLabel("Arrow label 1", { exact: true }).press("Escape");
    await edit.waitFor({ state: "hidden" });
    assert.equal(await save(), inserted);
    await surface.locator('[data-edit-diagram-settings="graphviz"]').press("Alt+Enter");
    await edit.getByLabel("Arrow label 1", { exact: true }).fill("Verify instructions");
    await edit.getByRole("button", { name: "Apply diagram changes", exact: true }).click();
    const revised = inserted.replace('label="Check draft"', 'label="Verify instructions"');
    assert.match(await svg(image), /Verify instructions/);
    assert.equal(await save(), revised);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assert.match(await svg(image), /Check draft/);
    assert.equal(await save(), inserted);
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    assert.match(await svg(image), /Verify instructions/);
    assert.equal(await save(), revised);

    await open(page, revised);
    assert.match(await svg(image), /Verify instructions/);
    await surface.locator('[data-edit-diagram-settings="graphviz"]').press("Alt+Enter");
    await edit.getByRole("button", { name: "Remove node 3 and its arrows", exact: true }).click();
    assert.equal(await edit.getByLabel("Arrow label 2", { exact: true }).count(), 0);
    await edit.getByLabel("Title", { exact: true }).press("Escape");
    await edit.waitFor({ state: "hidden" });
    assert.equal(await save(), revised);

    await surface.locator('[data-edit-diagram-settings="graphviz"]').press("Alt+Enter");
    await edit.getByRole("button", { name: "Remove node 1 and its arrows", exact: true }).click();
    assert.equal(await edit.getByLabel("From for arrow 1", { exact: true }).inputValue(), "0");
    assert.equal(await edit.getByLabel("To for arrow 1", { exact: true }).inputValue(), "1");
    await edit.getByRole("button", { name: "Apply diagram changes", exact: true }).click();
    assert.doesNotMatch(await svg(image), /Intake|Verify instructions/);
    const removed = revised
        .replace('  n1 [label="Intake"];\r\n', "")
        .replace('  n2 [label="Review"];', '  n1 [label="Review"];')
        .replace('  n3 [label="File copy"];', '  n2 [label="File copy"];')
        .replace('  n1 -> n2 [label="Verify instructions"];\r\n', "")
        .replace("  n2 -> n3;", "  n1 -> n2;");
    assert.equal(await save(), removed);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assert.match(await svg(image), /Verify instructions/);
    assert.equal(await save(), revised);

    const defaults = await graphGeometry(image);
    assert.ok(defaults.n1.y < defaults.n2.y && defaults.n2.y < defaults.n3.y);
    assert.ok(Math.abs(defaults.n1.x - defaults.n2.x) < .1);
    assert.equal(defaults.n1.shape, "ellipse");
    const verticalPdf = await publishedGraph(page);
    assertPdfGraph(verticalPdf, false);

    const direction = edit.getByRole("combobox", { name: "Layout direction", exact: true });
    const shape = index => edit.getByRole("combobox", { name: `Shape for node ${index}`, exact: true });
    const editSettings = () => surface.locator('[data-edit-diagram-settings="graphviz"]').press("Alt+Enter");
    await editSettings();
    assert.equal(await direction.inputValue(), "");
    assert.equal(await shape(1).inputValue(), "");
    await direction.selectOption({ label: "Right to left" });
    await shape(1).selectOption({ label: "Ellipse" });
    await shape(1).press("Escape");
    await edit.waitFor({ state: "hidden" });
    assert.equal(await save(), revised);
    assert.deepEqual(await graphGeometry(image), defaults);

    await editSettings();
    await direction.selectOption({ label: "Left to right" });
    await shape(1).selectOption({ label: "Diamond" });
    await shape(2).selectOption({ label: "Rectangle" });
    await shape(3).selectOption({ label: "Circle" });
    await edit.getByRole("button", { name: "Apply diagram changes", exact: true }).click();
    const formatted = revised.replace("digraph {", "digraph {\r\n  rankdir=LR;")
        .replace('label="Intake"', 'label="Intake", shape=diamond')
        .replace('label="Review"', 'label="Review", shape=box')
        .replace('label="File copy"', 'label="File copy", shape=circle');
    assert.equal(await save(), formatted);
    const horizontal = await graphGeometry(image);
    assert.ok(horizontal.n1.x < horizontal.n2.x && horizontal.n2.x < horizontal.n3.x);
    assert.ok(Math.abs(horizontal.n1.y - horizontal.n2.y) < .1);
    assert.equal(horizontal.n1.shape, "diamond");
    assert.equal(horizontal.n2.shape, "rectangle");
    assert.equal(horizontal.n3.shape, "circle");
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assert.equal(await save(), revised);
    assert.deepEqual(await graphGeometry(image), defaults);
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    assert.equal(await save(), formatted);
    assert.deepEqual(await graphGeometry(image), horizontal);

    await open(page, formatted);
    assert.deepEqual(await graphGeometry(image), horizontal);
    await editSettings();
    assert.equal(await direction.inputValue(), "LR");
    assert.equal(await shape(1).inputValue(), "diamond");
    assert.equal(await shape(2).inputValue(), "box");
    assert.equal(await shape(3).inputValue(), "circle");
    await direction.selectOption({ label: "Default" });
    for (const index of [1, 2, 3]) await shape(index).selectOption({ label: "Default" });
    await edit.getByRole("button", { name: "Apply diagram changes", exact: true }).click();
    assert.equal(await save(), revised);
    assert.deepEqual(await graphGeometry(image), defaults);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assert.deepEqual(await graphGeometry(image), horizontal);
    assert.equal(await save(), formatted);

    const styledPdf = await publishedGraph(page);
    assertPdfGraph(styledPdf, true);
    const printed = extractPdfText(styledPdf);
    for (const text of ["Figure 1. Review flow", "Intake", "Verify instructions", "File copy", "Archive"]) {
        assert.ok(printed.includes(text), `Expected graph text in the published PDF: ${text}`);
    }
    await editSettings();
    const addGroup = edit.getByRole("button", { name: "Add group", exact: true });
    const group = index => edit.getByLabel(`Group ${index} name`, { exact: true });
    const groupFor = index => edit.getByRole("combobox", { name: `Group for node ${index}`, exact: true });
    await addGroup.click({ timeout: 3500 });
    await group(1).fill("Preparation and review");
    await groupFor(1).selectOption({ label: "Preparation and review" });
    await groupFor(2).selectOption({ label: "Preparation and review" });
    await group(1).press("Escape");
    await edit.waitFor({ state: "hidden" });
    assert.equal(await save(), formatted);

    await editSettings();
    await addGroup.click();
    await group(1).fill("Preparation and review");
    await groupFor(1).selectOption({ label: "Preparation and review" });
    await groupFor(2).selectOption({ label: "Preparation and review" });
    await edit.getByRole("button", { name: "Apply diagram changes", exact: true }).click();
    const grouped = formatted.replace('  n1 -> n2', [
        "  subgraph cluster_1 {",
        '    label="Preparation and review";',
        "    n1;",
        "    n2;",
        "  }",
        "  n1 -> n2",
    ].join("\r\n"));
    const graph = await svg(image);
    assert.match(graph, /class=['"]cluster['"]/);
    assert.match(graph, /Preparation and review/);
    assert.equal(await save(), grouped);
    assert.ok(extractPdfText(await publishedGraph(page)).includes("Preparation and review"));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assert.equal(await save(), formatted);
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    assert.equal(await save(), grouped);
    await open(page, grouped);
    await editSettings();
    assert.equal(await group(1).inputValue(), "Preparation and review");
    assert.equal(await groupFor(1).inputValue(), "0");
    assert.equal(await groupFor(3).inputValue(), "");
    await edit.getByRole("button", { name: "Remove group 1", exact: true }).click();
    await edit.getByRole("button", { name: "Apply diagram changes", exact: true }).click();
    assert.doesNotMatch(await svg(image), /class=['"]cluster['"]/);
    assert.equal(await save(), formatted);

    await editSettings();
    await shape(1).selectOption({ label: "Cylinder" }, { timeout: 3500 });
    await shape(2).selectOption({ label: "Note" });
    await shape(3).selectOption({ label: "Rectangle (rect)" });
    await edit.getByRole("button", { name: "Apply diagram changes", exact: true }).click();
    const expectedShapes = formatted.replace("shape=diamond", "shape=cylinder")
        .replace("shape=box", "shape=note")
        .replace("shape=circle", "shape=rect");
    assert.match(await svg(image), /<title>n1<\/title>\s*<path/);
    assert.equal(await save(), expectedShapes);
    assert.ok(extractPdfText(await publishedGraph(page)).includes("Intake"));
    await open(page, expectedShapes);
    await editSettings();
    assert.equal(await shape(1).inputValue(), "cylinder");
    assert.equal(await shape(2).inputValue(), "note");
    assert.equal(await shape(3).inputValue(), "rect");
    await shape(3).press("Escape");
    assert.deepEqual(await readdir(root), [document]);
    assert.equal(await readFile(join(root, document), "utf8"), original);
    await sourceHidden(page);
    await open(disabledPage, formatted);
    await canvas(disabledPage).getByText(/Directed diagram preview requires Graphviz/).waitFor();
    await assertDiagramUnavailable(disabledPage, "Insert directed diagram…");
    await sourceHidden(disabledPage);
    console.log("Directed Graphviz diagram and layout styles passed with Source hidden in Chrome and pinned Asciidoctor SVG and PDF renderers.");
}

async function nestedGraphviz(page, url) {
    const raw = ["= Equipment guide", "", "Leave this note unchanged.  ", "", ".Process outline",
        "[graphviz,format=svg]", "----", "digraph {", '  n1 [label="Intake", shape=diamond];',
        '  n2 [label="Review", shape=box];', '  n3 [label="Store"];',
        "  subgraph cluster_1 {", '    label="Inspection";', "    n1;", "  }",
        "  subgraph cluster_2 {", '    label="Operations";', "    n2;", "  }",
        "  subgraph cluster_3 {", '    label="Archive";', "    n3;", "  }",
        '  n1 -> n2 [label="Verify"];', "  n2 -> n3;", "}", "----", ""].join("\r\n");
    const flat = ['  subgraph cluster_1 {', '    label="Inspection";', '    n1;', '  }',
        '  subgraph cluster_2 {', '    label="Operations";', '    n2;', '  }'].join("\r\n");
    const nested = ['  subgraph cluster_2 {', '    label="Operations";', '    n2;',
        '    subgraph cluster_1 {', '      label="Inspection";', '      n1;', '    }', '  }'].join("\r\n");
    const expected = raw.replace(flat, nested);
    const upload = (bytes) => page.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
        name: "nested-graph.adoc", mimeType: "text/plain", buffer: Buffer.from(bytes),
    });
    const save = async () => {
        const [download] = await Promise.all([page.waitForEvent("download"),
            page.getByRole("button", { name: /^(Save \.adoc|Download a copy)$/ }).click()]);
        return readFile(await download.path(), "utf8");
    };
    const surface = canvas(page);
    const image = surface.getByRole("img", { name: "Process outline", exact: true });
    const form = page.getByRole("form", { name: "Edit directed diagram", exact: true });
    const parent = form.getByRole("combobox", { name: "Parent group for group 1", exact: true });
    const edit = () => surface.locator('[data-edit-diagram-settings="graphviz"]').press("Alt+Enter");
    await page.goto(url.href);
    await upload(raw);
    await sourceHidden(page);
    await edit();
    await parent.selectOption({ label: "Operations" });
    await parent.press("Escape");
    assert.equal(await save(), raw);
    await edit();
    await parent.selectOption({ label: "Operations" });
    assert.equal(await form.getByRole("combobox", { name: "Parent group for group 2", exact: true })
        .getByRole("option", { name: "Inspection", exact: true }).count(), 0);
    await form.getByRole("button", { name: "Apply diagram changes", exact: true }).click();
    assert.equal(await save(), expected);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assert.equal(await save(), raw);
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    await upload(expected);
    await sourceHidden(page);
    const markup = await svg(image);
    const bounds = await image.evaluate((_, source) => {
        const doc = new DOMParser().parseFromString(source, "image/svg+xml");
        return Object.fromEntries([...doc.querySelectorAll("g.cluster")].map(group => {
            const points = group.querySelector("polygon").getAttribute("points").trim()
                .split(/\s+/).map(point => point.split(",").map(Number));
            const xs = points.map(point => point[0]);
            const ys = points.map(point => point[1]);
            return [group.querySelector("title").textContent, [Math.min(...xs), Math.min(...ys),
                Math.max(...xs), Math.max(...ys)]];
        }));
    }, markup);
    const inside = bounds.cluster_1;
    const outside = bounds.cluster_2;
    assert(inside && outside && bounds.cluster_3);
    assert(inside[0] > outside[0] && inside[1] > outside[1] && inside[2] < outside[2] && inside[3] < outside[3]);
    const printed = extractPdfText(await publishedGraph(page));
    for (const label of ["Inspection", "Operations", "Archive", "Intake", "Review", "Store", "Verify"]) {
        assert(printed.includes(label), `The PDF omitted ${label}`);
    }
    await edit();
    assert.equal(await parent.inputValue(), "1");
    await parent.press("Escape");
    await sourceHidden(page);
    console.log("Nested Graphviz groups passed with Source hidden in Chrome and pinned Asciidoctor SVG and PDF renderers.");
}

async function graphArrowFormatting(page, url) {
    const raw = ["= Equipment guide", "", "Leave this note unchanged.  ", "", ".Process arrows",
        "[graphviz,format=svg]", "----", "digraph {", '  n1 [label="Intake"];',
        '  n2 [label="Review"];', '  n1 -> n2 [label="Inspection, phase 2"];', "}", "----", ""].join("\r\n");
    const expected = raw.replace('label="Inspection, phase 2"',
        'label="Inspection, phase 2", dir=both, style=dashed, arrowhead=odiamonddot, arrowtail=ltee, arrowsize=1.5');
    const upload = (bytes) => page.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
        name: "graph-arrows.adoc", mimeType: "text/plain", buffer: Buffer.from(bytes),
    });
    const save = async () => {
        const [download] = await Promise.all([page.waitForEvent("download"),
            page.getByRole("button", { name: /^(Save \.adoc|Download a copy)$/ }).click()]);
        return readFile(await download.path(), "utf8");
    };
    const surface = canvas(page);
    const image = surface.getByRole("img", { name: "Process arrows", exact: true });
    const form = page.getByRole("form", { name: "Edit directed diagram", exact: true });
    const ends = form.getByRole("combobox", { name: "Arrow ends for arrow 1", exact: true });
    const shape = (end, index) => form.getByRole("combobox", { name: `${end} shape ${index} for arrow 1`, exact: true });
    const edit = async () => {
        await surface.locator('[data-edit-diagram-settings="graphviz"]').press("Alt+Enter");
        await form.getByText("Line and arrowheads", { exact: true }).click();
    };
    await page.goto(url.href);
    await upload(raw);
    await sourceHidden(page);
    await edit();
    await ends.selectOption({ label: "Both ends" });
    await ends.press("Escape");
    assert.equal(await save(), raw);
    await edit();
    await ends.selectOption({ label: "Both ends" });
    await form.getByRole("combobox", { name: "Line style for arrow 1", exact: true }).selectOption({ label: "Dashed" });
    await shape("Destination", 1).selectOption("odiamond");
    await shape("Destination", 2).selectOption("dot");
    await shape("Origin", 1).selectOption("ltee");
    await form.getByLabel("Arrowhead scale for arrow 1", { exact: true }).fill("1.5");
    await form.getByRole("button", { name: "Apply diagram changes", exact: true }).click();
    assert.equal(await save(), expected);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assert.equal(await save(), raw);
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    await upload(expected);
    const markup = await svg(image);
    assert.match(markup, /stroke-dasharray=/);
    assert.match(markup, /<ellipse/);
    assert.match(markup, /Inspection, phase 2/);
    const printed = extractPdfText(await publishedGraph(page));
    assert.match(printed, /Inspection, phase 2/);
    await edit();
    assert.equal(await ends.inputValue(), "both");
    assert.equal(await shape("Destination", 2).inputValue(), "dot");
    assert.equal(await shape("Origin", 1).inputValue(), "ltee");
    await ends.press("Escape");
    await sourceHidden(page);
    console.log("Graphviz line and arrowhead formatting passed with Source hidden in Chrome and pinned Asciidoctor SVG and PDF renderers.");
}

async function publishedGraph(page) {
    const [pdf] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
            && response.request().method() === "POST"),
        page.getByRole("button", { name: "PDF preview", exact: true }).click(),
    ]);
    assert.equal(pdf.status(), 200, pdf.ok() ? "" : await pdf.text());
    const bytes = await pdf.body();
    await page.getByRole("button", { name: "Back to editor", exact: true }).click();
    return bytes;
}

async function graphRecordConnections(page, url) {
    const raw = ["= Equipment guide", "", "Leave this note unchanged.  ", "", ".Gauge connections",
        "[graphviz,format=svg]", "----", "digraph {", '  n1 [label="Gauge|Dial|Pressure|Units", shape=record];',
        '  n2 [label="{<start>Review|Check}", shape=Mrecord];', '  n1 -> n2 [label="Verify"];',
        "}", "----", ""].join("\r\n");
    const linked = raw.replace("Gauge|Dial|Pressure|Units", "Gauge|{Dial|{<reading> Pressure|Units}}")
        .replace("n1 -> n2", "n1:reading -> n2:start");
    const reordered = linked.replace("{<reading> Pressure|Units}", "Units|<meter> Pressure")
        .replace("n1:reading", "n1:meter");
    const upload = (bytes, filename) => page.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
        name: filename, mimeType: "text/plain", buffer: Buffer.from(bytes),
    });
    const save = async () => {
        await sourceHidden(page);
        const [download] = await Promise.all([page.waitForEvent("download"),
            page.getByRole("button", {name: /^(Save \.adoc|Download a copy)$/}).click()]);
        return readFile(await download.path(), "utf8");
    };
    const surface = canvas(page);
    const image = surface.getByRole("img", {name: "Gauge connections", exact: true});
    const form = page.getByRole("form", {name: "Edit directed diagram", exact: true});
    const button = name => form.getByRole("button", {name, exact: true});
    const port = index => form.getByLabel("Connection name for field " + index + " of node 1", {exact: true});
    const from = form.getByRole("combobox", {name: "From field for arrow 1", exact: true});
    const to = form.getByRole("combobox", {name: "To field for arrow 1", exact: true});
    const edit = () => surface.locator('[data-edit-diagram-settings="graphviz"]').press("Alt+Enter");
    const arrowLabel = async () => image.evaluate((_, source) => {
        const doc = new DOMParser().parseFromString(source, "image/svg+xml");
        return doc.querySelector("g.edge title")?.textContent;
    }, await svg(image));

    await page.goto(url.href);
    await upload(raw, "field-connections.adoc");
    await sourceHidden(page);
    await edit();
    await button("Group field 2 with next for node 1").click();
    await from.selectOption({label: "Field 2 — Pressure"});
    await port(2).press("Escape");
    assert.equal(await save(), raw);
    await edit();
    await button("Group field 2 with next for node 1").click();
    await button("Group field 1 with next for node 1").click();
    await from.selectOption({label: "Field 2 — Pressure"});
    assert.equal(await port(2).inputValue(), "field3");
    await port(2).fill("reading");
    await to.selectOption({label: "Name — Review"});
    assert(await button("Remove field 2 for node 1").isDisabled());
    await port(1).fill("reading");
    await button("Apply diagram changes").click();
    await form.getByRole("alert").filter({hasText: "already in use"}).waitFor();
    await port(1).fill("");
    await button("Apply diagram changes").click();
    assert.equal(await save(), linked);
    assert.equal(await arrowLabel(), "n1:reading->n2:start");
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assert.equal(await save(), raw);
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    assert.equal(await save(), linked);
    await upload(linked, "field-connections-reopened.adoc");
    await edit();
    assert.equal(await port(2).inputValue(), "reading");
    assert.equal(await from.inputValue(), "2");
    assert.equal(await to.inputValue(), "0");
    await button("Move field 2 later for node 1").click();
    assert.equal(await from.inputValue(), "3");
    await button("Ungroup field 3 for node 1").click();
    await port(3).fill("meter");
    await button("Apply diagram changes").click();
    assert.equal(await save(), reordered);
    assert.equal(await arrowLabel(), "n1:meter->n2:start");
    const pdf = extractPdfText(await publishedGraph(page));
    for (const word of ["Gauge", "Dial", "Pressure", "Units", "Review", "Check", "Verify"]) assert(pdf.includes(word));
    await edit();
    await from.selectOption({label: "Whole node"});
    await button("Remove field 3 for node 1").click();
    await button("Apply diagram changes").click();
    assert.equal(await save(), reordered.replace("|<meter> Pressure", "").replace("n1:meter", "n1"));
    console.log("Graphviz nested groups and named field connections passed with Source hidden, SVG and PDF.");
}

async function graphRecordFields(page, url) {
    const raw = ["= Equipment guide", "", "Keep this note.  ", "", ".Inspection sequence",
        "[graphviz,format=svg]", "----", "digraph {", '  n1 [label="Gauge", shape=box];',
        '  n2 [label="Review"];', '  n1 -> n2 [label="Verify"];', "}", "----", ""].join("\r\n");
    const flat = raw.replace('label="Gauge", shape=box', 'label="Gauge|Dial \\| scale|Units", shape=record');
    const grouped = raw.replace('label="Gauge", shape=box', 'label="{Gauge|{Scale|Units}}", shape=Mrecord');
    const upload = (bytes, filename) => page.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
        name: filename, mimeType: "text/plain", buffer: Buffer.from(bytes),
    });
    const save = async () => {
        const [download] = await Promise.all([page.waitForEvent("download"),
            page.getByRole("button", {name: /^(Save \.adoc|Download a copy)$/}).click()]);
        return readFile(await download.path(), "utf8");
    };
    const surface = canvas(page);
    const image = surface.getByRole("img", {name: "Inspection sequence", exact: true});
    const form = page.getByRole("form", {name: "Edit directed diagram", exact: true});
    const button = name => form.getByRole("button", {name, exact: true});
    const shape = form.getByRole("combobox", {name: "Shape for node 1", exact: true});
    const layout = form.getByRole("combobox", {name: "Field layout for node 1", exact: true});
    const field = index => form.getByLabel("Field " + index + " for node 1", {exact: true});
    const edit = () => surface.locator('[data-edit-diagram-settings="graphviz"]').press("Alt+Enter");
    const geometry = async () => image.evaluate((_, source) => {
        const doc = new DOMParser().parseFromString(source, "image/svg+xml");
        const node = [...doc.querySelectorAll("g.node")].find(node => node.querySelector("title").textContent === "n1");
        return [...node.querySelectorAll("text")].map(label => ({
            name: label.textContent, x: Number(label.getAttribute("x")), y: Number(label.getAttribute("y")),
        }));
    }, await svg(image));

    await page.goto(url.href);
    await upload(raw, "record-fields.adoc");
    await sourceHidden(page);
    await edit();
    await shape.selectOption({label: "Record"});
    await button("Add field for node 1").click();
    await field(1).fill("Pending");
    await field(1).press("Escape");
    assert.equal(await save(), raw);

    await edit();
    await shape.selectOption({label: "Record"});
    await button("Add field for node 1").click();
    await button("Apply diagram changes").click();
    await form.getByRole("alert").filter({hasText: "record field"}).waitFor();
    await field(1).fill("Units");
    await button("Add field for node 1").click();
    await field(2).fill("Dial | scale");
    await button("Move field 2 earlier for node 1").click();
    assert.equal(await field(1).inputValue(), "Dial | scale");
    await button("Add field for node 1").click();
    await button("Remove field 3 for node 1").click();
    await button("Apply diagram changes").click();
    assert.equal(await save(), flat);
    const fields = await geometry();
    assert.deepEqual(fields.map(field => field.name), ["Gauge", "Dial | scale", "Units"]);
    assert(fields[0].x < fields[1].x && fields[1].x < fields[2].x);
    await edit();
    assert.equal(await field(1).inputValue(), "Dial | scale");
    await field(1).fill("Scale");
    await shape.selectOption({label: "Rounded record"});
    await layout.selectOption({label: "Name above columns"});
    await button("Apply diagram changes").click();
    assert.equal(await save(), grouped);
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assert.equal(await save(), flat);
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    assert.equal(await save(), grouped);

    await upload(grouped, "record-fields-reopened.adoc");
    const rows = await geometry();
    assert.deepEqual(rows.map(field => field.name), ["Gauge", "Scale", "Units"]);
    assert(rows[0].y < rows[1].y && rows[1].x < rows[2].x && rows[1].y === rows[2].y);
    await edit();
    assert.equal(await shape.inputValue(), "Mrecord");
    assert.equal(await layout.inputValue(), "header");
    assert.equal(await field(2).inputValue(), "Units");
    await button("Combine fields into node 1 name").click();
    await shape.selectOption({label: "Rectangle"});
    assert.equal(await form.getByLabel("Node 1", {exact: true}).inputValue(), "Gauge · Scale · Units");
    await shape.press("Escape");
    assert.equal(await save(), grouped);
    await sourceHidden(page);
    const pdf = await publishedGraph(page);
    const text = extractPdfText(pdf).replace(/\s+/g, " ");
    assert.match(text, /Gauge\s+Scale\s+Units/);
    assert.match(text, /Verify\s+Review/);
    console.log("Graphviz record fields passed with Source hidden, literal punctuation, layout, SVG and PDF.");
}

async function graphNodeAppearance(page, url) {
    const raw = ["= Equipment guide", "", "Leave this note unchanged.  ", "", ".Process stages",
        "[graphviz,format=svg]", "----", "digraph {", '  n1 [label="Intake", shape=box];',
        '  n2 [label="Review"];', '  n1 -> n2 [label="Inspection"];', "}", "----", ""].join("\r\n");
    const expected = raw.replace('shape=box];',
        'shape=box, style="rounded,filled,dashed", color="#244f8f", fillcolor="#f9c74f", fontcolor="#17252e", penwidth=2.5];');
    const upload = (bytes, filename) => page.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
        name: filename, mimeType: "text/plain", buffer: Buffer.from(bytes),
    });
    const save = async () => {
        const [download] = await Promise.all([page.waitForEvent("download"),
            page.getByRole("button", {name: /^(Save \.adoc|Download a copy)$/}).click()]);
        return readFile(await download.path(), "utf8");
    };
    const surface = canvas(page);
    const image = surface.getByRole("img", {name: "Process stages", exact: true});
    const form = page.getByRole("form", {name: "Edit directed diagram", exact: true});
    const pick = label => form.getByLabel(`${label} for node 1`, {exact: true});
    const edit = async () => {
        await surface.locator('[data-edit-diagram-settings="graphviz"]').press("Alt+Enter");
        await form.getByText("Appearance for node 1", {exact: true}).click();
    };
    await page.goto(url.href);
    await upload(raw, "graph-node-appearance.adoc");
    await sourceHidden(page);
    await edit();
    await pick("Rounded corners").check();
    await pick("Rounded corners").press("Escape");
    assert.equal(await save(), raw);
    await edit();
    for (const style of ["Rounded corners", "Filled interior", "Dashed outline"]) await pick(style).check();
    await pick("Outline color").fill("#244f8f");
    await pick("Fill color").fill("#f9c74f");
    await pick("Text color").fill("#17252e");
    await pick("Outline width in points").fill("2.5");
    await form.getByRole("button", {name: "Apply diagram changes", exact: true}).click();
    assert.equal(await save(), expected);
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assert.equal(await save(), raw);
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    await upload(expected, "graph-node-appearance-reopened.adoc");
    const svgMarkup = await svg(image);
    for (const part of [/fill=['"]#f9c74f['"]/, /stroke=['"]#244f8f['"]/, /stroke-width=['"]2\.5['"]/, /stroke-dasharray=/, /fill=['"]#17252e['"]/]) {
        assert.match(svgMarkup, part);
    }
    const pdf = await publishedGraph(page);
    assert.match(extractPdfText(pdf), /Intake/);
    assert.match(extractPdfText(pdf), /Inspection/);
    if (process.env.PDF_GEOMETRY_PYTHON) {
        const proof = `
import io, sys, pdfplumber
with pdfplumber.open(io.BytesIO(sys.stdin.buffer.read())) as pdf:
    shapes = [shape for page in pdf.pages for shape in [*page.curves, *page.rects]]
    def rgb(value):
        return tuple(round(component * 255) for component in value or ())
    assert any(rgb(shape['non_stroking_color']) == (249, 199, 79) for shape in shapes)
    assert any(rgb(shape['stroking_color']) == (36, 79, 143) for shape in shapes)
`;
        execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", proof], {input: pdf});
    }
    await edit();
    assert.equal(await pick("Fill color").inputValue(), "#f9c74f");
    assert.equal(await pick("Outline width in points").inputValue(), "2.5");
    await pick("Outline width in points").press("Escape");
    await sourceHidden(page);
    console.log("Graphviz node appearance passed in Chrome with Source hidden, with SVG and PDF colors verified.");
}

async function graphGeometry(image) {
    const markup = await svg(image);
    return image.evaluate((_, source) => {
        const document = new DOMParser().parseFromString(source, "image/svg+xml");
        return Object.fromEntries([...document.querySelectorAll("g.node")].map(node => {
            const text = node.querySelector("text");
            const polygon = node.querySelector("polygon");
            const ellipse = node.querySelector("ellipse");
            if (!polygon && !ellipse) throw new Error("Expected an SVG node outline.");
            const xs = new Set(polygon?.getAttribute("points").trim().split(/\s+/).map(point => point.split(",")[0]));
            const shape = polygon ? (xs.size === 2 ? "rectangle" : "diamond")
                : (ellipse?.getAttribute("rx") === ellipse?.getAttribute("ry") ? "circle" : "ellipse");
            return [node.querySelector("title").textContent,
                { x: Number(text.getAttribute("x")), y: Number(text.getAttribute("y")), shape }];
        }));
    }, markup);
}

function assertPdfGraph(pdf, horizontal) {
    const xml = extractPdfText(pdf, ["-bbox"]);
    const position = name => {
        const word = xml.match(new RegExp(`<word xMin="([\\d.]+)" yMin="([\\d.]+)" xMax="([\\d.]+)"[^>]*>${name}</word>`));
        assert.ok(word, `Missing PDF geometry for graph node ${name}`);
        return { x: (Number(word[1]) + Number(word[3])) / 2, y: Number(word[2]) };
    };
    const intake = position("Intake");
    const review = position("Review");
    const file = position("File");
    if (horizontal) {
        assert.ok(intake.x < review.x && review.x < file.x);
        assert.ok(Math.abs(intake.y - review.y) < .1 && Math.abs(intake.y - file.y) < .1);
    } else {
        assert.ok(intake.y < review.y && review.y < file.y);
        assert.ok(Math.abs(intake.x - review.x) < .1);
    }
    if (!process.env.PDF_GEOMETRY_PYTHON) return;
    const script = `
import io, json, sys
import pdfplumber
with pdfplumber.open(io.BytesIO(sys.stdin.buffer.read())) as pdf:
    page = pdf.pages[0]
    words = page.extract_words()
    shapes = []
    for name in ('Intake', 'Review', 'File'):
        word = next(word for word in words if word['text'] == name)
        surrounding = [shape for shape in (*page.rects, *page.curves)
                       if shape.get('stroke') and shape['x0'] < word['x0'] < word['x1'] < shape['x1']
                       and shape['top'] < word['top'] < word['bottom'] < shape['bottom']]
        assert len(surrounding) == 1, (name, surrounding)
        shape = surrounding[0]
        if shape['object_type'] == 'rect':
            shapes.append('rectangle')
        elif all(segment[0] != 'c' for segment in shape['path']):
            assert [segment[0] for segment in shape['path']] == ['m', 'l', 'l', 'l', 'l', 'h'], shape
            shapes.append('diamond')
        elif abs(shape['width'] - shape['height']) < .1:
            shapes.append('circle')
        else:
            shapes.append('ellipse')
    print(json.dumps(shapes))
`;
    const shapes = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", script], { input: pdf, encoding: "utf8" }));
    assert.deepEqual(shapes, horizontal ? ["diamond", "rectangle", "circle"] : ["ellipse", "ellipse", "ellipse"]);
}

function start(extension) {
    const server = spawn(projectService, [
        "--project-root", root, "--document", document,
        "--dist", editorDist, "--port", "0",
        ...publisherArgs, ...extension,
    ], { stdio: ["ignore", "pipe", "pipe"] });
    sessions.push(server);
    return new Promise((resolve, reject) => {
        let output = "";
        let errors = "";
        server.stdout.on("data", (chunk) => {
            output += chunk;
            const url = output.match(/http:\/\/127\.0\.0\.1:\d+\//)?.[0];
            if (url) resolve(new URL(url));
        });
        server.stderr.on("data", (chunk) => { errors += chunk; });
        server.once("error", reject);
        server.once("exit", (code) => reject(new Error(`Diagram service exited (${code}): ${errors}`)));
    });
}

function canvas(page) {
    return page.frameLocator(".preview iframe");
}

async function sourceHidden(page) {
    assert.equal(await page.locator("textarea.source").isVisible(), false, "Source should stay hidden");
}

async function svg(image) {
    await image.waitFor();
    assert.ok(await image.evaluate(async (element) => {
        await element.decode();
        return element.naturalWidth > 0;
    }));
    const url = await image.getAttribute("src");
    assert.match(url, /^data:image\/svg\+xml;base64,/);
    return Buffer.from(url.slice(url.indexOf(",") + 1), "base64").toString("utf8");
}
