// The start screen in the browser build: projects kept by window.adeWorkspace
// in localStorage and IndexedDB, with real Chromium directory handles.
// Only the native folder picker is replaced. It returns folders from the
// origin private file system, which each test case fills with its own files.
//
//   node tests/compatibility/start-screen-workflows.mjs --url=http://127.0.0.1:8081/
import assert from "node:assert/strict";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";
const {chromium} = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const url = process.argv.find(arg => arg.startsWith("--url="))?.slice(6) ?? "http://127.0.0.1:8081/";
const only = process.argv.find(arg => arg.startsWith("--case="))?.slice(7);
const DOT_FILE = ".asciidoc-editor.json";

const button = (parent, name) => parent.getByRole("button", {name, exact: true});
const editors = page => page.locator(".asciidoc-editor:not([hidden])");
const canvas = page => page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");
const alertText = page => page.locator(".start-alert");
const row = (page, name) => page.locator("li.start-project").filter({has: page.locator(".start-name", {hasText: name})});

// The picker answers with the folder named in sessionStorage, which survives
// a reload, or cancels when none is named.
function folderPicker() {
    window.showDirectoryPicker = async () => {
        const path = sessionStorage.getItem("start-test-pick");
        if (path === null) throw new DOMException("The user aborted a request.", "AbortError");
        let folder = await navigator.storage.getDirectory();
        for (const part of path.split("/").filter(Boolean)) folder = await folder.getDirectoryHandle(part);
        return folder;
    };
}

async function pick(page, path) {
    await page.evaluate(path => path === null
        ? sessionStorage.removeItem("start-test-pick")
        : sessionStorage.setItem("start-test-pick", path), path);
}

// Writes files into the origin private file system. Paths use "/".
async function writeFiles(page, files) {
    await page.evaluate(async files => {
        for (const [path, text] of Object.entries(files)) {
            const parts = path.split("/");
            let folder = await navigator.storage.getDirectory();
            for (const part of parts.slice(0, -1)) folder = await folder.getDirectoryHandle(part, {create: true});
            const file = await folder.getFileHandle(parts.at(-1), {create: true});
            const writer = await file.createWritable();
            await writer.write(text);
            await writer.close();
        }
    }, files);
}

async function readFile(page, path) {
    return page.evaluate(async path => {
        const parts = path.split("/");
        let folder = await navigator.storage.getDirectory();
        try {
            for (const part of parts.slice(0, -1)) folder = await folder.getDirectoryHandle(part);
            return await (await (await folder.getFileHandle(parts.at(-1))).getFile()).text();
        } catch (error) {
            if (error.name === "NotFoundError") return null;
            throw error;
        }
    }, path);
}

async function listFolder(page, path) {
    return page.evaluate(async path => {
        let folder = await navigator.storage.getDirectory();
        for (const part of path.split("/").filter(Boolean)) folder = await folder.getDirectoryHandle(part);
        const names = [];
        for await (const name of folder.keys()) names.push(name);
        return names.sort();
    }, path);
}

const settings = page => page.evaluate(() => JSON.parse(localStorage.getItem("ade_settings")));

async function startScreen(page) {
    await button(page, "Open folder…").waitFor();
}

async function waitForDocument(page, heading) {
    await canvas(page).getByRole("heading", {name: heading, exact: true}).waitFor();
}

// The launcher's page: its meta names the workspace API, here answered by
// `answer(request)`, which gets the method, the path after the API's own and
// the body. The caller loads the page again.
async function launcherPage(page, answer) {
    await page.route(url, async route => {
        const response = await route.fetch();
        const metas = '<meta name="asciidoc-launcher" content="/api/workspace">'
            + '<meta name="asciidoc-settings" content="{&quot;language&quot;:&quot;en&quot;,&quot;appearance&quot;:&quot;auto&quot;}">';
        await route.fulfill({response, body: (await response.text()).replace("<head>", "<head>" + metas)});
    });
    await page.route(new URL("api/workspace**", url).href, async route => {
        const request = route.request();
        const path = new URL(request.url()).pathname.split("/api/workspace")[1];
        await route.fulfill({json: answer({method: request.method(), path, body: request.postDataJSON()})});
    });
}

const browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
const cases = [];
const test = (name, run) => cases.push([name, run]);

test("startup shows no editor", async page => {
    await button(page, "Open file…").waitFor();
    // The start screen's host carries the editor class for its styles; no
    // editor is mounted beside it.
    assert.equal(await page.locator(".asciidoc-editor:not(#start-screen)").count(), 0);
    assert.equal(await page.locator("[data-workspace-scope]").count(), 0, "no editor tab");
});

test("a folder link from an earlier visit asks for the folder again", async page => {
    // This page holds no folder for the link's token, as after a reload.
    const alerts = [];
    page.on("dialog", dialog => {
        alerts.push(dialog.message());
        dialog.dismiss();
    });
    await page.goto(new URL("?folder=0123456789abcdef&file=notes/guide.adoc", url).href);
    const dialog = page.getByRole("dialog", {name: "Open project"});
    await dialog.getByText("Choose the folder again to reconnect this document.").waitFor();
    assert.equal(await page.locator("#start-screen .start-actions").count(), 1);
    assert.equal(await page.locator(".asciidoc-editor:not(#start-screen)").count(), 0);
    await page.keyboard.press("Escape");
    await dialog.waitFor({state: "detached"});
    await startScreen(page);
    assert.deepEqual(alerts, [], "the folder dialog is the only message");
});

test("a folder link that can't be opened says why", async page => {
    // A folder link must name a file. Any failure other than a folder to
    // choose again is shown and logged, over a usable start screen.
    const errors = [];
    page.on("console", message => {
        if (message.type() === "error") errors.push(message.text());
    });
    const notice = page.waitForEvent("dialog").then(async dialog => {
        const message = dialog.message();
        await dialog.dismiss();
        return message;
    });
    await page.goto(new URL("?folder=0123456789abcdef", url).href);
    assert.match(await notice, /^Could not open this document\. .*does not name a document to open/);
    await startScreen(page);
    assert.equal(await page.getByRole("dialog", {name: "Open project"}).count(), 0);
    assert.equal(await page.locator(".asciidoc-editor:not(#start-screen)").count(), 0);
    assert.ok(errors.some(text => text.includes("does not name a document to open")), errors.join("\n"));
});

test("create project then reopen after reload", async page => {
    await pick(page, "");
    await button(page, "Create project…").click();
    await page.getByLabel("Project title").fill("Field guide");
    await button(page, "Create").click();
    await waitForDocument(page, "Field guide");
    assert.deepEqual(await listFolder(page, "field-guide"), [DOT_FILE, "field-guide.adoc"]);
    assert.equal(await readFile(page, "field-guide/field-guide.adoc"), "= Field guide\n");
    assert.equal(JSON.parse(await readFile(page, `field-guide/${DOT_FILE}`)).document, "field-guide.adoc");
    const [entry] = (await settings(page)).projects;
    assert.equal(entry.name, "Field guide");
    assert.deepEqual(entry.source, {kind: "browser", handle: entry.id});

    await page.reload();
    await startScreen(page);
    await row(page, "Field guide").locator(".start-open").click();
    await waitForDocument(page, "Field guide");
    assert.equal(await editors(page).count(), 1);
    // Creating the same title again is refused: the folder has files now.
    await page.reload();
    await startScreen(page);
    await button(page, "Create project…").click();
    await page.getByLabel("Project title").fill("Field guide");
    await button(page, "Create").click();
    await alertText(page).getByText("already exists").waitFor();
    assert.equal((await settings(page)).projects.length, 1);
    // Surrounding white space, including U+0085, stays out of the heading and the list.
    await page.getByLabel("Project title").fill("\u0085 Pocket atlas \u0085");
    await button(page, "Create").click();
    await waitForDocument(page, "Pocket atlas");
    assert.equal(await readFile(page, "pocket-atlas/pocket-atlas.adoc"), "= Pocket atlas\n");
    assert.equal((await settings(page)).projects[0].name, "Pocket atlas");
});

