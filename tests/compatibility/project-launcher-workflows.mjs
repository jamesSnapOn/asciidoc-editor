// The start screen that `cargo project` serves when no project is named: a
// listed project opens in the same tab, on another local port. Native dialogs
// can't be scripted here, so the project is already listed and trusted.
//
//   node tests/compatibility/project-launcher-workflows.mjs
import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {once} from "node:events";
import {mkdir, mkdtemp, readFile, realpath, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {createInterface} from "node:readline";
import {pathToFileURL} from "node:url";
import {editorDist, projectService} from "./project-service.mjs";
const {chromium} = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");

const button = (page, name) => page.getByRole("button", {name, exact: true});
const canvas = page => page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");

// The list holds real paths. Through a link, such as the temporary folder on
// macOS, the project would count as a new one and ask for trust in a dialog.
const folder = await realpath(await mkdtemp(join(tmpdir(), "ade-launcher-")));
const project = join(folder, "Tide tables");
await mkdir(join(project, "harbour"), {recursive: true});
await writeFile(join(project, "harbour/north.adoc"), "= North harbour\n\nCheck the gauge.\n");
await writeFile(join(project, ".asciidoc-editor.json"), '{"version":1,"document":"harbour/north.adoc"}');
const settings = join(folder, "settings.json");
await writeFile(settings, JSON.stringify({
    version: 1, language: "en", appearance: "light",
    projects: [{id: "tides", name: "Tide tables", trusted: true, lastOpened: "2026-01-01T00:00:00Z",
        source: {kind: "folder", path: project}}],
}));

// Without PATH and in an empty folder, the service finds no PDF publisher.
const server = spawn(projectService, ["--dist", editorDist, "--port", "0", "--settings", settings],
    {cwd: folder, env: {...process.env, PATH: folder, Path: folder}});
let diagnostic = "";
server.stderr.on("data", chunk => { diagnostic = (diagnostic + chunk).slice(-2000); });
const stopped = once(server, "exit");
let browser;
try {
    const [banner] = await Promise.race([
        once(createInterface({input: server.stdout}), "line", {signal: AbortSignal.timeout(15000)}), stopped]);
    const address = banner?.match?.(/http:\/\/127\.0\.0\.1:\d+\/$/)?.[0];
    assert(address, "The start screen did not start. " + diagnostic);
    browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
    const page = await (await browser.newContext()).newPage();
    page.setDefaultTimeout(20000);
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));

    await page.goto(address);
    await button(page, "Open folder…").waitFor();
    await page.locator("li.start-project").filter({hasText: "Tide tables"}).getByRole("button").first().click();
    const heading = () => canvas(page).getByRole("heading", {name: "North harbour", exact: true}).waitFor();
    await heading();
    const opened = page.url();
    assert.notEqual(new URL(opened).port, new URL(address).port, "the project has its own port");
    console.log("PASS a listed project opens in the same tab");

    await page.reload();
    await heading();
    console.log("PASS a reload keeps the project");

    // The project's port is new each time, so only the settings file can keep
    // the side panel's sizes.
    const width = () => page.locator(".selection-dock").evaluate(panel => panel.getBoundingClientRect().width);
    const before = await width();
    const border = await page.getByRole("separator", {name: "Resize side panel", exact: true}).boundingBox();
    const [x, y] = [border.x + border.width / 2, border.y + border.height / 2];
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x - 60, y);
    const saved = page.waitForResponse(reply => reply.url().endsWith("/api/settings") && reply.request().method() === "PUT");
    await page.mouse.up();
    assert.equal((await saved).status(), 200);
    assert(Math.abs(await width() - before - 60) < 2, "the side panel is wider");
    const kept = JSON.parse(await readFile(settings, "utf8"));
    assert(Math.abs(kept.sidePanel.width - before - 60) < 2, "the settings file has the width");
    assert.deepEqual([kept.appearance, kept.projects.length], ["light", 1]);
    await page.reload();
    await heading();
    assert(Math.abs(await width() - before - 60) < 2, "a new page has the same width");
    console.log("PASS the side panel's width is kept in the settings file");

    await button(page, "PDF preview").click();
    await page.getByRole("alert").filter({hasText: "PDF preview needs Asciidoctor PDF. Install it"}).waitFor();
    console.log("PASS PDF preview says what to install");

    await page.goto(address);
    await button(page, "Open folder…").waitFor();
    await page.locator("li.start-project").filter({hasText: "Tide tables"}).waitFor();
    assert.equal((JSON.parse(await readFile(settings, "utf8"))).projects.length, 1);
    console.log("PASS the first address shows the start screen again");
    assert.deepEqual(errors, []);
} finally {
    await browser?.close();
    server.kill();
    await stopped;
    await rm(folder, {recursive: true, force: true});
}
console.log("Project service start screen: opened, reloaded, explained and returned");
