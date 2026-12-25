// Exercise actual Chromium directory handles in isolated, browser-owned storage.
// Only the native folder picker is substituted. No project service is running.
import assert from "node:assert/strict";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";
import {guardProjectSource, openFromStart} from "./editor-workflow.mjs";
const {chromium} = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const url = process.argv.find(arg => arg.startsWith("--url="))?.slice(6) ?? "http://127.0.0.1:8081/";
const btn = (page, name) => page.getByRole("button", {name, exact:true});
const canvas = page => page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");
const manual = "= Operator guide\n:topics: ../topics\n\nRead the manual.\n\ninclude::{topics}/setup.adoc[]\n";
const topic = "== Setup\n\nInspect the label.\n\nimage::../images/test.svg[Meter]\n";
const browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
try {
    const context = await browser.newContext({viewport:{width:1473,height:900}});
    context.setDefaultTimeout(9000);
    await guardProjectSource(context);
    const errors = [];
    context.on("page", page => page.on("pageerror", e => errors.push(e.message)));
    const page = await context.newPage();
    await page.goto(url);
    await page.evaluate(async ({manual,topic}) => {
        const root = await (await navigator.storage.getDirectory()).getDirectoryHandle("Field guides",{create:true});
        async function create(dir, name, text) {
            const folder = await root.getDirectoryHandle(dir, {create:true});
            const file = await folder.getFileHandle(name,{create:true});
            const writer = await file.createWritable();
            await writer.write(text);
            await writer.close();
        }
        await create("manuals","Guide.asc",manual);
        await create("topics","setup.adoc",topic);
        const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50"><rect width="50" height="50" fill="green"/></svg>';
        await create("images","test.svg",svg);
        for (let n = 10; n < 50; ++n) await create("images",`View ${n}.svg`,svg);
        window.showDirectoryPicker = async () => root;
    }, {manual,topic});
    // The manual opens alone first, from the start screen, so its include
    // needs the folder.
    await openFromStart(page, {name: "Guide.asc", text: manual});
    await btn(page,"Open project").click();
    await page.getByRole("dialog").waitFor();
    await page.keyboard.press("Escape");
    await page.getByRole("dialog").waitFor({state:"detached"});
    await canvas(page).locator("a[data-edit-include]").click();
    const dialog = page.getByRole("dialog");
    await btn(dialog,"Choose folder…").click();
    const first = dialog.locator(".folder-documents button").first();
    assert.match(await first.getAttribute("title"), /topics\/setup.adoc/);
    const filter = dialog.getByRole("searchbox");
    await filter.fill("*.AsC");
    await first.locator("svg.editor-icon").waitFor();
    assert.equal(await first.getAttribute("title"), "manuals/Guide.asc");
    assert.equal(await dialog.locator(".folder-documents button").count(), 1);
    await filter.fill("");
    await first.click();
    const opened = page;
    await canvas(opened).getByText("Inspect the label.").waitFor();
    await btn(page, "Close setup.adoc").click();
    assert(await btn(page,"Show included references").isDisabled());
    await btn(page,"Open project").click();
    await btn(dialog,"Change folder…").waitFor();
    assert.match(await first.getAttribute("title"),/manuals\/Guide.asc/);
    await first.click();
    const project = page;
    await canvas(project).getByText("Inspect the label.").waitFor();
    assert.equal(await page.locator(".status .project-required:visible").count(), 0);
    assert.match(await btn(project,"Open project document").innerText(),/Field guides/);
    const picker = project.locator(".asciidoc-editor:not([hidden]) .project-popup");
    await btn(project,"Open project document").click();
    await picker.getByRole("searchbox").fill("*.SVG");
    const tile = btn(picker,"Preview test.svg");
    await tile.locator('.thumbnail img[src^="blob:"]').evaluate(img => img.decode());
    const last = btn(picker,"Preview View 49.svg");
    assert.equal(await picker.locator(".image-tile").count(), 41);
    assert.equal(await last.locator("img").count(), 0, "Offscreen images must wait until visible");
    const results = picker.locator(".file-results");
    await results.evaluate(list => { list.scrollTop = list.scrollHeight; });
    await last.locator('.thumbnail img[src^="blob:"]').evaluate(img => img.decode());
    await tile.locator("img").waitFor({state:"detached"});
    const scroll = await results.evaluate(list => list.scrollTop);
    await last.click();
    await picker.locator('.file-preview img[src^="blob:"]').evaluate(img => img.decode());
    await page.keyboard.press("Escape");
    await last.locator('.thumbnail img[src^="blob:"]').evaluate(img => img.decode());
    assert.equal(await results.evaluate(list => list.scrollTop), scroll);
    await picker.getByRole("searchbox").fill("test*.svg");
    await tile.locator(".thumbnail img").waitFor();
    assert.equal(await results.evaluate(list => list.scrollTop), 0);
    await btn(picker,"Close file chooser").click();
    await canvas(project).locator("img").first().evaluate(img => img.decode());
    for (const [paragraph,save] of [["Read the manual.","Save to project"],["Inspect the label.","Save included edits"]]) {
        await canvas(project).getByText(paragraph,{exact:true}).click();
        await project.keyboard.press(process.platform==="darwin"?"Meta+ArrowRight":"End");
        await project.keyboard.insertText(" Saved.");
        await btn(project,save).click();
        await project.getByRole("status").getByText(save==="Save to project"?"No unsaved changes":"Included edits saved.",{exact:true}).waitFor();
    }
    await btn(project,"Show included references").click();
    await canvas(project).locator("a[data-edit-include]").click();
    await canvas(page).getByText("Inspect the label. Saved.").waitFor();
    assert.equal(context.pages().length, 1);
    await canvas(page).getByText("Inspect the label. Saved.").click();
    await page.keyboard.press(process.platform==="darwin"?"Meta+ArrowRight":"End");
    await page.keyboard.insertText(" Revised.");
    await btn(page,"Save to project").click();
    await page.getByRole("status").getByText("No unsaved changes",{exact:true}).waitFor();
    await page.getByRole("tab",{name:"manuals/Guide.asc",exact:true}).click();
    await page.getByRole("button", {name: "Show included references", pressed: true}).click();
    await canvas(page).getByText("Inspect the label. Saved. Revised.",{exact:true}).waitFor();
    await btn(page,"Close setup.adoc").click();
    await canvas(project).getByText("Read the manual. Saved.").waitFor();
    await page.getByRole("tab",{name:"Guide.asc",exact:true}).click();
    await canvas(page).getByText("Read the manual.",{exact:true}).waitFor();
    await page.getByRole("tab",{name:"manuals/Guide.asc",exact:true}).click();
    const files = await page.evaluate(async () => {
        const root = await window.showDirectoryPicker();
        const get = async (directory, name) => {
            const folder = await root.getDirectoryHandle(directory);
            const handle = await folder.getFileHandle(name);
            return (await handle.getFile()).text();
        };
        return [await get("manuals","Guide.asc"), await get("topics","setup.adoc")];
    });
    assert.equal(files[0], manual.replace("Read the manual.", "Read the manual. Saved."));
    assert.equal(files[1], topic.replace("Inspect the label.", "Inspect the label. Saved. Revised."));

    // New documents and imported files are written to the folder itself.
    const shown = page.locator(".asciidoc-editor:not([hidden])");
    await btn(shown,"New document").click();
    const form = page.getByRole("form",{name:"Document settings",exact:true});
    await form.getByLabel("Title",{exact:true}).fill("Night shift");
    await form.getByRole("textbox",{name:/^Folder in project/}).fill("manuals/night");
    await btn(form,"Create document").click();
    await canvas(page).getByRole("heading",{name:"Night shift",exact:true}).waitFor();
    await btn(shown,"Open project document").click();
    for (const folder of ["Open manuals","Open night"]) await btn(picker,folder).click();
    await btn(picker,"Choose Night shift.adoc").waitFor();
    const svg = color => ({name:"Lamp.svg",mimeType:"image/svg+xml",buffer:Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect width="9" height="9" fill="${color}"/></svg>`)});
    for (const [color,name] of [["red","Lamp.svg"],["blue","Lamp-2.svg"],["blue","Lamp-2.svg"]]) {
        await picker.locator(".file-import input").setInputFiles(svg(color));
        await picker.getByText("Added manuals/night/"+name,{exact:true}).waitFor();
        await btn(picker,"Preview "+name).locator('.thumbnail img[src^="blob:"]').evaluate(img => img.decode());
    }
    assert.deepEqual(await page.evaluate(async () => {
        const root = await window.showDirectoryPicker();
        const folder = await (await root.getDirectoryHandle("manuals")).getDirectoryHandle("night");
        const names = [];
        for await (const name of folder.keys()) names.push(name);
        return names.sort();
    }), ["Lamp-2.svg","Lamp.svg","Night shift.adoc"]);
    await btn(picker,"Close file chooser").click();
    await btn(page,"Close Night shift.adoc").click();
    await page.getByRole("tab",{name:"manuals/Guide.asc",exact:true}).click();

    // A tab with an earlier revision must leave the external change intact.
    await page.evaluate(async () => {
        const root = await window.showDirectoryPicker();
        const folder = await root.getDirectoryHandle("manuals");
        const handle = await folder.getFileHandle("Guide.asc");
        const writer = await handle.createWritable();
        await writer.write("= External change");
        await writer.close();
    });
    await canvas(project).getByText("Read the manual. Saved.",{exact:true}).click();
    await project.keyboard.insertText("New text");
    await btn(project,"Save to project").click();
    await project.getByText(/file changed on disk/).waitFor();
    assert.equal(await page.evaluate(async () => {
        const root = await window.showDirectoryPicker();
        const folder = await root.getDirectoryHandle("manuals");
        const handle = await folder.getFileHandle("Guide.asc");
        return (await handle.getFile()).text();
    }), "= External change");
    // The language and appearance this browser keeps for the start screen.
    await page.evaluate(() => {
        const settings = JSON.parse(localStorage.getItem("ade_settings"));
        localStorage.setItem("ade_settings", JSON.stringify({...settings, language: "sv", appearance: "dark"}));
    });
    const swedish = await context.newPage();
    await swedish.goto(url);
    await openFromStart(swedish, {name: "Guide.asc", text: manual, label: "Öppna fil…"});
    await btn(swedish, "Öppna projekt").click();
    const modal = swedish.getByRole("dialog",{name:"Öppna projekt"});
    await btn(modal,"Välj mapp…").waitFor();
    assert(await modal.evaluate(el => {
        const rect = el.getBoundingClientRect();
        return Math.abs(rect.left + rect.width / 2 - innerWidth / 2) < 2
            && Math.abs(rect.top + rect.height / 2 - innerHeight / 2) < 2;
    }), "The folder dialog is centered");
    await swedish.keyboard.press("Escape");
    await modal.waitFor({state:"detached"});
    await btn(swedish, "Öppna fil").waitFor();
    assert.deepEqual(errors,[]);
    console.log("Folder picker, include navigation, images, manual and topic saves and draft isolation passed.");
} finally {
    await browser.close();
}