test("folder without dot file asks for main document", async page => {
    await writeFiles(page, {
        "Notes/a/one.adoc": "= One\n\nFirst.\n",
        "Notes/b/two.asc": "= Two\n\nSecond.\n",
        "Notes/b/readme.md": "# Not AsciiDoc\n",
    });
    await pick(page, "Notes");
    await button(page, "Open folder…").click();
    const select = page.getByLabel("Main document");
    await select.waitFor();
    assert.deepEqual(await select.locator("option").allTextContents(), ["a/one.adoc", "b/two.asc"]);
    await select.selectOption("b/two.asc");
    assert(await page.getByLabel("Save these settings in the project folder").isChecked());
    await button(page, "Open").click();
    await waitForDocument(page, "Two");
    const dot = JSON.parse(await readFile(page, `Notes/${DOT_FILE}`));
    assert.deepEqual([dot.version, dot.document], [1, "b/two.asc"]);
    assert.equal((await settings(page)).projects[0].document, null);
});

test("saved dot file keeps the theme folders found", async page => {
    // A dot file turns theme discovery off, so saving one records the theme
    // folders that discovery would use, as the desktop app does.
    await writeFiles(page, {
        "Kit/pages/start.adoc": "= Start\n",
        "Kit/pages/themes/print-theme.yml": "extends: default\n",
        "Kit/_themes/screen-theme.yml": "extends: default\n",
        "Kit/styles/other-theme.yml": "extends: default\n",
    });
    await pick(page, "Kit");
    await button(page, "Open folder…").click();
    await button(page, "Open").click();
    await waitForDocument(page, "Start");
    assert.deepEqual(JSON.parse(await readFile(page, `Kit/${DOT_FILE}`)), {
        version: 1, document: "pages/start.adoc", templates: ["_themes", "pages/themes"],
        writerTemplates: ".editor-templates",
    });
});

test("declined dot file is remembered in the list", async page => {
    await writeFiles(page, {
        "Drafts/x.txt": "= Ex\n",
        "Drafts/deep/er/y.ad": "= Why\n\nChosen.\n",
    });
    await pick(page, "Drafts");
    await button(page, "Open folder…").click();
    await page.getByLabel("Main document").selectOption("deep/er/y.ad");
    await page.getByLabel("Save these settings in the project folder").uncheck();
    await button(page, "Open").click();
    await waitForDocument(page, "Why");
    assert.equal(await readFile(page, `Drafts/${DOT_FILE}`), null, "nothing is written without asking");
    assert.equal((await settings(page)).projects[0].document, "deep/er/y.ad");
    // Reopening from the list opens the remembered document directly.
    await page.reload();
    await startScreen(page);
    await row(page, "Drafts").locator(".start-open").click();
    await waitForDocument(page, "Why");
});

test("bad dot file is refused", async page => {
    await writeFiles(page, {
        [`Escaping/${DOT_FILE}`]: JSON.stringify({version: 1, document: "../outside.adoc"}),
        "Escaping/inside.adoc": "= Inside\n",
        [`Garbled/${DOT_FILE}`]: "{not json",
        "Garbled/notes/page.asciidoc": "= Page\n",
        [`Newer/${DOT_FILE}`]: JSON.stringify({version: 2, document: "C:/elsewhere.adoc"}),
        "Newer/doc.adoc": "= Doc\n",
    });
    for (const [folder, reason] of [
        ["Escaping", "path that is not inside the project folder"],
        ["Garbled", "is not valid"],
        ["Newer", "does not name an AsciiDoc main document"],
    ]) {
        await pick(page, folder);
        await button(page, "Open folder…").click();
        const message = alertText(page).getByText(reason);
        await message.waitFor();
        assert.match(await message.innerText(), /^\.asciidoc-editor\.json /, folder);
        assert.equal(await page.getByLabel("Main document").count(), 0, folder);
    }
    assert.equal(await page.locator(".asciidoc-editor .preview").count(), 0);
    assert.deepEqual((await settings(page)).projects, []);
});

