// node tests/compatibility/hosted-project-workflows.mjs --url=http://127.0.0.1:8081/
// Only the Trunk build is required. The host supplies both projects in memory.
import assert from "node:assert/strict";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { watchSource } from "./editor-workflow.mjs";

const url = new URL(process.argv.find(arg => arg.startsWith("--url="))?.slice(6)
    ?? "http://127.0.0.1:8081/");
const modulePath = process.env.PLAYWRIGHT_MODULE;
const { chromium } = await import(modulePath ? pathToFileURL(resolve(modulePath)).href : "playwright");
const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? "chrome" });
const button = (parent, name) => parent.getByRole("button", { name, exact: true });
const canvas = host => host.frameLocator(".preview > iframe");
const end = process.platform === "darwin" ? "Meta+ArrowRight" : "End";
const owner = "manuals/guide.adoc";
const topic = "topics/inspection.adoc";
const topicSource = "== Inspection\n\nInspect the valve.\n\ninclude::details.adoc[]\n";
const original = [
    "= Service guide", "", "Check the gauge.", "", "image::../art/panel.svg[Front panel]", "",
    "include::../topics/inspection.adoc[]", "",
].join("\r\n");

try {
    const page = await browser.newPage({ viewport: { width: 2560, height: 980 } });
    page.setDefaultTimeout(8000);
    const violations = await watchSource(page);
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    await page.route(/^https?:\/\//, route => {
        const request = new URL(route.request().url());
        if (request.origin !== url.origin) return route.abort();
        if (request.pathname.startsWith("/api/")) {
            errors.push("Unexpected service request " + request.href);
            return route.abort();
        }
        return route.continue();
    });
    await page.route(/\/assets\/(north|south)\/art\/(panel|gauge)\.svg$/, route => route.fulfill({
        contentType: "image/svg+xml",
        body: '<svg xmlns="http://www.w3.org/2000/svg" width="100" height="60"><rect width="100" height="60"/></svg>',
    }));
    await mountProjects(page);
    const north = page.locator("#north");
    const south = page.locator("#south");
    assert.equal(await page.locator("body.asciidoc-editor").count(), 0, "No implicit desktop mount");
    const save = button(north, "Save to project");
    const status = north.getByRole("status");
    for (const host of [north, south]) {
        await canvas(host).getByRole("heading", { name: "Service guide", exact: true }).waitFor();
        assert.equal(await host.locator("textarea.source").isVisible(), false);
        assert.equal(await button(host, "PDF preview").count(), 0);
    }

    const left = await north.boundingBox();
    const right = await south.boundingBox();
    assert(left.width > 0 && left.x + left.width <= right.x, "Host layout was preserved");

    // Both projects deliberately use the same paths. Only North can save.
    await canvas(south).getByText("south procedure.", { exact: true }).waitFor();
    assert.equal(await button(south, "Save to project").count(), 0);
    assert(await save.isDisabled());
    await north.getByRole("button", {name: "Show included references", pressed: true}).click();
    await canvas(north).getByText("north procedure.", { exact: true }).waitFor();
    for (const calls of await page.evaluate(() => Object.values(window.reads))) {
        assert.deepEqual(calls, [
            [owner, "../topics/inspection.adoc"],
            [topic, "details.adoc"],
        ]);
    }
    // A save callback alone or a revision alone cannot make a topic writable.
    for (const [host, text] of [[north, "north procedure."], [south, "Inspect the valve."]]) {
        assert.equal(await canvas(host).getByText(text, { exact: true }).evaluate(el => el.isContentEditable), false);
    }
    const inspection = canvas(north).getByText("Inspect the valve.", { exact: true });
    assert.equal(await inspection.getAttribute("data-included-text"), topic);
    await inspection.click();
    await page.keyboard.press(end);
    await page.keyboard.insertText(" Check the seal.");
    await button(north, "Save included edits").click();
    await status.getByText("Included edits saved.", { exact: true }).waitFor();
    assert(await save.isDisabled());
    assert.deepEqual(await page.evaluate(() => window.saves), []);
    assert.equal(await page.evaluate(() => window.editors.north.value()), original);
    await canvas(south).getByText("Inspect the valve.", { exact: true }).waitFor();
    await button(north, "Show included references").click();
    await canvas(north).locator("a[data-edit-include]").waitFor();
    await canvas(north).getByText("Check the gauge.", { exact: true }).click();
    await page.keyboard.press(end);
    await page.keyboard.insertText(" Record the pressure.");
    const changed = original.replace("Check the gauge.", "Check the gauge. Record the pressure.");
    await save.click();
    await status.getByText(/Revision conflict/).waitFor();
    await status.getByText("Unsaved changes", { exact: true }).waitFor();
    assert.equal(await page.evaluate(() => window.editors.north.value()), changed);
    await save.click();
    await status.getByText("No unsaved changes", { exact: true }).waitFor();
    await replaceImage(north);
    await save.click();
    await status.getByText("No unsaved changes", { exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.saves), [
        [owner, "draft:A", changed],
        [owner, "draft:A", changed],
        [owner, "approved:B", changed.replace("panel.svg", "gauge.svg")],
    ]);
    assert.deepEqual(await page.evaluate(() => window.topicSaves), [
        [topic, "inspection:1", topicSource.replace("Inspect the valve.", "Inspect the valve. Check the seal.")],
    ]);
    assert.deepEqual(await page.evaluate(() => window.lists), [[owner, "", "image"], [owner, "art", "image"]]);
    assert.equal(await page.evaluate(() => window.editors.south.value()), original);
    await checkImage(south, "/assets/south/art/panel.svg");
    await checkRemount(page, south);
    await checkImage(north, "/assets/north/art/gauge.svg");
    await page.evaluate(() => Object.values(window.editors).forEach(editor => editor.destroy()));
    assert.deepEqual(violations, [], "Source was used during a visual workflow");
    assert.deepEqual(errors, [], "Hosted projects must work independently of the local project server");
    console.log("Isolated mounts, topic permissions and saves, conflict retry, revision handoff, image selection and remount passed with Source hidden.");
} finally {
    await browser.close();
}