test("newer dot file opens read-only", async page => {
    await writeFiles(page, {
        [`Future/${DOT_FILE}`]: JSON.stringify({version: 7, document: "book/main.adoc", shape: {new: true}}),
        "Future/book/main.adoc": "= Future book\n",
    });
    const notice = page.waitForEvent("dialog").then(async dialog => {
        const message = dialog.message();
        await dialog.dismiss();
        return message;
    });
    await pick(page, "Future");
    await button(page, "Open folder…").click();
    await waitForDocument(page, "Future book");
    assert.match(await notice, /newer version/);
    assert.match(await notice, /read-only/);
    assert.equal(JSON.parse(await readFile(page, `Future/${DOT_FILE}`)).version, 7, "never rewritten");
});

test("missing project stays listed", async page => {
    await writeFiles(page, {
        [`Atlas/${DOT_FILE}`]: JSON.stringify({version: 1, document: "src/main.asciidoc"}),
        "Atlas/src/main.asciidoc": "= Atlas\n",
        "Moved/Atlas/src/main.asciidoc": "= Moved atlas\n",
        [`Moved/Atlas/${DOT_FILE}`]: JSON.stringify({version: 1, document: "src/main.asciidoc"}),
    });
    await pick(page, "Atlas");
    await button(page, "Open folder…").click();
    await waitForDocument(page, "Atlas");
    const [{id}] = (await settings(page)).projects;
    const forget = () => page.evaluate(id => new Promise((ok, fail) => {
        const request = indexedDB.open("asciidoc-editor-workspace");
        request.onerror = () => fail(request.error);
        request.onsuccess = () => {
            const store = request.result.transaction("folders", "readwrite").objectStore("folders");
            const removed = store.delete(id);
            removed.onsuccess = () => { request.result.close(); ok(); };
            removed.onerror = () => fail(removed.error);
        };
    }), id);
    await forget();
    await page.reload();
    await startScreen(page);
    const atlas = row(page, "Atlas");
    await atlas.getByText("Unavailable", {exact: true}).waitFor();
    // Opening it refuses with a message and keeps the entry.
    await atlas.locator(".start-open").click();
    await alertText(page).getByText("missing").waitFor();
    assert.equal((await settings(page)).projects.length, 1);
    // Locate… points the entry at another folder and keeps its id.
    await pick(page, "Moved/Atlas");
    await button(atlas, "Locate…").click();
    await waitForDocument(page, "Moved atlas");
    assert.deepEqual((await settings(page)).projects.map(entry => entry.id), [id]);

    await forget();
    await page.reload();
    await startScreen(page);
    await row(page, "Atlas").getByText("Unavailable", {exact: true}).waitFor();
    await button(row(page, "Atlas"), "Remove from list").click();
    await page.getByText("No recent projects.").waitFor();
    assert.deepEqual((await settings(page)).projects, []);
    assert.deepEqual(await listFolder(page, "Atlas"), [DOT_FILE, "src"], "removing never deletes files");
});

test("reopening an open project does not add a tab", async page => {
    await writeFiles(page, {"Single/chapter.adoc": "= Only chapter\n"});
    await pick(page, "Single");
    await button(page, "Open folder…").click();
    await button(page, "Open").click();
    await waitForDocument(page, "Only chapter");
    const [{id}] = (await settings(page)).projects;
    const tabs = () => page.locator("[data-workspace-scope]").count();
    const before = await tabs();
    for (let n = 0; n < 2; ++n) {
        const outcome = await page.evaluate(id => window.adeWorkspace.openProject(id), id);
        assert.deepEqual(outcome, {status: "opened", navigate: null});
    }
    assert.equal(await tabs(), before);
    assert.equal(await editors(page).count(), 1);
});

test("open file is not listed", async page => {
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(page, "Open file…").click()]);
    assert.equal(await chooser.element().getAttribute("accept"), ".adoc,.asciidoc,.asc,.ad,.txt");
    await chooser.setFiles({name: "loose-notes.ad", mimeType: "text/plain", buffer: Buffer.from("= Loose notes\n\nText.\n")});
    await waitForDocument(page, "Loose notes");
    assert.deepEqual((await settings(page)).projects, []);
    await page.reload();
    await startScreen(page);
    await page.getByText("No recent projects.").waitFor();
});

test("preferences persist across reload", async page => {
    const menu = page.locator("details.preferences");
    await menu.locator("summary").click();
    await button(menu, "Svenska").click();
    await page.waitForFunction(() => document.documentElement.lang === "sv");
    await button(menu, "Mörkt").click();
    await page.waitForFunction(() => document.body.getAttribute("data-ade-theme") === "dark");
    const saved = await settings(page);
    assert.deepEqual([saved.language, saved.appearance], ["sv", "dark"]);
    await page.reload();
    await button(page, "Öppna mapp…").waitFor();
    assert.equal(await page.evaluate(() => document.documentElement.lang), "sv");
    assert.equal(await page.evaluate(() => document.body.getAttribute("data-ade-theme")), "dark");
});

test("a choice made in a document shows on the start screen", async page => {
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(page, "Open file…").click()]);
    await chooser.setFiles({name: "memo.txt", mimeType: "text/plain", buffer: Buffer.from("= Memo\n\nText.\n")});
    await waitForDocument(page, "Memo");
    const menu = editors(page).locator("details.preferences");
    await menu.locator("summary").click();
    await button(menu, "Svenska").click();
    await button(menu, "Ljust").click();
    const saved = await settings(page);
    assert.deepEqual([saved.language, saved.appearance], ["sv", "light"]);
    await page.reload();
    await button(page, "Öppna mapp…").waitFor();
    assert.equal(await page.evaluate(() => document.body.getAttribute("data-ade-theme")), "light");
});

test("focus reads the list and preferences again", async page => {
    // Another window opens a project and changes the preferences meanwhile.
    await page.getByText("No recent projects.").waitFor();
    await page.evaluate(() => localStorage.setItem("ade_settings", JSON.stringify({
        version: 1, language: "sv", appearance: "dark",
        projects: [{id: "5a17e0c4d2b9f031", name: "Night shift log", source: {kind: "browser", handle: "5a17e0c4d2b9f031"},
            lastOpened: "2026-03-04T05:06:07Z", document: null, trusted: true}],
    })));
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await row(page, "Night shift log").waitFor();
    await button(page, "Öppna mapp…").waitFor();
    assert.equal(await page.evaluate(() => document.body.getAttribute("data-ade-theme")), "dark");
    // Reading is not saving: the stored settings are as the other window left them.
    const saved = await settings(page);
    assert.deepEqual([saved.language, saved.appearance, saved.projects.length], ["sv", "dark", 1]);
});

test("showing the page reads the list again", async page => {
    // A hidden desktop window shown again may fire no focus event.
    await page.getByText("No recent projects.").waitFor();
    await page.evaluate(() => localStorage.setItem("ade_settings", JSON.stringify({
        version: 1, language: "en", appearance: "light",
        projects: [{id: "c0ffee5a17e0d2b9", name: "Harbour charts", source: {kind: "browser", handle: "c0ffee5a17e0d2b9"},
            lastOpened: "2026-05-06T07:08:09Z", document: "charts.adoc", trusted: true}],
    })));
    assert.equal(await page.evaluate(() => document.visibilityState), "visible");
    await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
    await row(page, "Harbour charts").waitFor();
    await page.waitForFunction(() => document.body.getAttribute("data-ade-theme") === "light");
});

test("unreadable settings are kept aside", async page => {
    // A list this build cannot read, such as one from a newer editor.
    const newer = JSON.stringify({version: 2, language: "sv", appearance: "dark", projects: []});
    await page.evaluate(newer => localStorage.setItem("ade_settings", newer), newer);
    await page.reload();
    await startScreen(page);
    assert.equal(await page.evaluate(() => localStorage.getItem("ade_settings.invalid")), newer);
    const saved = await settings(page);
    assert.deepEqual([saved.version, saved.language, saved.appearance, saved.projects], [1, "en", "auto", []]);
});

test("old preference cookies are migrated", async page => {
    // The cookies as earlier builds wrote them, with no settings saved yet.
    // The first load has finished, and applied its own choices, by then.
    await page.getByText("No recent projects.").waitFor();
    await page.evaluate(() => {
        for (const pair of ["ade_language=sv", "ade_theme=light"])
            document.cookie = pair + "; Max-Age=31536000; Path=/; SameSite=Strict";
        localStorage.removeItem("ade_settings");
    });
    await page.reload();
    await button(page, "Öppna mapp…").waitFor();
    const saved = await settings(page);
    assert.deepEqual([saved.version, saved.language, saved.appearance, saved.projects], [1, "sv", "light", []]);
});