async function checkRemount(page, host) {
    const rejection = await page.evaluate(() => {
        window.editors.south.destroy();
        try {
            window.mountEditor("#south", {
                value: "= Invalid owner",
                project: { document: "../outside.adoc", async read() {} },
            });
        } catch (error) {
            return String(error);
        }
    });
    assert.match(rejection ?? "", /project|document|path/i, "The opening owner must be canonical within its project");
    await page.evaluate(owner => {
        window.pendingReads = [];
        window.editors.south = window.mountEditor("#south", {
            value: "= Pending\n\ninclude::first.adoc[]\n\ninclude::second.adoc[]\n",
            project: {
                document: owner,
                async read(from, target) {
                    window.pendingReads.push([from, target]);
                    return new Promise(resolve => { window.releaseRead = resolve; });
                },
            },
        });
    }, owner);
    await page.waitForFunction(() => typeof window.releaseRead === "function");
    await page.evaluate(() => {
        window.editors.south.destroy();
        window.editors.south = window.mountEditor("#south", { value: "= Replacement\n\nFresh draft." });
        window.releaseRead({ document: "manuals/first.adoc", source: "Late reply.\n" });
    });
    await canvas(host).getByText("Fresh draft.", { exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.pendingReads), [[owner, "first.adoc"]]);
    assert.equal(await canvas(host).getByText("Late reply.", { exact: true }).count(), 0);
    assert.equal(await host.locator("iframe").count(), 1);
}

async function checkImage(host, path) {
    const image = canvas(host).getByRole("img", { name: "Front panel", exact: true });
    assert.equal(await image.evaluate(async el => {
        await el.decode();
        return el.src;
    }), new URL(path, url).href);
    return image;
}

async function replaceImage(host) {
    const image = await checkImage(host, "/assets/north/art/panel.svg");
    await image.hover();
    await button(canvas(host), "Edit image").click();
    await button(host, "Choose project image…").click();
    const chooser = host.getByRole("group", { name: "Project file chooser", exact: true });
    const libraryBox = await chooser.boundingBox();
    const hostBox = await host.boundingBox();
    assert(libraryBox.x >= hostBox.x && libraryBox.x + libraryBox.width <= hostBox.x + hostBox.width,
        "An asset picker must stay inside its own editor");
    await button(chooser, "Open art").click();
    await button(chooser, "Choose gauge.svg").click();
    await button(host, "Apply image changes").click();
    await canvas(host).locator('img[src$="gauge.svg"]').waitFor();
    await checkImage(host, "/assets/north/art/gauge.svg");
}

async function mountProjects(page) {
    // Read the build's asset names without navigating through the desktop app.
    const index = await page.request.get(url.href);
    assert(index.ok(), "Could not read the editor build");
    const fixture = new URL("/hosted-project-test-host", url).href;
    await page.route(fixture, route => route.fulfill({
        contentType: "text/html",
        body: `<!doctype html><style>
            main { position:fixed; top:0; width:50vw; height:100vh; z-index:99 }
            #north { left:0 } #south { right:0 }
        </style><main id="north"></main><main id="south"></main>`,
    }));
    await page.goto(fixture);
    await page.evaluate(async ({ html, base, owner, original, topic, topicSource }) => {
        const index = new DOMParser().parseFromString(html, "text/html");
        const asset = selector => new URL(index.querySelector(selector).getAttribute("href"), base).href;
        const { default: init, mount } = await import(asset('link[rel=modulepreload][href*="asciidoc-editor"]'));
        await init({ module_or_path: asset('link[rel=preload][href$=".wasm"]') });
        window.mountEditor = mount;
        window.reads = { north: [], south: [] };
        window.lists = [];
        window.saves = [];
        window.topicSaves = [];
        window.editors = {};
        for (const name of ["north", "south"]) {
            const project = {
                name, document: owner, revision: "draft:A",
                async read(from, target) {
                    window.reads[name].push([from, target]);
                    if (target === "../topics/inspection.adoc") {
                        return { document: topic, source: topicSource, revision: "inspection:1" };
                    }
                    if (target === "details.adoc") {
                        return { document: "topics/details.adoc", source: name + " procedure.\n" };
                    }
                    throw new Error("Missing topic " + target);
                },
            };
            if (name === "north") {
                project.list = async (from, folder, kind) => {
                    window.lists.push([from, folder, kind]);
                    return folder === "" ? [{ name: "art", path: "art" }]
                        : [{ name: "gauge.svg", path: "art/gauge.svg", target: "../art/gauge.svg" }];
                };
                project.save = async (document, revision, source) => {
                    if (document !== owner) {
                        window.topicSaves.push([document, revision, source]);
                        return "inspection:2";
                    }
                    window.saves.push([document, revision, source]);
                    if (window.saves.length === 1) throw new Error("Revision conflict");
                    return window.saves.length === 2 ? "approved:B" : "approved:C";
                };
            }
            window.editors[name] = mount("#" + name, {
                project, value: original, baseUrl: location.origin + "/assets/" + name + "/manuals/",
            });
        }
    }, { html: await index.text(), base: index.url(), owner, original, topic, topicSource });
}