test("the desktop start screen moves old preference cookies into its settings", async (page, context) => {
    // Earlier desktop versions left the cookies behind.
    let saved = {version: 1, language: "en", appearance: "auto", projects: []};
    const puts = [];
    // The browser build's start screen ran first; its store is not the launcher's.
    await page.evaluate(() => localStorage.clear());
    await launcherPage(page, ({method, body}) => {
        if (method === "PUT") {
            puts.push(body);
            saved = {...saved, ...body};
        }
        return {settings: saved, available: {}};
    });
    await context.addCookies(["ade_language=sv", "ade_theme=light"].map(pair => {
        const [name, value] = pair.split("=");
        return {name, value, url, sameSite: "Strict"};
    }));
    await page.goto(url);
    await button(page, "Öppna mapp…").waitFor();
    await page.waitForFunction(() => document.body.getAttribute("data-ade-theme") === "light");
    assert.deepEqual(puts, [{language: "sv", appearance: "light"}]);
    const left = (await context.cookies(url)).filter(cookie => cookie.name.startsWith("ade_"));
    assert.deepEqual(left, [], "the cookies are expired once saved");
    // The next start finds no cookies and saves nothing.
    await page.reload();
    await button(page, "Öppna mapp…").waitFor();
    await page.getByText("Inga senaste projekt.").waitFor();
    assert.equal(puts.length, 1);
    assert.equal(await page.evaluate(() => localStorage.getItem("ade_settings")), null, "the browser store is unused");
});

test("name and email are asked for when versions are available", async page => {
    const settings = {version: 1, language: "en", appearance: "light", projects: [],
        writer: {name: "Kim Berg", email: "kim@example.com"}};
    const created = [];
    let answer = {status: "refused", message: "Your name or email has a character that can't be used."};
    let reads = 0;
    await launcherPage(page, ({path, body}) => {
        if (path === "/create") {
            created.push(body);
            return answer;
        }
        reads += 1;
        return {settings, available: {}, versions: true};
    });
    await page.goto(url);
    await page.getByText("No recent projects.").waitFor();
    await button(page, "Create project…").click();
    const [title, name, email] = ["Project title", "Your name", "Your email (optional)"]
        .map(label => page.getByRole("textbox", {name: label, exact: true}));
    await page.waitForFunction(() => document.activeElement?.id === "start-project-title");
    assert.deepEqual([await name.inputValue(), await email.inputValue()], ["Kim Berg", "kim@example.com"]);
    const about = await name.getAttribute("aria-describedby");
    assert.equal(await page.locator(`#${about}`).innerText(), "Your name and email are kept with each version you save.");
    // The keyboard goes through the fields in order, and Enter needs a name.
    const create = button(page, "Create");
    await page.keyboard.type("Reef survey");
    await page.keyboard.press("Tab");
    await page.keyboard.press("Backspace");
    assert.equal(await name.inputValue(), "");
    assert(await create.isDisabled(), "a name is required");
    await page.keyboard.press("Enter");
    await page.keyboard.type("Åsa <Ek>");
    await page.keyboard.press("Tab");
    await page.keyboard.press("Backspace");
    assert.equal(await email.inputValue(), "");
    // Reading the list again leaves what is typed alone.
    const before = reads;
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await page.waitForFunction(() => !document.querySelector(".start-body[aria-busy=true]"));
    const deadline = Date.now() + 9000;
    while (reads === before) {
        assert(Date.now() < deadline, "focus reads the list again");
        await page.waitForTimeout(20);
    }
    await page.keyboard.press("Enter");
    await alertText(page).getByText("has a character that can't be used").waitFor();
    assert.deepEqual(created, [{title: "Reef survey", name: "Åsa <Ek>", email: ""}]);
    // A refusal keeps the form and what is in it.
    assert.deepEqual([await title.inputValue(), await name.inputValue(), await email.inputValue()],
        ["Reef survey", "Åsa <Ek>", ""]);
    // In a low, narrow window the page scrolls instead of laying parts over each other.
    await page.setViewportSize({width: 380, height: 420});
    const parts = await page.locator(".start-body > *").evaluateAll(all => all.map(part => {
        const box = part.getBoundingClientRect();
        return {name: part.className, top: box.top, bottom: box.bottom, spill: part.scrollHeight - part.clientHeight};
    }));
    parts.forEach((part, n) => {
        assert(part.spill <= 1, `${part.name} is too low for what is in it`);
        if (n) assert(part.top >= parts[n - 1].bottom, `${part.name} is below ${parts[n - 1].name}`);
    });
    await page.setViewportSize({width: 1360, height: 860});
    await name.press("Escape");
    await name.waitFor({state: "detached"});
    await button(page, "Create project…").click();
    assert.deepEqual([await title.inputValue(), await name.inputValue()], ["", "Kim Berg"], "Cancel forgets the changes");
    // The desktop app opens the project in another window, and this page stays.
    answer = {status: "opened", navigate: null};
    settings.writer = {name: "Åsa Ek", email: ""};
    await title.fill("Reef survey");
    await name.fill("Åsa Ek");
    await create.click();
    await name.waitFor({state: "detached"});
    assert.deepEqual(created.at(-1), {title: "Reef survey", name: "Åsa Ek", email: "kim@example.com"});
    await button(page, "Create project…").click();
    await page.waitForFunction(() => document.getElementById("start-writer-email")?.value === "");
    assert.equal(await name.inputValue(), "Åsa Ek", "filled in from last time");
});

test("the browser build asks only for a title", async page => {
    // Also when its settings have a writer, and when a launcher finds no Git
    // or, like an earlier one, says nothing about versions.
    const settings = {version: 1, language: "en", appearance: "light", projects: [],
        writer: {name: "Kim Berg", email: "kim@example.com"}};
    const fields = () => page.locator(".start-form input").evaluateAll(inputs => inputs.map(input => input.id));
    await page.evaluate(settings => localStorage.setItem("ade_settings", JSON.stringify(settings)), settings);
    await page.reload();
    await page.getByText("No recent projects.").waitFor();
    await button(page, "Create project…").click();
    assert.deepEqual(await fields(), ["start-project-title"]);
    let state = {settings, available: {}, versions: false};
    const created = [];
    await launcherPage(page, ({path, body}) => {
        if (path !== "/create") return state;
        created.push(body);
        return {status: "cancelled"};
    });
    for (const title of ["Cloud atlas", "Rain diary"]) {
        await page.goto(url);
        await page.getByText("No recent projects.").waitFor();
        await button(page, "Create project…").click();
        assert.deepEqual(await fields(), ["start-project-title"]);
        await page.getByLabel("Project title").fill(title);
        await button(page, "Create").click();
        await page.waitForFunction(() => !document.querySelector(".start-body[aria-busy=true]"));
        state = {settings, available: {}};
    }
    assert.deepEqual(created, [{title: "Cloud atlas"}, {title: "Rain diary"}]);
});

let failures = 0;
try {
    for (const [name, run] of cases) {
        if (only && !name.includes(only)) continue;
        const context = await browser.newContext({viewport: {width: 1360, height: 860}});
        context.setDefaultTimeout(9000);
        await context.addInitScript(folderPicker);
        const errors = [];
        const page = await context.newPage();
        page.on("pageerror", error => errors.push(error.message));
        try {
            await page.goto(url);
            await startScreen(page);
            await run(page, context);
            assert.deepEqual(errors, []);
            console.log(`PASS ${name}`);
        } catch (error) {
            failures += 1;
            console.log(`FAIL ${name}: ${error.message.split("\n")[0]}`);
        } finally {
            await context.close();
        }
    }
} finally {
    await browser.close();
}
if (failures) {
    console.log(`${failures} start screen case(s) failed.`);
    process.exit(1);
}
console.log("Start screen: created, reopened, configured, refused, located, removed and preferences kept");
