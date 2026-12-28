// The Versions side of the panel, with the project service and the Git on this
// computer. Every project and its settings are in a temporary folder.
//
//   node tests/compatibility/versions-workflows.mjs
import assert from "node:assert/strict";
import {spawn, spawnSync} from "node:child_process";
import {once} from "node:events";
import {access, appendFile, mkdir, mkdtemp, readFile, readdir, realpath, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {dirname, join, resolve} from "node:path";
import {createInterface} from "node:readline";
import {pathToFileURL} from "node:url";
import {editorDist, projectService} from "./project-service.mjs";
import {available} from "./tools.mjs";
const {chromium} = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");

const folder = await realpath(await mkdtemp(join(tmpdir(), "ade-versions-")));
const home = join(folder, "home");
await mkdir(home);
const own = {...process.env, HOME: home, USERPROFILE: home, XDG_CONFIG_HOME: join(home, "config")};
for (const name of Object.keys(own)) if (name.startsWith("GIT_")) delete own[name];
const services = [];
const shown = page => page.locator(".asciidoc-editor:not([hidden])");
const canvas = page => page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");
const panel = (page, name = "Versions") => shown(page).getByRole("tabpanel", {name, exact: true});
const button = (parent, name) => parent.getByRole("button", {name, exact: true});
const rows = page => panel(page).locator(".timeline li > button");
const said = page => panel(page).locator(".versions-said");
const picture = colour => `<svg xmlns="http://www.w3.org/2000/svg" width="60" height="30"><rect width="60" height="30" fill="${colour}"/></svg>`;

let browser;
const check = async (name, body) => {
    await body();
    console.log("PASS " + name);
};
// ---- helpers ----

async function project(name, files) {
    const root = join(folder, name);
    for (const [path, text] of Object.entries(files)) await write(root, path, text);
    return root;
}

async function write(root, path, text) {
    await mkdir(dirname(join(root, path)), {recursive: true});
    await writeFile(join(root, path), text);
}

function git(root, args, when = new Date()) {
    const env = {...own, GIT_CONFIG_NOSYSTEM: "1", GIT_AUTHOR_DATE: when.toISOString(), GIT_COMMITTER_DATE: when.toISOString()};
    const settings = ["-c", "user.name=Robin Vale", "-c", "user.email=robin@example.com", "-c", "init.defaultBranch=main",
        "-c", "commit.gpgSign=false", "-c", "core.autocrlf=false"];
    const {status, stdout, stderr} = spawnSync("git", [...settings, ...args],
        {cwd: root, env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], timeout: 30000});
    assert.equal(status, 0, `git ${args[0]}: ${stderr}`);
    return stdout.trim();
}

function record(root, note, when) {
    git(root, ["add", "-A"]);
    git(root, ["commit", "-q", "--allow-empty-message", "-m", note], when);
}

async function serve(root, document, {env = {}, args = [], port = "0"} = {}) {
    const service = spawn(projectService, ["--project-root", root, "--document", document, "--dist", editorDist,
        "--port", port, "--no-pdf", ...args], {cwd: folder, env: {...own, ...env}, stdio: ["ignore", "pipe", "pipe"]});
    let diagnostic = "";
    service.stderr.on("data", chunk => { diagnostic = (diagnostic + chunk).slice(-3000); });
    const stopped = once(service, "exit");
    services.push([service, stopped]);
    const [banner] = await Promise.race([
        once(createInterface({input: service.stdout}), "line", {signal: AbortSignal.timeout(15000)}), stopped]);
    const address = banner?.match?.(/http:\/\/127\.0\.0\.1:\d+\/$/)?.[0];
    assert(address, "The project service did not start. " + diagnostic);
    return address;
}

// Until every question is answered and no new one follows.
async function quiet(page) {
    for (let still = 0; still < 5; still = page.asked.size ? 0 : still + 1) await page.waitForTimeout(100);
}

// `before` gets the page before it loads anything.
async function open(address, {language, before, viewport = {width: 1400, height: 900}} = {}) {
    const context = await browser.newContext({viewport});
    context.setDefaultTimeout(15000);
    if (language) await context.addInitScript(language => localStorage.setItem("ade_settings",
        JSON.stringify({version: 1, language, appearance: "light", projects: []})), language);
    const page = await context.newPage();
    page.errors = [];
    page.on("pageerror", error => page.errors.push(error.message));
    // The questions about versions that have no answer yet.
    page.asked = new Set();
    page.on("request", request => { if (request.url().includes("/api/versions")) page.asked.add(request); });
    for (const over of ["requestfinished", "requestfailed"]) page.on(over, request => page.asked.delete(request));
    await before?.(page);
    await page.goto(address);
    await shown(page).waitFor();
    await canvas(page).locator("h1").waitFor();
    return page;
}

async function close(page) {
    assert.deepEqual(page.errors, [], "uncaught errors on the page");
    await page.context().close();
}

const showVersions = (page, name = "Versions") => shown(page).getByRole("tab", {name, exact: true}).click();
const openDocument = (page, from, include) => page.evaluate(address => window.adeOpenDocument(address),
    `/?from=${encodeURIComponent(from)}&include=${encodeURIComponent(include)}`);
const fileTab = (page, name) => page.getByRole("tablist", {name: "Open files"}).getByRole("tab", {name, exact: true}).click();

async function type(page, before, more) {
    const paragraph = canvas(page).getByText(before, {exact: true});
    await paragraph.click();
    await paragraph.press("End");
    await page.keyboard.insertText(more);
    await canvas(page).getByText(before + more, {exact: true}).waitFor();
}

// What a person reads in each row, without the note's further lines.
const notes = page => rows(page).locator(".version-note").allTextContents();

async function until(what, body) {
    let last;
    for (const end = Date.now() + 15000; Date.now() < end; await new Promise(done => setTimeout(done, 50))) {
        try { return await body(); } catch (error) { last = error; }
    }
    throw new Error(`${what}: ${last?.message}`);
}

const expectNotes = (page, expected) => until("timeline", async () => assert.deepEqual(await notes(page), expected));

const noGitWords = async page => assert.doesNotMatch(await panel(page).innerText(),
    /\b(commit|branch|push|pull|merge|rebase|checkout|repository|HEAD|index|hash|[0-9a-f]{40})\b/i);

// A headless page never loses the focus by itself.
const leave = page => page.evaluate(async () => {
    document.hasFocus = () => false;
    window.dispatchEvent(new Event("blur"));
    await new Promise(done => setTimeout(done, 20));
    delete document.hasFocus;
});
const comeBack = page => page.evaluate(() => window.dispatchEvent(new Event("focus")));

// ---- checks ----

async function withoutGit() {
    const root = await project("Loose pages", {"pages/one.asc": "= Page one\n\nFirst words.\n"});
    const empty = join(folder, "empty");
    await mkdir(empty);
    const asked = [];
    const page = await open(await serve(root, "pages/one.asc", {env: {PATH: empty, Path: empty}}), {before: page =>
        page.on("request", request => { if (request.url().includes("/api/versions")) asked.push(request.url()); })});
    await check("nothing is asked about versions before the tab is opened", async () => {
        await type(page, "First words.", " Some.");
        await button(shown(page), "Save to project").click();
        await until("the saved text", async () => assert.match(await readFile(join(root, "pages/one.asc"), "utf8"), /Some\./));
        await leave(page);
        await comeBack(page);
        await page.waitForTimeout(300);
        assert.deepEqual(asked, []);
    });
    await check("the panel says what is missing and the document still saves", async () => {
        await showVersions(page);
        await panel(page).getByText("Versions need Git. Install it, then start the editor again.").waitFor();
        await panel(page).getByText("You can still edit and save documents.").waitFor();
        assert.equal(await panel(page).locator("form, ol, footer").count(), 0, "nothing is offered that can't work");
        await shown(page).getByRole("tab", {name: "Edit", exact: true}).click();
        await saveVersion(page).click();
        await panel(page).getByText("Versions need Git. Install it, then start the editor again.").waitFor();
        await type(page, "First words. Some.", " More words.");
        await button(shown(page), "Save to project").click();
        await until("the saved text", async () =>
            assert.equal(await readFile(join(root, "pages/one.asc"), "utf8"), "= Page one\n\nFirst words. Some. More words.\n"));
    });
    await close(page);
}

// A service that doesn't say that it keeps versions, such as an older one. It
// answers the same way for a single file: `test_launcher.py` asks for that.
async function withoutVersions() {
    const root = await project("Single", {"note.txt": "= Single note\n\nWords.\n"});
    const address = await serve(root, "note.txt");
    await check("nothing about versions is shown where there are none", async () => {
        const context = await browser.newContext({viewport: {width: 1400, height: 900}});
        const page = await context.newPage();
        const asked = [];
        await page.route("**/api/**", async route => {
            const path = new URL(route.request().url()).pathname;
            if (path.startsWith("/api/versions")) asked.push(path);
            if (path !== "/api/project") return route.continue();
            const reply = await route.fetch();
            return route.fulfill({response: reply, json: {...await reply.json(), projectVersions: false}});
        });
        await page.goto(address);
        await canvas(page).locator("h1").waitFor();
        assert.equal(await shown(page).locator(".selection-dock").getByRole("tab").count(), 0);
        assert.equal(await shown(page).getByText("Versions", {exact: true}).count(), 0);
        assert.equal(await saveVersion(page).count(), 0);
        await shown(page).getByRole("heading", {name: "Outline"}).waitFor();
        assert.deepEqual(asked, []);
        await context.close();
    });
}

async function longName() {
    const root = await project("Long name", {"notes/a.ad": "= Alpha\n\nOne.\n", ".asciidoc-editor.json": JSON.stringify(
        {version: 1, document: "notes/a.ad", name: "A rather long project name for the northern region"})});
    const page = await open(await serve(root, "notes/a.ad"));
    await check("a long project name stays inside its button", async () => {
        for (const width of [1400, 1100, 900, 420]) {
            await page.setViewportSize({width, height: 700});
            const [button, name, icons] = await bar(page).locator(".project-browser").evaluate(button => {
                const sides = node => [node.getBoundingClientRect().left, node.getBoundingClientRect().right];
                return [sides(button), sides(button.querySelector("span:not(.editor-icon)")), [...button.querySelectorAll(".editor-icon")].map(sides)];
            });
            for (const [left, right] of [name, ...icons])
                assert(left >= button[0] && right <= button[1], `${width}: ${left} to ${right} in ${button}`);
        }
    });
    await close(page);
}

async function starting() {
    const main = "handbook/main.asc", steps = "shared/steps.txt", other = "leaflets/quick.ad";
    const root = await project("Valve handbook", {
        [main]: "= Valve handbook\n:imagesdir: ../art\n\nRead this first.\n\nimage::valve.svg[Valve]\n\ninclude::../shared/steps.txt[]\n"
            + "\nMore about valves.\n".repeat(60),
        [steps]: "Close the valve.\n",
        [other]: "= Quick leaflet\n\nTurn it off.\n",
        "art/valve.svg": picture("teal"),
    });
    const disk = path => readFile(join(root, path), "utf8");
    const address = await serve(root, main);
    // What the service is asked, and what gets in the way of it.
    const asked = [];
    let refuse = null;
    const page = await open(address, {before: page => page.route("**/api/**", async route => {
        const request = route.request();
        const name = `${request.method()} ${new URL(request.url()).pathname}`;
        asked.push(name);
        return await refuse?.(name, route) || route.continue();
    })});
    const versions = panel(page);
    const start = button(versions, "Start keeping versions");

    await check("switching the panel leaves the page as it is", async () => {
        assert.deepEqual(asked.filter(name => name.includes("versions")), [], "nothing is asked before the tab is opened");
        await type(page, "Read this first.", " Then go on.");
        const paragraph = canvas(page).getByText("Read this first. Then go on.", {exact: true});
        await paragraph.dblclick({position: {x: 10, y: 8}});
        await paragraph.evaluate(node => node.ownerDocument.defaultView.scrollTo(0, 140));
        const place = () => paragraph.evaluate(node => [node.ownerDocument.getSelection().toString(),
            node.ownerDocument.defaultView.scrollY, node.ownerDocument.activeElement === node, node.ownerDocument.hasFocus()]);
        const before = await place();
        assert.deepEqual([before[0].trim(), before[1]], ["Read", 140]);
        await showVersions(page);
        await start.waitFor();
        await page.waitForTimeout(100);
        assert.deepEqual(await place(), before);
        assert.equal(await page.evaluate(() => document.activeElement.tagName), "IFRAME", "the panel takes no focus");
        assert.equal(await panel(page, "Edit").count(), 0, "one side is shown at a time");
        await shown(page).getByRole("tab", {name: "Edit", exact: true}).click();
        await panel(page, "Edit").getByRole("heading", {name: "Outline"}).waitFor();
        assert.deepEqual(await place(), before);
        await shown(page).getByTitle(/^Undo/).click();
        await canvas(page).getByText("Read this first.", {exact: true}).waitFor();
        await shown(page).getByTitle(/^Redo/).click();
        await canvas(page).getByText("Read this first. Then go on.", {exact: true}).waitFor();
        await showVersions(page);
    });

    await check("the form is filled in, and says what is missing", async () => {
        const name = versions.getByLabel("Your name", {exact: true});
        assert.equal(await versions.getByLabel("Project name").inputValue(), "Valve handbook");
        assert.equal(await name.inputValue(), "");
        await start.click();
        await versions.getByRole("alert").getByText("Enter your name.").waitFor();
        await until("focus", async () => assert(await name.evaluate(field => field === document.activeElement)));
        assert.equal(await name.getAttribute("aria-invalid"), "true");
        await versions.getByLabel("Project name").fill(" ");
        await start.click();
        await versions.getByRole("alert").getByText("Enter a project name on one line.").waitFor();
        await until("focus", async () => assert(await versions.getByLabel("Project name").evaluate(field => field === document.activeElement)));
        await versions.getByLabel("Project name").fill("Valves");
        await name.fill("Kim Berg");
        await versions.getByLabel("Your email (optional)").fill("kim@example.com");
        // A new answer about the project doesn't take back what was typed.
        await leave(page);
        await comeBack(page);
        await until("a new question", async () => assert(asked.filter(name => name === "GET /api/versions").length > 1));
        assert.equal(await versions.getByLabel("Project name").inputValue(), "Valves");
        assert(!asked.includes("POST /api/versions/start"));
        await assert.rejects(access(join(root, ".git")), "nothing starts by itself");
    });

    await check("a text that can't be saved stops the start and is named", async () => {
        await openDocument(page, main, "../" + other);
        await canvas(page).getByText("Turn it off.").waitFor();
        await type(page, "Turn it off.", " Wait.");
        await appendFile(join(root, other), "\nFrom elsewhere.\n");
        await fileTab(page, "main.asc");
        await start.click();
        await versions.getByRole("alert").getByText(`${other}. The project file changed on disk.`).waitFor();
        assert(!asked.includes("POST /api/versions/start"));
        assert.match(await disk(other), /From elsewhere/, "the file on the disk stays");
        await fileTab(page, "quick.ad");
        await canvas(page).getByText("Turn it off. Wait.", {exact: true}).waitFor();
        page.once("dialog", dialog => dialog.accept());
        await button(page, "Close quick.ad").click();
        await openDocument(page, main, "../" + other);
        await canvas(page).getByText("From elsewhere.").waitFor();
        await type(page, "Turn it off.", " Wait.");
        await fileTab(page, "main.asc");
    });

    await check("a start that failed can be tried again", async () => {
        await type(page, "Read this first. Then go on.", " Now.");
        refuse = (name, route) => name === "PUT /api/project-file" && route.abort().then(() => true);
        await start.click();
        await versions.getByRole("alert").getByText("Could not reach the local service.").waitFor();
        refuse = (name, route) => name === "POST /api/versions/start" && route.fulfill({status: 409, json: {
            error: "Another program is working with this project's history. Try again in a moment."}}).then(() => true);
        await start.click();
        await versions.getByRole("alert").getByText("Another program is working with this project's history.").waitFor();
        await start.waitFor();
        assert.equal(await versions.getByLabel("Your name", {exact: true}).inputValue(), "Kim Berg");
        refuse = null;
    });

    await check("starting versions records the first version", async () => {
        await button(shown(page), "Show included references").click();
        await type(page, "Close the valve.", " Slowly.");
        let go;
        const held = new Promise(done => { go = done; });
        refuse = async name => { if (name === "POST /api/versions/start") await held; };
        const puts = asked.length;
        await start.focus();
        await page.keyboard.press("Enter");
        await said(page).getByText("Saving the first version…").waitFor();
        const bar = shown(page).locator(".workspace-bar");
        await until("the guard", async () => assert.equal(await bar.getAttribute("data-tab-saving"), "true"));
        assert.equal(await start.getAttribute("aria-disabled"), "true");
        // The writer goes on typing meanwhile.
        await until("the start", async () => assert(asked.includes("POST /api/versions/start", puts)));
        await type(page, "Read this first. Then go on. Now.", " Later.");
        await versions.getByRole("heading").focus();
        go();
        refuse = null;
        await said(page).getByText("Versions are turned on, and the first version is saved.").waitFor();
        await until("the guard", async () => assert.equal(await bar.getAttribute("data-tab-saving"), "false"));
        assert.match(git(root, ["show", `HEAD:${main}`]), /Then go on\. Now\.\n/);
        assert.equal(git(root, ["show", `HEAD:${steps}`]), "Close the valve. Slowly.");
        assert.match(git(root, ["show", `HEAD:${other}`]), /Turn it off\. Wait\.\n\nFrom elsewhere\./);
        assert.equal(git(root, ["log", "--format=%an %ae"]), "Kim Berg kim@example.com");
        await expectNotes(page, ["Changes since the last version", "First version"]);
        await button(shown(page), "Save to project").click();
        await until("the saved text", async () => assert.match(await disk(main), /Now\. Later\.\n/));
        await expectNotes(page, ["Changes since the last version", "First version"]);
        await versions.getByText("On this computer only", {exact: true}).waitFor();
        assert.equal(await versions.locator("form").count(), 0);
        await noGitWords(page);
    });

    await check("the project has the name that the writer gave it", async () => {
        const named = async () => {
            await versions.getByLabel("Show the whole project").check();
            await until("the name", async () => assert.equal(await versions.getByRole("heading").first().innerText(), "Valves"));
            assert.equal(await button(shown(page), "Open project document").innerText(), "Valves");
            await versions.getByLabel("Show the whole project").uncheck();
        };
        await named();
        await page.reload();
        await canvas(page).locator("h1").waitFor();
        await showVersions(page);
        await named();
    });
    await close(page);

    await check("the keyboard goes on in the panel after the form is gone", async () => {
        const root = await project("Small", {"a.adoc": "= Small\n\nWords.\n"});
        const page = await open(await serve(root, "a.adoc"));
        await showVersions(page);
        await panel(page).getByLabel("Your name", {exact: true}).fill("Kim Berg");
        await page.keyboard.press("Enter");
        await expectNotes(page, ["No changes since the last version", "First version"]);
        await until("focus", async () => assert.equal(await page.evaluate(() => document.activeElement.textContent), "Small"));
        await page.keyboard.press("Tab");
        assert.equal(await page.evaluate(() => document.activeElement.type), "checkbox");
        await close(page);
    });
}

// Answers that are late, or don't come at all, while versions are turned on.
async function lostAnswers() {
    let root = await project("Halfway", {"a.txt": "= Halfway\n\nWords.\n"});
    let page = await open(await serve(root, "a.txt"));
    const start = page => button(panel(page), "Start keeping versions");
    await check("nothing that is read during a start is shown", async () => {
        await showVersions(page);
        await panel(page).getByLabel("Your name", {exact: true}).fill("Kim Berg");
        let asked = 0, release, go;
        const late = new Promise(done => { release = done; }), held = new Promise(done => { go = done; });
        // The files as they were in the middle of something.
        await page.route("**/api/versions", async route => {
            if (asked++) return route.continue();
            await late;
            return route.fulfill({json: {availability: {state: "paused", message: "Halfway there.", canReturn: false}, writer: null, changes: []}});
        });
        await page.route("**/api/versions/start", async route => { await held; return route.continue(); });
        await leave(page);
        await comeBack(page);
        await until("the held question", async () => assert.equal(asked, 1));
        await start(page).click();
        await said(page).getByText("Saving the first version…").waitFor();
        const answered = page.waitForResponse(reply => reply.url().endsWith("/api/versions"));
        release();
        await answered;
        await page.waitForTimeout(200);
        assert.equal(await panel(page).getByText("Halfway there.").count(), 0);
        await start(page).waitFor();
        await leave(page);
        await comeBack(page);
        await page.waitForTimeout(200);
        assert.equal(asked, 1, "nothing is asked during the start");
        go();
        await expectNotes(page, ["No changes since the last version", "First version"]);
        assert.equal(asked, 2, "the project is read again afterwards");
    });
    await close(page);

    root = await project("Lost", {"b.ad": "= Lost\n\nWords.\n"});
    page = await open(await serve(root, "b.ad"));
    await check("an error goes away when it is no longer true", async () => {
        await showVersions(page);
        await panel(page).getByLabel("Your name", {exact: true}).fill("Kim Berg");
        // The service does it, but its answer never comes.
        await page.route("**/api/versions/start", async route => { await route.fetch(); return route.abort(); });
        await start(page).click();
        await expectNotes(page, ["No changes since the last version", "First version"]);
        await until("no error", async () => assert.equal(await panel(page).getByRole("alert").count(), 0));
    });
    await close(page);

    root = await project("Refused", {"c.asc": "= Refused\n\nWords.\n"});
    git(root, ["init", "-q"]);
    record(root, "Earlier", new Date());
    page = await open(await serve(root, "c.asc"));
    await check("an error goes away when the writer goes on", async () => {
        await showVersions(page);
        await button(panel(page), "Use it on this computer only").click();
        await panel(page).getByRole("alert").getByText("Enter your name.").waitFor();
        await rows(page).nth(1).click();
        await until("no error", async () => assert.equal(await panel(page).getByRole("alert").count(), 0));
    });
    await close(page);
}

// The first version has what the writer sees, in every open document. The
// service refuses each start here, so the same button saves again and again.
async function savingFirst() {
    const main = "manual/main.adoc", steps = "manual/parts/steps.adoc", notes = "extra/notes.txt";
    const root = await project("Everything open", {
        [main]: "= Main page\r\n\r\nFirst line.\r\n\r\ninclude::parts/steps.adoc[]\r\n",
        [steps]: "Step one.\n",
        [notes]: "= Notes\n\nNote text.\n",
    });
    const disk = path => readFile(join(root, path), "utf8");
    const address = await serve(root, main);
    let page, puts = [], delay = 0, starts = 0;
    const busy = {en: "Another program is working with this project's history. Try again in a moment."};
    async function begin(language) {
        if (page) await close(page);
        page = await open(address, {language});
        await page.route("**/api/versions/start", route => { starts++; return route.fulfill({status: 409, json: {error: busy.en}}); });
        await page.route("**/api/project-file", async route => {
            if (route.request().method() !== "PUT") return route.continue();
            puts.push(route.request().postDataJSON().document);
            if (delay) await new Promise(done => setTimeout(done, delay));
            return route.continue();
        });
        await shown(page).getByRole("button", {name: language === "sv" ? "Visa filreferenser" : "Show included references"}).click();
        await canvas(page).getByText(/^Step one\./).waitFor();
    }
    const side = () => shown(page).locator(".versions");
    async function press() {
        if (!await side().isVisible()) await shown(page).getByRole("tab", {name: /^Version(s|er)$/}).click();
        const submit = side().locator("form button[type=submit]");
        await submit.waitFor();
        const name = side().locator("input[autocomplete=name]");
        if (!await name.inputValue()) await name.fill("Kim Berg");
        await submit.click();
    }
    // Resolves when all is saved, or fails with what the panel says instead.
    async function saveAll() {
        const before = starts;
        await press();
        await until("the start", async () => assert(starts > before, await side().getByRole("alert").allTextContents().then(String)));
        await side().getByRole("alert").getByText(busy.en).waitFor();
    }
    async function refused(text) {
        const before = starts;
        await press();
        await side().getByRole("alert").getByText(text).waitFor();
        assert.equal(starts, before, "nothing starts without all texts");
    }
    const unsaved = () => page.locator(".workspace-bar").evaluateAll(bars => bars.map(bar => bar.dataset.tabModified).join());

    await begin();
    await check("all texts in all tabs are saved first", async () => {
        await openDocument(page, main, "../" + notes);
        await canvas(page).getByText("Note text.").waitFor();
        await type(page, "Note text.", " A.");
        await fileTab(page, "main.adoc");
        await type(page, "First line.", " A.");
        await type(page, "Step one.", " A.");
        await saveAll();
        assert.deepEqual([await disk(main), await disk(steps), await disk(notes)], [
            "= Main page\r\n\r\nFirst line. A.\r\n\r\ninclude::parts/steps.adoc[]\r\n", "Step one. A.\n", "= Notes\n\nNote text. A.\n"]);
        assert.equal(await unsaved(), "false,false");
        puts = [];
        await saveAll();
        assert.deepEqual(puts, [], "nothing is written again");
    });
    await check("what is typed during the save is saved too", async () => {
        await type(page, "First line. A.", " B.");
        delay = 700;
        puts = [];
        const saved = saveAll();
        await until("the save", async () => assert(puts.length));
        await type(page, "First line. A. B.", " C.");
        await type(page, "Step one. A.", " C.");
        await saved;
        delay = 0;
        assert.match(await disk(main), /First line\. A\. B\. C\.\r\n/);
        assert.equal(await disk(steps), "Step one. A. C.\n");
    });
    await check("a save that is under way isn't done twice", async () => {
        await type(page, "First line. A. B. C.", " D.");
        delay = 500;
        puts = [];
        await button(shown(page), "Save to project").click();
        await saveAll();
        delay = 0;
        assert.deepEqual(puts, [main]);
        assert.match(await disk(main), /C\. D\.\r\n/);
    });
    await check("a tab that is closed meanwhile keeps nobody waiting", async () => {
        await fileTab(page, "notes.txt");
        await type(page, "Note text. A.", " Lost.");
        await fileTab(page, "main.adoc");
        await type(page, "First line. A. B. C. D.", " E.");
        delay = 800;
        puts = [];
        const saved = saveAll();
        await until("the save", async () => assert(puts.length));
        page.once("dialog", dialog => dialog.accept());
        await button(page, "Close notes.txt").click();
        await saved;
        delay = 0;
        assert.match(await disk(main), /D\. E\.\r\n/);
        assert.doesNotMatch(await disk(notes), /Lost/);
    });
    await check("a single file from elsewhere stays unsaved and stops nothing", async () => {
        await page.evaluate(() => window.adeOpenFile("loose.adoc", "= Loose page\n\nBody.\n", false));
        await canvas(page).getByText("Body.").waitFor();
        await type(page, "Body.", " Typed.");
        await fileTab(page, "main.adoc");
        await type(page, "First line. A. B. C. D. E.", " F.");
        await saveAll();
        assert.match(await disk(main), /E\. F\.\r\n/);
        assert.equal(await unsaved(), "false,true");
    });
    page.on("dialog", dialog => dialog.accept());
    await begin();
    await check("a file with two unsaved texts is named, and both are kept", async () => {
        await openDocument(page, main, "parts/steps.adoc");
        await canvas(page).getByText("Step one. A. C.").waitFor();
        await type(page, "Step one. A. C.", " Own.");
        await fileTab(page, "main.adoc");
        await type(page, "Step one. A. C.", " Included.");
        await refused(steps + ". The project file changed on disk.");
        assert.equal(await disk(steps), "Step one. A. C. Included.\n");
        await fileTab(page, "steps.adoc");
        await canvas(page).getByText("Step one. A. C. Own.", {exact: true}).waitFor();
        assert.equal(await unsaved(), "false,true");
    });
    page.on("dialog", dialog => dialog.accept());
    await begin("sv");
    await check("a text that another program changed is named in Swedish", async () => {
        await type(page, "First line. A. B. C. D. E. F.", " G.");
        await appendFile(join(root, main), "\r\nFrom elsewhere.\r\n");
        await refused(main + ". Projektfilen har ändrats på datorn");
        assert.match(await disk(main), /F\.\r\n[^]*From elsewhere/);
        await canvas(page).getByText("First line. A. B. C. D. E. F. G.", {exact: true}).waitFor();
    });
    page.on("dialog", dialog => dialog.accept());
    await begin();
    await check("an editor without a tab saves its own text", async () => {
        await page.evaluate(async address => {
            const host = document.createElement("div");
            host.id = "alone";
            host.setAttribute("data-asciidoc-desktop", "");
            document.body.append(host);
            await window.wasmBindings.mountWorkspaceTab(host, location.origin + address);
        }, `/?from=${encodeURIComponent(main)}&include=${encodeURIComponent("../" + notes)}`);
        const alone = page.locator("#alone"), inside = page.frameLocator("#alone .preview > iframe");
        const text = inside.getByText("Note text. A.", {exact: true});
        await text.evaluate(node => {
            const page = node.ownerDocument, range = page.createRange(), selection = page.getSelection();
            node.focus();
            range.selectNodeContents(node);
            range.collapse(false);
            selection.removeAllRanges();
            selection.addRange(range);
            page.execCommand("insertText", false, " Alone.");
        });
        await inside.getByText("Note text. A. Alone.", {exact: true}).waitFor();
        await alone.getByRole("tab", {name: "Versions", exact: true}).dispatchEvent("click");
        await alone.locator(".versions").locator("input[autocomplete=name]").fill("Kim Berg");
        const before = starts;
        await alone.locator(".versions").locator("form").evaluate(form => form.requestSubmit());
        await until("the start", async () => assert(starts > before));
        assert.match(await disk(notes), /A\. Alone\./);
    });
    await close(page);
}

const day = 24 * 60 * 60 * 1000;
const ago = (days, hour, minute) => {
    const date = new Date(Date.now() - days * day);
    date.setHours(hour, minute, 0, 0);
    return date;
};
const months = {en: ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
    sv: ["jan.", "feb.", "mars", "apr.", "maj", "juni", "juli", "aug.", "sep.", "okt.", "nov.", "dec."]};
// The same rule as in the panel, from the browser's point of view.
function when(date, language = "en") {
    const same = days => new Date(Date.now() - days * day).toDateString() === date.toDateString();
    const clock = date.toTimeString().slice(0, 5);
    if (same(0)) return (language === "sv" ? "Idag " : "Today ") + clock;
    if (same(1)) return (language === "sv" ? "Igår " : "Yesterday ") + clock;
    const short = `${date.getDate()} ${months[language][date.getMonth()]}`;
    return date.getFullYear() === new Date().getFullYear() ? short : `${short} ${date.getFullYear()}`;
}

// Two documents share a text two levels down, and one of them has a picture.
async function guides(name) {
    const root = await project(name, {
        "books/pump.asciidoc": "= Pump guide\n:imagesdir: pictures\n\nCheck the pump.\n\nimage::pump.svg[Pump]\n\ninclude::parts/care.adoc[]\n",
        "books/parts/care.adoc": "Clean it weekly.\n\ninclude::../../common/warning.txt[]\n",
        "common/warning.txt": "Never lift it alone.\n",
        "books/fan.asciidoc": "= Fan guide\n\nCheck the fan.\n",
        "books/pictures/pump.svg": picture("teal"),
    });
    const times = [ago(400, 9, 0), ago(40, 10, 30), ago(30, 16, 5), ago(20, 8, 15), ago(1, 9, 5), new Date(Date.now() - 1000)];
    git(root, ["init", "-q"]);
    record(root, "Everything so far", times[0]);
    await write(root, "books/fan.asciidoc", "= Fan guide\n\nCheck the fan twice.\n");
    record(root, "Fan is checked twice", times[1]);
    await write(root, "common/warning.txt", "Never lift it alone. Ask for help.\n");
    record(root, "Clearer warning", times[2]);
    await write(root, "books/pictures/pump.svg", picture("navy"));
    record(root, "New picture of the pump", times[3]);
    await write(root, "books/pump.asciidoc", (await readFile(join(root, "books/pump.asciidoc"), "utf8")).replace("the pump.", "the pump daily."));
    await write(root, "books/fan.asciidoc", "= Fan guide\n\nCheck the fan daily.\n");
    record(root, "Daily checks", times[4]);
    await write(root, "books/fan.asciidoc", "= Fan guide\n\nCheck the fan daily and clean it.\n");
    record(root, "Fan is cleaned", times[5]);
    return {root, times};
}

async function timeline() {
    const {root, times} = await guides("Two guides");
    git(root, ["config", "asciidoc-editor.branch", "main"]);
    const address = await serve(root, "books/pump.asciidoc");
    const page = await open(address);
    const versions = panel(page);
    const same = "No changes since the last version", changed = "Changes since the last version";
    const ofPump = ["Daily checks", "New picture of the pump", "Clearer warning", "Everything so far"];
    const ofAll = ["Fan is cleaned", ...ofPump.slice(0, 3), "Fan is checked twice", "Everything so far"];

    await check("a document's timeline leaves out other documents", async () => {
        await showVersions(page);
        await expectNotes(page, [same, ...ofPump]);
        await versions.getByRole("heading", {name: "Pump guide", exact: true}).waitFor();
        const shownTimes = await rows(page).locator(".version-time").allTextContents();
        assert.deepEqual(shownTimes, ["Now", ...[4, 3, 2, 0].map(index => when(times[index]))]);
        const newest = rows(page).nth(1).locator("time");
        assert.equal(Date.parse(await newest.getAttribute("datetime")), Math.floor(times[4] / 1000) * 1000);
        assert.match(await newest.getAttribute("title"), new RegExp(`${times[4].getFullYear()}, 09:05$`));
        assert.deepEqual(await rows(page).locator(".version-others").allTextContents(),
            ["Also changed 1 other document", "Also changed 3 other documents"].slice(0, 1).concat("Also changed 1 other document"));
        await noGitWords(page);
    });

    await check("the whole project can be shown", async () => {
        const whole = versions.getByRole("checkbox", {name: "Show the whole project"});
        await rows(page).nth(2).click();
        await whole.check();
        await expectNotes(page, [same, ...ofAll]);
        assert.equal(await versions.locator(".timeline [aria-current]").locator(".version-note").textContent(), "New picture of the pump");
        await rows(page).nth(1).click();
        await whole.uncheck();
        await expectNotes(page, [same, ...ofPump]);
        assert.equal(await rows(page).first().getAttribute("aria-current"), "true", "Now takes the place of a version that is gone");
    });

    await check("a chosen version says who saved it", async () => {
        await rows(page).nth(1).click();
        await versions.getByText("Saved by Robin Vale · 2 files changed").waitFor();
        assert.equal(await rows(page).nth(1).getAttribute("aria-current"), "true");
        assert.equal(await versions.locator(".timeline [aria-current]").count(), 1);
    });

    await check("coming back without a change leaves everything in its place", async () => {
        const before = await rows(page).elementHandles();
        const asked = page.waitForResponse(reply => reply.url().endsWith("/api/versions/list"));
        await leave(page);
        await comeBack(page);
        await asked;
        await page.waitForTimeout(200);
        const after = await rows(page).elementHandles();
        assert.equal(after.length, before.length);
        for (const [index, row] of before.entries())
            assert(await row.evaluate((node, other) => node === other, after[index]), "the rows are the same");
        assert.equal(await rows(page).nth(1).getAttribute("aria-current"), "true");
        // Without having left, there is nothing to ask.
        let questions = 0;
        page.on("request", request => { questions += request.url().includes("/api/versions"); });
        await comeBack(page);
        await canvas(page).getByText("Check the pump daily.").click();
        await page.waitForTimeout(300);
        assert.equal(questions, 0);
    });

    await check("Now follows typing, saving and other programs", async () => {
        await write(root, "books/fan.asciidoc", "= Fan guide\n\nOther words.\n");
        await leave(page);
        await comeBack(page);
        await versions.getByRole("checkbox").check();
        await expectNotes(page, [changed, ...ofAll]);
        await versions.getByRole("checkbox").uncheck();
        await expectNotes(page, [same, ...ofPump]);
        await type(page, "Check the pump daily.", " Twice.");
        await expectNotes(page, [changed, ...ofPump]);
        await button(shown(page), "Save to project").click();
        await until("saved", async () => assert.match(await readFile(join(root, "books/pump.asciidoc"), "utf8"), /Twice/));
        await expectNotes(page, [changed, ...ofPump]);
        // The writer is in the document when another program adds a version.
        record(root, "Twice a day", new Date());
        await page.evaluate(async () => {
            const inside = document.querySelector(".asciidoc-editor:not([hidden]) .preview > iframe").contentWindow;
            document.hasFocus = () => false;
            inside.dispatchEvent(new Event("blur"));
            await new Promise(done => setTimeout(done, 20));
            delete document.hasFocus;
            inside.dispatchEvent(new Event("focus"));
        });
        await expectNotes(page, [same, "Twice a day", ...ofPump]);
    });

    await check("the panel works with the keyboard", async () => {
        // Versions were turned on without this computer knowing the writer.
        const name = versions.getByLabel("Your name", {exact: true});
        await name.fill("Kim Berg");
        await name.press("Enter");
        await said(page).getByText("Your name is saved.").waitFor();
        await name.waitFor({state: "detached"});
        const tab = name => shown(page).getByRole("tab", {name, exact: true});
        await tab("Versions").focus();
        await page.keyboard.press("ArrowRight");
        assert.equal(await tab("Edit").getAttribute("aria-selected"), "true");
        assert(await tab("Edit").evaluate(node => node === document.activeElement));
        assert.equal(await tab("Versions").getAttribute("tabindex"), "-1");
        await page.keyboard.press("ArrowLeft");
        await page.keyboard.press("Home");
        assert.equal(await tab("Edit").getAttribute("aria-selected"), "true");
        await page.keyboard.press("End");
        assert.equal(await tab("Versions").getAttribute("aria-selected"), "true");
        const controls = await tab("Versions").getAttribute("aria-controls");
        assert.equal(await versions.getAttribute("id"), controls);
        await page.keyboard.press("Tab");
        assert(await versions.getByRole("checkbox").evaluate(node => node === document.activeElement));
        for (let step = 0; step < 3; step++) await page.keyboard.press("Tab");
        await page.keyboard.press("Enter");
        assert.equal(await versions.locator("[aria-current] .version-note").textContent(), "Daily checks");
        assert(await rows(page).nth(2).evaluate(node => node === document.activeElement));
        await versions.locator("[aria-current]").getByText("Daily checks").waitFor();
        assert.equal(await said(page).textContent(), "", "what is done is not told for ever");
        const read = await rows(page).nth(2).evaluate(node => node.innerText.replaceAll("\n", " "));
        assert.match(read, /^(Yesterday 09:05|\d+ \w+) Daily checks Also changed 1 other document$/);
    });

    await check("a late answer never replaces a newer one", async () => {
        // An answer to an earlier question must not be taken for the held one.
        await quiet(page);
        let release, fetched = false;
        const late = new Promise(done => { release = done; });
        const ofProject = request => request.url().endsWith("/api/versions/list") && request.postDataJSON().files === null;
        await page.route("**/api/versions/list", async route => {
            if (!ofProject(route.request())) return route.continue();
            const response = await route.fetch();
            fetched = true;
            await late;
            return route.fulfill({response});
        });
        const whole = versions.getByRole("checkbox");
        await whole.check();
        await until("the held answer", async () => assert(fetched));
        await write(root, "books/parts/care.adoc", "Clean it daily.\n\ninclude::../../common/warning.txt[]\n");
        record(root, "Cleaned daily", new Date());
        await whole.uncheck();
        // Only the list was read again. The status can be from before the record.
        await until("the newer answer", async () =>
            assert.deepEqual((await notes(page)).slice(1), ["Cleaned daily", "Twice a day", ...ofPump]));
        assert.equal([...page.asked].filter(ofProject).length, 1, "only the old answer is still to come");
        const answered = page.waitForResponse(reply => ofProject(reply.request()));
        release();
        await answered;
        await page.waitForTimeout(300);
        assert.deepEqual((await notes(page)).slice(1), ["Cleaned daily", "Twice a day", ...ofPump]);
        await page.unroute("**/api/versions/list");
        await leave(page);
        await comeBack(page);
        await expectNotes(page, [same, "Cleaned daily", "Twice a day", ...ofPump]);
    });

    await check("a wait is shown and moves nothing", async () => {
        await quiet(page);
        let release;
        const late = new Promise(done => { release = done; });
        await page.route("**/api/versions/list", async route => { await late; return route.continue(); });
        const places = () => rows(page).evaluateAll(rows => rows.map(row => row.getBoundingClientRect().top));
        const before = await places();
        await versions.getByRole("checkbox").check();
        await versions.getByRole("status").getByText("Reading versions…", {exact: true}).waitFor();
        assert.deepEqual(await places(), before);
        assert.equal(await versions.getByRole("list").getAttribute("aria-busy"), "true");
        release();
        await expectNotes(page, [same, "Cleaned daily", "Twice a day", ...ofAll]);
        assert.equal(await versions.getByText("Reading versions…", {exact: true}).count(), 0);
        assert.equal(await versions.getByRole("list").getAttribute("aria-busy"), null);
        await page.unroute("**/api/versions/list");
        await versions.getByRole("checkbox").uncheck();
        await expectNotes(page, [same, "Cleaned daily", "Twice a day", ...ofPump]);
    });

    await check("what can't be read has a way to try again", async () => {
        const failure = {status: 500, json: {error: "This project's versions couldn't be read or changed."}};
        await page.route("**/api/versions/list", route => route.fulfill(failure));
        await versions.getByRole("checkbox").check();
        await versions.getByRole("alert").getByText("This project's versions couldn't be read or changed.").waitFor();
        assert.equal(await rows(page).count(), 0, "the document's list isn't shown as the project's");
        await page.unroute("**/api/versions/list");
        await button(versions, "Try again").click();
        await expectNotes(page, [same, "Cleaned daily", "Twice a day", ...ofAll]);
        assert.equal(await versions.getByRole("alert").count(), 0);
        await versions.getByRole("checkbox").uncheck();
    });

    await check("another document has a timeline of its own", async () => {
        await openDocument(page, "books/pump.asciidoc", "fan.asciidoc");
        await canvas(page).getByText("Other words.").waitFor();
        await showVersions(page);
        await expectNotes(page, [same, "Twice a day", "Fan is cleaned", "Daily checks", "Fan is checked twice", "Everything so far"]);
        await write(root, "books/new.ad", "= New page\n\nHello.\n");
        await openDocument(page, "books/pump.asciidoc", "new.ad");
        await canvas(page).getByText("Hello.").waitFor();
        await showVersions(page);
        await panel(page).getByText("This document isn't in a version yet.").waitFor();
        await expectNotes(page, [changed]);
        await page.evaluate(() => window.adeOpenFile("loose.adoc", "= Loose page\n\nBody.\n", false));
        await canvas(page).getByText("Body.").waitFor();
        await showVersions(page);
        await panel(page).getByText("This file isn't part of the project, so it has no versions of its own.").waitFor();
        assert.equal(await rows(page).count(), 0);
        // The first document hears of the page that came meanwhile.
        await fileTab(page, "pump.asciidoc");
        await panel(page).getByRole("checkbox").check();
        await until("changes", async () => assert.equal((await notes(page))[0], changed));
    });
    await close(page);
}

async function hiddenPicture() {
    const root = await project("Drafts", {
        "texts/page.adoc": "= Page\n\nWords.\n\nimage::.drafts/sketch.svg[]\n\nimage::done.svg[]\n",
        "texts/.drafts/sketch.svg": picture("teal"),
        "texts/done.svg": picture("navy"),
    });
    git(root, ["init", "-q"]);
    record(root, "Both pictures", new Date());
    await write(root, "texts/done.svg", picture("red"));
    record(root, "Red picture", new Date());
    const page = await open(await serve(root, "texts/page.adoc"));
    await check("a picture that can't have versions doesn't cost the document its own", async () => {
        await showVersions(page);
        await expectNotes(page, ["No changes since the last version", "Red picture", "Both pictures"]);
        assert.equal(await panel(page).getByRole("alert").count(), 0);
    });
    await close(page);
}

async function foundHistory() {
    const {root} = await guides("Old folder");
    git(root, ["remote", "add", "origin", "https://user:secret@dev.azure.com/contoso/Manuals/_git/field-guides"]);
    const settings = () => readFile(join(root, ".git/config"), "utf8");
    const before = [await settings(), git(root, ["rev-parse", "HEAD"])];
    const page = await open(await serve(root, "books/pump.asciidoc"));
    const versions = panel(page);
    await check("an existing history is shown before anything is added", async () => {
        await showVersions(page);
        await versions.getByText("This project already has a history, and it is connected to Azure DevOps (contoso / field-guides).").waitFor();
        await expectNotes(page, ["No changes since the last version", "Daily checks", "New picture of the pump", "Clearer warning", "Everything so far"]);
        assert.equal(await versions.getByText("On this computer only", {exact: true}).count(), 0);
        assert.deepEqual([await settings(), git(root, ["rev-parse", "HEAD"])], before);
        await assert.rejects(access(join(root, ".asciidoc-editor.json")));
        await noGitWords(page);
    });
    await check("the history is used after a click, with the writer's name", async () => {
        const use = button(versions, "Use it on this computer only");
        await use.click();
        await versions.getByRole("alert").getByText("Enter your name.").waitFor();
        assert.deepEqual([await settings(), git(root, ["rev-parse", "HEAD"])], before);
        await versions.getByLabel("Your name", {exact: true}).fill("Kim Berg");
        await use.click();
        await said(page).getByText("Versions are turned on.").waitFor();
        await versions.getByText("On this computer only", {exact: true}).waitFor();
        assert.equal(git(root, ["rev-parse", "HEAD"]), before[1], "nothing is recorded yet");
        assert.equal((await notes(page)).length, 5);
    });
    await check("a project without a version of its own yet can go back too", async () => {
        const settings = () => readFile(join(root, ".asciidoc-editor.json"), "utf8");
        const ours = await settings(), pump = join(root, "books/pump.asciidoc"), text = await readFile(pump, "utf8");
        git(root, ["switch", "-q", "-c", "trial"]);
        await write(root, "books/pump.asciidoc", "= Pump guide\n\nA trial.\n");
        git(root, ["commit", "-q", "-a", "-m", "Trial"]);
        await leave(page);
        await comeBack(page);
        await button(versions, "Go back to the project's own versions").click();
        await said(page).getByText("The project is back at its own versions.").waitFor();
        assert.deepEqual([await readFile(pump, "utf8"), await settings()], [text, ours]);
        assert.equal(git(root, ["branch", "--show-current"]), "main");
    });
    await close(page);

    await check("the name is asked for when this computer doesn't know it", async () => {
        // The name was only known to the first service, which has no settings file.
        const page = await open(await serve(root, "books/fan.asciidoc"));
        await showVersions(page);
        await panel(page).getByText("Enter your name before you save a version.").waitFor();
        await panel(page).getByLabel("Your name", {exact: true}).fill("Kim Berg");
        await button(panel(page), "Save name").click();
        await said(page).getByText("Your name is saved.").waitFor();
        assert.equal(await panel(page).locator("form").count(), 0);
        await close(page);
    });

    await check("a project that can only be read offers no change", async () => {
        const plain = await project("Read only", {"read.txt": "= Read only\n\nWords.\n"});
        let page = await open(await serve(plain, "read.txt", {args: ["--read-only"]}));
        await showVersions(page);
        await panel(page).getByText("The project is open for reading only, so they can't be turned on here.").waitFor();
        assert.equal(await panel(page).getByRole("button").count(), 0);
        assert.equal(await saveVersion(page).count(), 0);
        await close(page);
        page = await open(await serve(root, "books/fan.asciidoc", {args: ["--read-only"]}));
        await showVersions(page);
        await expectNotes(page, ["No changes since the last version", "Fan is cleaned", "Daily checks", "Fan is checked twice", "Everything so far"]);
        assert.equal(await panel(page).locator("form").count(), 0);
        await close(page);
    });
}

async function swedish() {
    const {root, times} = await guides("Två guider");
    const page = await open(await serve(root, "books/pump.asciidoc"), {language: "sv"});
    await check("the panel is in Swedish", async () => {
        await showVersions(page, "Versioner");
        const versions = panel(page, "Versioner");
        await versions.getByText("Projektet har redan en historik.", {exact: true}).waitFor();
        await versions.getByText("Visa hela projektet").waitFor();
        await versions.getByText("Inga ändringar sedan den senaste versionen").waitFor();
        const list = versions.locator(".timeline li > button");
        assert.deepEqual(await list.locator(".version-time").allTextContents(),
            ["Nu", ...[4, 3, 2, 0].map(index => when(times[index], "sv"))]);
        await versions.getByLabel("Ditt namn").fill("Kim Berg");
        await button(versions, "Använd den bara på den här datorn").click();
        await versions.getByRole("status").getByText("Versioner är aktiverade.").waitFor();
        await list.nth(1).click();
        await versions.getByText("Sparad av Robin Vale · 2 ändrade filer").waitFor();
        // The writer's own notes stay as they are.
        assert.equal(await list.nth(1).locator(".version-note").textContent(), "Daily checks");
        assert.equal(await list.nth(1).locator(".version-others").textContent(), "Ändrade även 1 annat dokument");
    });
    await close(page);
}

async function longHistory() {
    const root = await project("Long", {"log.adoc": "= Log\n\nLine 0.\n"});
    git(root, ["init", "-q"]);
    for (let index = 1; index <= 56; index++) {
        await write(root, "log.adoc", `= Log\n\nLine ${index}.\n`);
        record(root, `Line ${index}`, new Date(Date.now() - (60 - index) * day));
    }
    const page = await open(await serve(root, "log.adoc"));
    await check("earlier versions come when they are asked for, and stay", async () => {
        await showVersions(page);
        await until("the first ones", async () => assert.equal(await rows(page).count(), 51));
        let earlier = button(panel(page), "Show earlier versions");
        let release;
        const late = new Promise(done => { release = done; });
        await page.route("**/api/versions/list", async route => { await late; return route.continue(); });
        await earlier.focus();
        const box = await earlier.boundingBox();
        await page.keyboard.press("Enter");
        const waiting = button(panel(page), "Reading versions…");
        await waiting.waitFor();
        await panel(page).getByRole("status").getByText("Reading versions…", {exact: true}).waitFor();
        assert.deepEqual([(await waiting.boundingBox()).y, (await waiting.boundingBox()).height], [box.y, box.height]);
        assert(await waiting.evaluate(node => node === document.activeElement));
        release();
        await until("all", async () => assert.equal(await rows(page).count(), 57));
        assert.equal((await notes(page)).at(-1), "Line 1");
        assert.equal(await earlier.count(), 0);
        await until("focus", async () => assert.match(await page.evaluate(() => document.activeElement.innerText), /Line 6$/));
        await write(root, "log.adoc", "= Log\n\nLine 57.\n");
        record(root, "Line 57", new Date());
        await leave(page);
        await comeBack(page);
        await until("the new one", async () => assert.equal(await rows(page).count(), 58));
        assert.deepEqual([(await notes(page))[1], (await notes(page)).at(-1)], ["Line 57", "Line 1"]);
    });
    await check("the days are right after midnight", async () => {
        const newest = rows(page).nth(1).locator("time");
        assert.match(await newest.textContent(), /^Today /);
        const later = days => page.clock.setFixedTime(new Date(Date.now() + days * day));
        // The window has the focus again, but nothing is asked.
        let asked = 0;
        page.on("request", () => { asked++; });
        await later(1);
        await comeBack(page);
        await until("yesterday", async () => assert.match(await newest.textContent(), /^Yesterday /));
        assert.equal(asked, 0);
        await later(3);
        await panel(page).getByRole("checkbox").check();
        await until("a date", async () => assert.match(await newest.textContent(), /^\d+ \w+( \d+)?$/));
    });
    await close(page);
}

const reason = "The project's files may have changed. Open the project again to see what they have now.";

// The project goes back, but this window gets no answer that says so.
async function backWithoutAnAnswer() {
    const root = await project("Unheard", {
        "manual.asc": "= Manual\n\nOwn words.\n\ninclude::shared/end.txt[]\n",
        "shared/end.txt": "The end.\n",
    });
    git(root, ["init", "-q", "-b", "main"]);
    git(root, ["config", "asciidoc-editor.branch", "main"]);
    record(root, "Own", new Date());
    const elsewhere = async () => {
        git(root, ["switch", "-q", "-C", "trial"]);
        await write(root, "manual.asc", "= Manual\n\nOther words.\n\ninclude::shared/end.txt[]\n");
        record(root, "Trial", new Date());
    };
    const back = page => button(panel(page), "Go back to the project's own versions");
    const offered = async page => {
        await shown(page).getByRole("status").getByText(reason).waitFor();
        await button(shown(page), "Open the project again").waitFor();
        await until("the timeline", async () => assert.deepEqual(await notes(page), ["", "Own"]));
        assert.equal(await panel(page).getByRole("alert").count(), 0);
        await canvas(page).getByText("Other words.").waitFor();
    };
    await elsewhere();
    const address = await serve(root, "manual.asc");
    const [page, other] = [await open(address), await open(address)];
    await openDocument(other, "manual.asc", "shared/end.txt");
    await canvas(other).getByText("The end.").waitFor();
    await fileTab(other, "manual.asc");
    for (const each of [page, other]) {
        await showVersions(each);
        await back(each).waitFor();
    }
    await check("a project that went back offers to open it again, also when the answer is lost", async () => {
        await page.route("**/api/versions/return", async route => { await route.fetch(); return route.abort(); });
        await back(page).click();
        await offered(page);
        assert.equal(git(root, ["branch", "--show-current"]), "main");
    });
    await check("another window finds out that the project went back", async () => {
        await leave(other);
        await comeBack(other);
        await offered(other);
        await noGitWords(other);
        await fileTab(other, "end.txt");
        await shown(other).getByText(reason).waitFor();
    });
    await close(page);
    await close(other);
}

async function changedByAnotherTool() {
    const {root} = await guides("Switched");
    git(root, ["config", "asciidoc-editor.branch", "main"]);
    git(root, ["switch", "-q", "-c", "trial"]);
    await write(root, "books/pump.asciidoc", "= Pump guide\n\nA trial.\n");
    record(root, "Trial", new Date());
    const page = await open(await serve(root, "books/pump.asciidoc"));
    const versions = panel(page);
    const back = button(versions, "Go back to the project's own versions");
    const pump = join(root, "books/pump.asciidoc");
    const message = versions.getByText("This project was changed by another program, so its versions can't be changed here.");
    const changed = versions.getByText("This project was changed by another program, and it has later changes that the other program hasn't saved. "
        + "Undo them, or save them with that program. Then you can go back to the project's own versions.");
    const refused = versions.getByRole("alert").getByText("Some documents have text that isn't saved. "
        + "Undo it, or download a copy first and then undo it. Then go back.");
    const sent = [];
    page.on("request", request => { if (["PUT", "POST"].includes(request.method())) sent.push(new URL(request.url()).pathname); });
    const wrote = () => sent.filter(path => !path.endsWith("/list"));
    await check("going back never saves text by itself", async () => {
        await showVersions(page);
        await message.waitFor();
        await until("its own versions", async () => assert((await notes(page)).includes("Everything so far")));
        assert(!(await notes(page)).includes("Trial"));
        await noGitWords(page);
        await type(page, "A trial.", " Typed.");
        sent.length = 0;
        await back.click();
        await refused.waitFor();
        await back.waitFor();
        await noGitWords(page);
        // The same for text in another tab.
        await shown(page).getByTitle(/^Undo/).click();
        await canvas(page).getByText("A trial.", {exact: true}).waitFor();
        await openDocument(page, "books/pump.asciidoc", "fan.asciidoc");
        await type(page, "Check the fan daily and clean it.", " Lost.");
        await fileTab(page, "pump.asciidoc");
        await rows(page).nth(1).click();
        assert.equal(await refused.count(), 0);
        await back.click();
        await refused.waitFor();
        assert.deepEqual(wrote(), [], "nothing is written or asked for");
        assert.equal(await readFile(pump, "utf8"), "= Pump guide\n\nA trial.\n");
        assert.equal(git(root, ["branch", "--show-current"]), "trial");
        await fileTab(page, "fan.asciidoc");
        page.once("dialog", dialog => dialog.accept());
        await button(page, "Close fan.asciidoc").click();
    });
    await check("changes that the other tool hasn't saved are explained", async () => {
        await fileTab(page, "pump.asciidoc");
        await type(page, "A trial.", " Typed.");
        await button(shown(page), "Save to project").click();
        await changed.waitFor();
        assert.equal(await back.count(), 0);
        assert.equal(await versions.getByRole("alert").count(), 0);
        await noGitWords(page);
        record(root, "Typed", new Date());
        await leave(page);
        await comeBack(page);
        await back.waitFor();
        // A change that the panel doesn't know of yet.
        await write(root, "books/fan.asciidoc", "= Fan guide\n\nFrom elsewhere.\n");
        await back.click();
        await changed.waitFor();
        assert.equal(await versions.getByRole("alert").count(), 0, "it is said once");
        record(root, "Elsewhere", new Date());
        await leave(page);
        await comeBack(page);
        await back.waitFor();
        assert.equal(await versions.getByRole("alert").count(), 0, "the refusal is over");
    });
    const again = parent => button(parent, "Open the project again");
    await check("a project that another tool changed can go back", async () => {
        await openDocument(page, "books/pump.asciidoc", "fan.asciidoc");
        await canvas(page).getByText("From elsewhere.").waitFor();
        await fileTab(page, "pump.asciidoc");
        await back.click();
        await shown(page).getByRole("status").getByText(reason).waitFor();
        assert.equal(git(root, ["branch", "--show-current"]), "main");
        await said(page).getByText("The project is back at its own versions.").waitFor();
        await canvas(page).getByText("A trial. Typed.", {exact: true}).waitFor();
        await until("the timeline", async () => assert((await notes(page)).includes("Daily checks")));
        assert.equal((await notes(page))[0], "", "the page isn't compared with files it doesn't show");
        // The offer stays, whatever else is done.
        await versions.getByLabel("Your name", {exact: true}).fill("Kim Berg");
        await button(versions, "Save name").click();
        await said(page).getByText("Your name is saved.").waitFor();
        await again(shown(page)).waitFor();
        await shown(page).getByText(reason).waitFor();
        assert.equal((await notes(page))[0], "");
        await noGitWords(page);
    });
    await check("every open document hears that the project went back", async () => {
        await fileTab(page, "fan.asciidoc");
        await canvas(page).getByText("From elsewhere.").waitFor();
        await panel(page, "Edit").waitFor();
        await shown(page).getByText(reason).waitFor();
        await fileTab(page, "pump.asciidoc");
        await again(shown(page)).click();
        await canvas(page).getByText("Check the pump daily.").waitFor();
        assert.equal(await again(page).count(), 0);
    });
    await check("a change that another program hasn't finished is explained", async () => {
        await write(root, ".git/MERGE_HEAD", git(root, ["rev-parse", "trial"]) + "\n");
        await showVersions(page);
        await versions.getByText("Another program has started a change in this project and not finished it. Finish it there first.").waitFor();
        assert.equal(await back.count(), 0);
        await until("the timeline", async () => assert((await notes(page)).includes("Daily checks")));
        await noGitWords(page);
        // It's finished there. This window can't tell what it did to the files.
        await rm(join(root, ".git/MERGE_HEAD"));
        await leave(page);
        await comeBack(page);
        await shown(page).getByRole("status").getByText(reason).waitFor();
        assert.equal(await panel(page).getByText("back at its own versions").count(), 0);
    });
    await close(page);
}

// ---- saving a version ----

const bar = page => shown(page).locator(".workspace-bar");
const saveVersion = page => bar(page).locator(".save-version");
const dialog = page => shown(page).getByRole("dialog");
const noteField = page => dialog(page).getByRole("textbox");
const confirm = page => button(dialog(page), "Save version");
const cancel = page => button(dialog(page), "Cancel");
const tick = (page, name) => dialog(page).getByRole("checkbox", {name});
const status = page => shown(page).locator(".status");
// What a person reads in each row, with its tick.
const listed = page => dialog(page).getByRole("listitem").evaluateAll(rows => rows.map(row => [
    row.querySelector("input").checked ? "+" : "-", row.querySelector(".version-dialog-name").textContent, row.querySelector(".version-dialog-what").textContent].join(" ")));
const expectListed = (page, expected) => until("the list", async () => assert.deepEqual(await listed(page), expected));
const expectNote = (page, expected) => until("the note", async () => assert.equal(await noteField(page).inputValue(), expected));
// Its element goes a moment after it closes, and until then no new one opens.
const closed = page => until("the end of the dialog", async () => assert.equal(await shown(page).locator("dialog").count(), 0));
const expectAvailable = (page, expected) => until("the button", async () =>
    assert.equal(await saveVersion(page).getAttribute("aria-disabled"), expected ? null : "true"));
const recorded = (root, path) => git(root, ["show", `HEAD:${path}`]);
const versionsOf = root => Number(git(root, ["rev-list", "--count", "HEAD"]));
const nothing = "Nothing has changed since the last version.";

// Versions are on, and the last one has everything.
async function kept(name, files) {
    const root = await project(name, files);
    git(root, ["init", "-q"]);
    git(root, ["config", "asciidoc-editor.branch", "main"]);
    record(root, "Start", ago(3, 9, 0));
    return root;
}

// The service of a test has no settings file, so it's told who saves versions.
async function openKept(address, options) {
    const page = await open(address, options);
    assert.equal(await page.evaluate(() => fetch("/api/versions/use", {method: "POST", headers: {"content-type": "application/json"},
        body: JSON.stringify({name: "Kim Berg", email: ""})}).then(async reply => { await reply.text(); return reply.status; })), 200);
    return page;
}

async function savingVersions() {
    const main = "guide/start.asc", leaf = "leaf/quick.ad", frost = "shared/frost.txt";
    const root = await kept("Farm", {
        [main]: "= Farm guide\n:toc:\n:imagesdir: ../art\n\nRead this first.\n\nimage::gate.svg[Gate]\n\n== Watering\n\nAt nine.\n\n"
            + "== Vents\n\nOpen them.\n\ninclude::../shared/frost.txt[]\n" + "\nMore about farms.\n".repeat(40),
        [leaf]: "= Quick leaflet\n\nTurn it off.\n\n== Lamps\n\nBright.\n",
        [frost]: "== Frost\n\nCover the beds.\n",
        "art/gate.svg": picture("teal"),
        "tables/prices.csv": "seed,1\n",
    });
    const disk = path => readFile(join(root, path), "utf8");
    const asked = [];
    let refuse = null;
    const page = await openKept(await serve(root, main), {before: page => page.route("**/api/**", async route => {
        const request = route.request();
        const name = `${request.method()} ${new URL(request.url()).pathname}`;
        asked.push(name);
        return await refuse?.(name, route) || route.continue();
    })});

    await check("all open documents are saved first", async () => {
        assert(!asked.includes("GET /api/versions"), "nothing is asked before the writer does something");
        await expectAvailable(page, true);
        await button(shown(page), "Show included references").click();
        await openDocument(page, main, "../" + leaf);
        await type(page, "Bright.", " Very.");
        await fileTab(page, "start.asc");
        await type(page, "At nine.", " Sharp.");
        await type(page, "Cover the beds.", " Tonight.");
        asked.length = 0;
        await saveVersion(page).click();
        await dialog(page).waitFor();
        assert.equal(asked.filter(name => name === "PUT /api/project-file").length, 3);
        assert(asked.lastIndexOf("GET /api/versions") > asked.lastIndexOf("PUT /api/project-file"), "the list is read after everything is saved");
        assert.match(await disk(main), /At nine\. Sharp\.\n/);
        assert.match(await disk(leaf), /Bright\. Very\.\n/);
        assert.equal(await disk(frost), "== Frost\n\nCover the beds. Tonight.\n");
        await expectListed(page, ["+ Farm guide text", "+ Quick leaflet text", "+ Frost text"]);
        await expectNote(page, "Updated Watering and 2 other sections");
        assert.equal(await dialog(page).getByRole("listitem").first().getByTitle(main, {exact: true}).count(), 1);
        await noteField(page).fill("Colder nights");
        await confirm(page).click();
        await closed(page);
        assert.equal(git(root, ["log", "-1", "--format=%s|%an"]), "Colder nights|Kim Berg");
        assert.match(recorded(root, main), /At nine\. Sharp\./);
        assert.match(recorded(root, leaf), /Bright\. Very\./);
        assert.match(recorded(root, frost), /Tonight/);
        await status(page).getByText("The version is saved.").waitFor();
    });

    await check("nothing changed makes the button unavailable", async () => {
        await expectAvailable(page, false);
        assert.equal(await saveVersion(page).getAttribute("title"), nothing);
        await saveVersion(page).click({force: true});
        await status(page).getByText(nothing).waitFor();
        assert.equal(await dialog(page).count(), 0);
        await type(page, "Open them.", " Wide.");
        await expectAvailable(page, true);
        assert.equal(await saveVersion(page).getAttribute("title"), null);
        await shown(page).getByTitle(/^Undo/).click();
        await canvas(page).getByText("Open them.", {exact: true}).waitFor();
        await expectAvailable(page, false);
        // Text in another tab counts too, and so does its save.
        await fileTab(page, "quick.ad");
        await type(page, "Turn it off.", " Now.");
        await fileTab(page, "start.asc");
        await expectAvailable(page, true);
        await fileTab(page, "quick.ad");
        await button(shown(page), "Save to project").click();
        await until("the saved text", async () => assert.match(await disk(leaf), /off\. Now\./));
        await fileTab(page, "start.asc");
        await expectAvailable(page, true);
        await quiet(page);
        await expectAvailable(page, true);
    });

    await check("the suggestion names the changed section", async () => {
        await write(root, leaf, await recorded(root, leaf) + "\n");
        await type(page, "Open them.", " Wide.");
        await saveVersion(page).click();
        await expectListed(page, ["+ Farm guide text"]);
        await expectNote(page, "Updated Vents");
        assert.equal(await noteField(page).evaluate(field => field === document.activeElement && field.value.slice(field.selectionStart, field.selectionEnd)), "Updated Vents");
        await cancel(page).click();
        await closed(page);
        await type(page, "Read this first.", " Then go.");
        await write(root, leaf, (await disk(leaf)).replace("Very.", "Too."));
        await saveVersion(page).click();
        await expectNote(page, "Updated Farm guide and 2 other sections");
        await tick(page, /^Farm guide/).uncheck();
        await expectNote(page, "Updated Lamps");
        await tick(page, /^Quick leaflet/).uncheck();
        await expectNote(page, "");
        await tick(page, /^Farm guide/).check();
        await expectNote(page, "Updated Farm guide and Vents");
        await noteField(page).fill("Mine");
        await tick(page, /^Quick leaflet/).check();
        await page.waitForTimeout(100);
        await expectNote(page, "Mine");
        await cancel(page).click();
        await closed(page);
    });

    await check("a file another program changed is listed", async () => {
        await write(root, "art/gate.svg", picture("navy"));
        await write(root, "art/new gate.svg", picture("red"));
        await write(root, "tables/prices.csv", "seed,2\n");
        await write(root, "extra/later.adoc", "Without a title.\n");
        await saveVersion(page).click();
        await expectListed(page, ["+ gate.svg picture replaced", "+ new gate.svg new", "+ later.adoc new",
            "+ Farm guide text", "+ Quick leaflet text", "+ prices.csv file"]);
        for (const name of [/^Farm guide/, /^Quick leaflet/, /^prices/, /^later/, /^new gate/]) await tick(page, name).uncheck();
        await expectNote(page, "Replaced gate.svg");
        await tick(page, /^new gate/).check();
        await expectNote(page, "Updated 2 files");
        await tick(page, /^gate/).uncheck();
        await expectNote(page, "New picture new gate.svg");
        await tick(page, /^gate/).check();
    });

    await check("an unticked file is offered again", async () => {
        await noteField(page).fill("Pictures");
        await noteField(page).press("Enter");
        await closed(page);
        assert.deepEqual(git(root, ["show", "--name-only", "--format=", "HEAD"]).split("\n"), ["art/gate.svg", "art/new gate.svg"]);
        await rm(join(root, "extra/later.adoc"));
        await rm(join(root, "tables/prices.csv"));
        await saveVersion(page).click();
        await expectListed(page, ["+ Farm guide text", "+ Quick leaflet text", "+ prices.csv removed"]);
        for (const row of [/^Farm guide/, /^Quick leaflet/]) await tick(page, row).uncheck();
        await expectNote(page, "Updated 1 file");
    });

    await check("a version needs a note and a file", async () => {
        const unavailable = async (expected, reason) => until("the reason", async () => {
            assert.equal(await confirm(page).getAttribute("aria-disabled"), expected ? "true" : null);
            assert.equal(await dialog(page).getByRole("status").innerText(), reason);
        });
        const before = versionsOf(root);
        asked.length = 0;
        await noteField(page).fill("  ");
        await unavailable(true, "Describe what changed.");
        await confirm(page).click({force: true});
        await noteField(page).press("Enter");
        await noteField(page).fill("x".repeat(201));
        await unavailable(true, "Describe what changed on one line, with at most 200 characters.");
        await noteField(page).fill("Prices are gone");
        await unavailable(false, "");
        await tick(page, /^prices/).uncheck();
        await unavailable(true, "Choose at least one file.");
        await confirm(page).click({force: true});
        await page.waitForTimeout(150);
        assert(!asked.includes("POST /api/versions/save"));
        assert.equal(versionsOf(root), before);
        await tick(page, /^prices/).check();
    });

    await check("an error keeps the note and the ticks", async () => {
        const before = versionsOf(root);
        refuse = (name, route) => name === "POST /api/versions/save" && route.fulfill({status: 409, json: {
            error: "Another program is working with this project's history. Try again in a moment."}}).then(() => true);
        await confirm(page).click();
        await dialog(page).getByRole("alert").getByText("Another program is working with this project's history. Try again in a moment.").waitFor();
        await expectNote(page, "Prices are gone");
        assert.deepEqual(await listed(page), ["- Farm guide text", "- Quick leaflet text", "+ prices.csv removed"]);
        refuse = (name, route) => name === "POST /api/versions/save" && route.abort().then(() => true);
        await confirm(page).click();
        await dialog(page).getByRole("alert").getByText("Could not reach the local service.").waitFor();
        await expectNote(page, "Prices are gone");
        assert.equal(await confirm(page).getAttribute("aria-disabled"), null);
        refuse = null;
        assert.equal(versionsOf(root), before);
    });

    await check("one press makes one version", async () => {
        const before = versionsOf(root);
        let go;
        const held = new Promise(done => { go = done; });
        refuse = async name => { if (name === "POST /api/versions/save") await held; };
        asked.length = 0;
        await dialog(page).evaluate(dialog => {
            const save = dialog.querySelector("button[type=submit]");
            save.click();
            save.click();
            dialog.querySelector("form").requestSubmit();
        });
        await dialog(page).getByRole("status").getByText("Saving the version…").waitFor();
        assert.equal(await dialog(page).getByRole("alert").count(), 0, "the old error is gone");
        await until("the guard", async () => assert.equal(await bar(page).getAttribute("data-tab-saving"), "true"));
        await noteField(page).focus();
        await page.keyboard.press("Enter");
        for (let press = 0; press < 3; press++) await page.keyboard.press("Escape");
        await cancel(page).click({force: true});
        await confirm(page).click({force: true});
        await page.keyboard.type("x");
        await page.waitForTimeout(200);
        await dialog(page).getByRole("status").getByText("Saving the version…").waitFor();
        await expectNote(page, "Prices are gone");
        assert(await page.evaluate(() => document.querySelector("dialog").matches(":modal")), "the page can't be changed meanwhile");
        go();
        refuse = null;
        await closed(page);
        await until("the guard", async () => assert.equal(await bar(page).getAttribute("data-tab-saving"), "false"));
        assert.equal(asked.filter(name => name === "POST /api/versions/save").length, 1);
        assert.equal(versionsOf(root), before + 1);
        assert.equal(git(root, ["log", "-1", "--format=%s"]), "Prices are gone");
    });

    await check("the page keeps its place, its selection and its steps", async () => {
        const words = canvas(page).getByText("At nine. Sharp.", {exact: true});
        await type(page, "At nine. Sharp.", " Daily.");
        const now = canvas(page).getByText("At nine. Sharp. Daily.", {exact: true});
        const place = () => now.evaluate(node => {
            const selection = node.ownerDocument.getSelection();
            return [selection.toString(), node.contains(selection.anchorNode), node.ownerDocument.defaultView.scrollY, node.ownerDocument.activeElement === node, node.ownerDocument.hasFocus()];
        });
        for (const end of ["cancel", "save"]) {
            await now.dblclick({position: {x: 10, y: 8}});
            await now.evaluate(node => node.ownerDocument.defaultView.scrollTo(0, 120));
            const before = await place();
            assert.deepEqual([before[0].trim(), ...before.slice(1)], ["At", true, 120, true, true]);
            await saveVersion(page).click();
            await dialog(page).waitFor();
            if (end === "cancel") await page.keyboard.press("Escape");
            else await noteField(page).press("Enter");
            await closed(page);
            await until("the same place", async () => assert.deepEqual(await place(), before));
            await quiet(page);
            assert.deepEqual(await place(), before);
        }
        await shown(page).getByTitle(/^Undo/).click();
        await words.waitFor();
        await shown(page).getByTitle(/^Redo/).click();
        await now.waitFor();
    });

    await check("the timeline shows the new version", async () => {
        await showVersions(page);
        await until("the timeline", async () => assert.match((await notes(page))[1], /^Updated /));
        await rows(page).nth(2).click();
        await type(page, "Open them. Wide.", " Always.");
        const press = button(panel(page), "Save version…");
        await press.click();
        await expectNote(page, "Updated Vents");
        await confirm(page).click();
        await closed(page);
        await said(page).getByText("The version is saved.").waitFor();
        await until("the timeline", async () => assert.deepEqual((await notes(page)).slice(0, 2), ["No changes since the last version", "Updated Vents"]));
        assert.equal(await rows(page).nth(3).getAttribute("aria-current"), "true", "the chosen version stays");
        assert.equal(await press.getAttribute("aria-disabled"), "true");
        await noGitWords(page);
    });

    await check("the dialog works with the keyboard", async () => {
        await write(root, "tables/prices.csv", "seed,3\n");
        await write(root, "tables/more.csv", "seed,4\n");
        await type(page, "Open them. Wide. Always.", " Yes.");
        await saveVersion(page).focus();
        await page.keyboard.press("Enter");
        await dialog(page).waitFor();
        const named = dialog(page);
        assert.equal(await named.evaluate(node => document.getElementById(node.getAttribute("aria-labelledby")).textContent), "Save version");
        const active = () => page.evaluate(() => { const at = document.activeElement; return at.closest("label")?.innerText.replace(/\s+/g, " ").trim() || at.innerText || at.tagName; });
        const seen = [await active()];
        for (let step = 0; step < 6; step++) { await page.keyboard.press("Tab"); seen.push(await active()); }
        assert.deepEqual(seen, ["What changed?", "All files", "Farm guide text", "more.csv new", "prices.csv new", "Cancel", "Save version"]);
        for (let step = 0; step < 3; step++) await page.keyboard.press("Shift+Tab");
        await page.keyboard.press("Space");
        assert.equal((await listed(page))[1], "- more.csv new");
        asked.length = 0;
        await page.keyboard.press("Enter");
        await page.waitForTimeout(150);
        assert(!asked.includes("POST /api/versions/save"), "Return in the list saves nothing");
        await page.keyboard.press("Escape");
        await closed(page);
        await until("focus", async () => assert(await saveVersion(page).evaluate(node => node === document.activeElement)));
        await page.keyboard.press("Enter");
        await dialog(page).waitFor();
        assert.equal((await listed(page))[1], "+ more.csv new", "a new dialog starts afresh");
        await cancel(page).focus();
        await page.keyboard.press("Enter");
        await closed(page);
        await until("focus", async () => assert(await saveVersion(page).evaluate(node => node === document.activeElement)));
    });

    await check("a document that can't be saved stops everything and is named", async () => {
        await fileTab(page, "quick.ad");
        await type(page, "Turn it off. Now.", " Mine.");
        await appendFile(join(root, leaf), "\nFrom elsewhere.\n");
        await fileTab(page, "start.asc");
        asked.length = 0;
        await saveVersion(page).click();
        await status(page).getByText(`${leaf}. The project file changed on disk`).waitFor();
        await panel(page).getByRole("alert").getByText(`${leaf}. The project file changed on disk`).waitFor();
        assert.equal(await dialog(page).count(), 0);
        await expectAvailable(page, true);
        // It is still true when the writer goes on.
        await canvas(page).getByText("More about farms.").first().click();
        await page.keyboard.insertText("Even ");
        await until("the text", async () => assert.equal(await bar(page).getAttribute("data-tab-modified"), "true"));
        await status(page).getByText(`${leaf}. The project file changed on disk`).waitFor();
        await fileTab(page, "quick.ad");
        await canvas(page).getByText("Turn it off. Now. Mine.", {exact: true}).waitFor();
        page.once("dialog", dialog => dialog.accept());
        await button(page, "Close quick.ad").click();
    });
    await close(page);
}

// The button of a project that can't save a version yet leads to the panel.
async function savingWithoutVersions() {
    const root = await project("Not yet", {"texts/a.txt": "= Not yet\n\nWords.\n"});
    const page = await open(await serve(root, "texts/a.txt"));
    const disk = path => readFile(join(root, path), "utf8");
    await check("the button leads to the panel when there are no versions yet", async () => {
        await type(page, "Words.", " More.");
        await button(shown(page), "Toggle side panel").first().click();
        await button(shown(page), "Source").click();
        await saveVersion(page).click();
        await button(panel(page), "Start keeping versions").waitFor();
        await until("focus", async () => assert(await panel(page).getByRole("heading").evaluate(node => node === document.activeElement)));
        assert.equal(await dialog(page).count(), 0);
        assert.equal(await disk("texts/a.txt"), "= Not yet\n\nWords.\n", "nothing is saved for it");
        // The same when it is known already.
        await shown(page).getByRole("tab", {name: "Edit", exact: true}).click();
        await saveVersion(page).click();
        await button(panel(page), "Start keeping versions").waitFor();
        await panel(page).getByLabel("Your name", {exact: true}).fill("Kim Berg");
        await button(panel(page), "Start keeping versions").click();
        await said(page).getByText("Versions are turned on, and the first version is saved.").waitFor();
        await expectAvailable(page, false);
    });
    await close(page);

    const other = await kept("Elsewhere", {"b.adoc": "= Elsewhere\n\nWords.\n"});
    const paused = await openKept(await serve(other, "b.adoc"));
    git(other, ["switch", "-q", "-c", "trial"]);
    await check("the button writes nothing while versions are paused", async () => {
        await type(paused, "Words.", " More.");
        await saveVersion(paused).click();
        await panel(paused).getByText("This project was changed by another program, so its versions can't be changed here.").waitFor();
        await button(panel(paused), "Go back to the project's own versions").waitFor();
        assert.equal(await readFile(join(other, "b.adoc"), "utf8"), "= Elsewhere\n\nWords.\n");
        assert.equal(await dialog(paused).count(), 0);
        assert.equal(await button(panel(paused), "Save version…").count(), 0);
    });
    await close(paused);

    const strange = await kept("No name", {"c.ad": "= No name\n\nWords.\n"});
    const unnamed = await open(await serve(strange, "c.ad"));
    await check("the button asks for the writer's name first", async () => {
        await type(unnamed, "Words.", " More.");
        await saveVersion(unnamed).click();
        await panel(unnamed).getByText("Enter your name before you save a version.").waitFor();
        assert.equal(await button(panel(unnamed), "Save version…").count(), 0);
        await panel(unnamed).getByLabel("Your name", {exact: true}).fill("Kim Berg");
        await button(panel(unnamed), "Save name").click();
        await said(unnamed).getByText("Your name is saved.").waitFor();
        await button(panel(unnamed), "Save version…").click();
        await expectListed(unnamed, ["+ No name text"]);
    });
    await close(unnamed);
}

// What the page shows and what the files have can differ.
async function lateText() {
    const main = "book/main.adoc", part = "book/parts/end.ad";
    const root = await kept("Late", {
        [main]: "= Late words\n:toc:\n\nFirst.\n\n== Middle\n\nSecond.\n\ninclude::parts/end.ad[]\n",
        [part]: "== End\n\nThird.\n",
        "book/other.txt": "= Other\n\nWords.\n",
        "notes.csv": "1\n",
    });
    const disk = path => readFile(join(root, path), "utf8");
    const page = await openKept(await serve(root, main));
    // Holds the answer to the next question about the project.
    async function hold() {
        let release, held = false;
        const late = new Promise(done => { release = done; });
        await page.route("**/api/versions", async route => {
            if (held) return route.continue();
            held = true;
            await late;
            return route.continue();
        });
        return {asked: () => until("the question", async () => assert(held)), release};
    }

    await check("what is typed while the list is read is saved too", async () => {
        await type(page, "First.", " One.");
        const {asked, release} = await hold();
        await saveVersion(page).click();
        await saveVersion(page).click({force: true});
        await asked();
        await until("the wait", async () => assert.equal(await saveVersion(page).innerText(), "Preparing…"));
        assert.equal(await saveVersion(page).getAttribute("aria-disabled"), "true");
        assert.equal(await shown(page).getByRole("status").filter({hasText: /^Preparing…$/}).count(), 1, "a screen reader hears it once");
        await type(page, "Second.", " Two.");
        release();
        await dialog(page).waitFor();
        assert.match(await disk(main), /First\. One\.[^]*Second\. Two\./);
        await expectNote(page, "Updated Late words and Middle");
        assert.equal(await saveVersion(page).innerText(), "Save version…");
        await confirm(page).click();
        await closed(page);
        assert.match(recorded(root, main), /First\. One\.[^]*Second\. Two\./);
        await page.unroute("**/api/versions");
    });

    await check("a title that is just being typed is part of the version", async () => {
        const title = canvas(page).locator("#toctitle");
        await title.click();
        await title.press("End");
        await page.keyboard.insertText(" of this book");
        await saveVersion(page).click({force: true});
        await expectListed(page, ["+ Late words text"]);
        assert.match(await disk(main), /:toc-title: Table of Contents of this book/);
        await cancel(page).click();
        await closed(page);
        await write(root, main, recorded(root, main) + "\n");
        await page.reload();
        await canvas(page).locator("h1").waitFor();
    });

    await check("text that comes after the list is shown before it is saved", async () => {
        await write(root, "notes.csv", "2\n");
        const {asked, release} = await hold();
        await saveVersion(page).click();
        await asked();
        const title = canvas(page).locator("#toctitle");
        await title.click();
        await title.press("End");
        await page.keyboard.insertText(" and more");
        release();
        await expectListed(page, ["+ notes.csv file"]);
        await noteField(page).fill("Numbers");
        const before = versionsOf(root);
        await confirm(page).click();
        await dialog(page).getByRole("alert").getByText("More files have changed. Look through the list, then save the version.").waitFor();
        await expectListed(page, ["+ Late words text", "+ notes.csv file"]);
        await expectNote(page, "Numbers");
        assert.equal(versionsOf(root), before);
        await confirm(page).click();
        await closed(page);
        assert.match(recorded(root, main), /:toc-title: .* and more/);
        assert.equal(recorded(root, "notes.csv"), "2");
        await page.unroute("**/api/versions");
    });

    const older = "Another program changed these files, and the page shows their older text: ";
    await check("the dialog says when the page shows older text", async () => {
        await type(page, "First. One.", " Own.");
        await saveVersion(page).click();
        await expectListed(page, ["+ Late words text"]);
        assert.equal(await dialog(page).getByText(older).count(), 0);
        await cancel(page).click();
        await closed(page);
        await button(shown(page), "Show included references").click();
        await canvas(page).getByText("Third.").waitFor();
        await write(root, part, "== End\n\nThird, from elsewhere.\n");
        await saveVersion(page).click();
        await expectListed(page, ["+ Late words text", "+ End text"]);
        await dialog(page).getByText(older + part + ". The version gets the files as they are now.").waitFor();
        await write(root, main, (await disk(main)).replace("Own.", "Other."));
        await cancel(page).click();
        await closed(page);
        await saveVersion(page).click();
        await dialog(page).getByText(older + main + ", " + part).waitFor();
        await confirm(page).click();
        await closed(page);
        assert.match(recorded(root, main), /Other\./);
        assert.match(recorded(root, part), /from elsewhere/);
    });

    await check("a file outside the project isn't part of the version", async () => {
        await write(root, "notes.csv", "3\n");
        await page.evaluate(() => window.adeOpenFile("loose.adoc", "= Loose page\n\nBody.\n", false));
        await canvas(page).getByText("Body.").waitFor();
        await type(page, "Body.", " Typed.");
        await saveVersion(page).click();
        await expectListed(page, ["+ notes.csv file"]);
        await dialog(page).getByText("The file on the page isn't part of the project, so it isn't in this version.").waitFor();
        await confirm(page).click();
        await closed(page);
        assert.equal(await bar(page).getAttribute("data-tab-modified"), "true", "the file keeps its mark");
        await expectAvailable(page, false);
    });

    await check("another document knows of a version when it comes back", async () => {
        await openDocument(page, main, "other.txt");
        await canvas(page).getByText("Words.").waitFor();
        await write(root, "notes.csv", "4\n");
        await showVersions(page);
        await expectAvailable(page, true);
        await quiet(page);
        await fileTab(page, "loose.adoc");
        await saveVersion(page).click();
        await confirm(page).click();
        await closed(page);
        await fileTab(page, "other.txt");
        await expectAvailable(page, false);
    });
    await close(page);
}

// Another program changed a file, and the page shows what it had before.
async function olderText() {
    const one = "north/one.adoc", two = "south/two.asciidoc";
    const root = await kept("Older text", {[one]: "= One\n\nFirst.\n", [two]: "= Two\n\nSecond.\n"});
    const page = await openKept(await serve(root, one));
    const again = () => button(shown(page), "Open the project again");
    const openTwo = async text => {
        await openDocument(page, one, "../" + two);
        await canvas(page).getByText(text, {exact: true}).waitFor();
        await showVersions(page);
        await rows(page).first().waitFor();
        await quiet(page);
    };

    await check("a version of a text that the page doesn't show offers to open the project again", async () => {
        await openTwo("Second.");
        await type(page, "Second.", " Mine.");
        await saveVersion(page).click();
        await confirm(page).click();
        await closed(page);
        await quiet(page);
        assert.equal(await again().count(), 0, "the page shows what the version has");
        await write(root, two, "= Two\n\nSecond, from elsewhere.\n");
        await saveVersion(page).click({force: true});
        await expectListed(page, ["+ Two text"]);
        await confirm(page).click();
        await closed(page);
        await status(page).getByText("The version is saved.").waitFor();
        await again().waitFor();
        await rows(page).nth(1).click();
        await compareNow(page);
        await comparison(page).getByText("The project's files may have changed.").waitFor();
        await button(comparison(page), "Close").click();
    });

    await check("every open document offers it", async () => {
        await fileTab(page, "one.adoc");
        await again().waitFor();
        const loaded = page.waitForEvent("load");
        await again().click();
        await loaded;
        await canvas(page).locator("h1").waitFor();
        await openTwo("Second, from elsewhere.");
        await write(root, two, "= Two\n\nSecond.\n");
        await oldest(page, "Start").click();
        await restoreIn(page).click();
        await status(page).getByText(two + ". The page shows another text than the project folder has now.").waitFor();
        await again().waitFor();
        await fileTab(page, "one.adoc");
        await again().waitFor();
    });
    await close(page);
}

async function lostSaves() {
    const lines = {"in/barn.adoc": "= Barn\n\nStart.\n\n== Doors\n\nShut them.\n\n== Roof\n\nDry.\n", "x.csv": "1\n", "y.txt": "= Yard\n\nWhy.\n"};
    let root = await kept("Barn", lines);
    let page = await openKept(await serve(root, "in/barn.adoc"));
    const doubt = "The local service doesn't answer, so it isn't known whether the version was saved. Choose Save version again when it answers. The same version is never saved twice.";
    const alerts = page => dialog(page).getByRole("alert").innerText();
    const prepared = async (note, ...rows) => {
        // It can still look unavailable, because another program made the changes.
        await saveVersion(page).click({force: true});
        await expectListed(page, rows);
        await noteField(page).fill(note);
        return versionsOf(root);
    };
    const marks = [];
    page.on("request", request => { if (request.url().endsWith("/api/versions/save")) marks.push(request.postDataJSON()); });
    // The service does it, but the answer never comes.
    const loseOne = () => page.route("**/api/versions/save", async route => { await route.fetch(); return route.abort(); }, {times: 1});
    const silence = async () => { for (const path of ["", "/made"]) await page.route("**/api/versions" + path, route => route.abort()); };
    const speak = async () => { for (const path of ["", "/made"]) await page.unroute("**/api/versions" + path); };

    await check("a version whose answer is lost is saved once, and the dialog closes", async () => {
        await type(page, "Shut them.", " Now.");
        await write(root, "x.csv", "2\n");
        const before = await prepared("Doors now", "+ Barn text", "+ x.csv file");
        await loseOne();
        await confirm(page).click();
        await closed(page);
        await status(page).getByText("The version is saved.").waitFor();
        assert.equal(versionsOf(root), before + 1);
        await expectAvailable(page, false);
    });

    await check("without the service, the dialog says that it doesn't know", async () => {
        await write(root, "x.csv", "3\n");
        await write(root, "y.txt", "= Yard\n\nWhy not.\n");
        const before = await prepared("Prices", "+ x.csv file", "+ Yard text");
        await tick(page, /^Yard/).uncheck();
        await loseOne();
        await silence();
        await confirm(page).click();
        await dialog(page).getByRole("alert").getByText(doubt).waitFor();
        await expectNote(page, "Prices");
        assert.deepEqual(await listed(page), ["+ x.csv file", "- Yard text"]);
        await confirm(page).click();
        await until("the same answer", async () => assert.equal(await confirm(page).getAttribute("aria-disabled"), null));
        assert.equal(await alerts(page), doubt);
        // Another program changes a listed file, which must not make a second version.
        await write(root, "x.csv", "4\n");
        await speak();
        await confirm(page).click();
        await closed(page);
        await status(page).getByText("The version is saved.").waitFor();
        assert.equal(versionsOf(root), before + 1);
        assert.equal(recorded(root, "x.csv"), "3");
        await expectAvailable(page, true);
    });

    await check("a note that is changed in doubt isn't lost in silence", async () => {
        const before = await prepared("Prices again", "+ x.csv file", "+ Yard text");
        await tick(page, /^Yard/).uncheck();
        await loseOne();
        await silence();
        await confirm(page).click();
        await dialog(page).getByRole("alert").getByText(doubt).waitFor();
        await noteField(page).fill("Prices and yard");
        await tick(page, /^Yard/).check();
        await speak();
        await confirm(page).click();
        await dialog(page).getByRole("alert").getByText("The version was already saved, with the note “Prices again”.").waitFor();
        await dialog(page).getByRole("alert").getByText("The list shows what is left.", {exact: true}).waitFor();
        await expectListed(page, ["+ Yard text"]);
        await expectNote(page, "Prices and yard");
        assert.equal(versionsOf(root), before + 1);
        await confirm(page).click();
        await closed(page);
        assert.equal(versionsOf(root), before + 2);
    });

    await check("a request that never came is sent again", async () => {
        await write(root, "x.csv", "5\n");
        const before = await prepared("Late prices", "+ x.csv file");
        await page.route("**/api/versions/save", route => route.abort(), {times: 1});
        await silence();
        await confirm(page).click();
        await dialog(page).getByRole("alert").getByText(doubt).waitFor();
        assert.equal(versionsOf(root), before);
        await speak();
        await confirm(page).click();
        await closed(page);
        assert.equal(versionsOf(root), before + 1);
    });

    await check("a service that has forgotten its versions isn't believed", async () => {
        // Started again, it knows no marks, but the project has the version.
        await page.route("**/api/versions/made", route => route.fulfill({json: null}));
        await write(root, "x.csv", "5a\n");
        await write(root, "y.txt", "= Yard\n\nWhy ever.\n");
        const maybe = "The project has a newer version since the list was read, and it may be yours.";
        const left = " The list shows what is left.";
        const before = await prepared("Forgotten", "+ x.csv file", "+ Yard text");
        await tick(page, /^Yard/).uncheck();
        await loseOne();
        await confirm(page).click();
        await until("the doubt", async () => assert.equal((await alerts(page)).replace(/\s+/g, " "), maybe + left));
        assert.deepEqual(await listed(page), ["- Yard text"]);
        await expectNote(page, "Forgotten");
        assert.equal(versionsOf(root), before + 1);
        const place = await dialog(page).boundingBox();
        assert(place.y >= 0 && place.y + place.height <= 900);
        await cancel(page).click();
        await closed(page);

        // The same after a doubt, with a later change in the same file.
        await write(root, "x.csv", "5b\n");
        await prepared("Forgotten too", "+ x.csv file", "+ Yard text");
        await tick(page, /^Yard/).uncheck();
        await loseOne();
        await silence();
        await confirm(page).click();
        await dialog(page).getByRole("alert").getByText(doubt).waitFor();
        await write(root, "x.csv", "5c\n");
        await page.unroute("**/api/versions");
        await page.unroute("**/api/versions/made");
        await page.route("**/api/versions/made", route => route.fulfill({json: null}));
        await confirm(page).click();
        await until("the doubt", async () => assert.equal((await alerts(page)).replace(/\s+/g, " "), maybe + left));
        assert.deepEqual(await listed(page), ["+ x.csv file", "- Yard text"]);
        assert.equal(versionsOf(root), before + 2, "nothing is saved before the writer has seen this");
        await page.unroute("**/api/versions/made");
        await tick(page, /^Yard/).check();
        await confirm(page).click();
        await closed(page);
        assert.equal(versionsOf(root), before + 3);
    });

    const busy = "Another program is working with this project's history. Try again in a moment.";
    const said = async () => (await alerts(page)).replace(/\s+/g, " ");
    await check("a list that can't be read isn't called a new one", async () => {
        await write(root, "x.csv", "5e\n");
        const before = await prepared("Unread", "+ x.csv file");
        await loseOne();
        await silence();
        await confirm(page).click();
        await dialog(page).getByRole("alert").getByText(doubt).waitFor();
        await speak();
        // The status can be read once, to compare the versions, and then no more.
        let asked = 0;
        await page.route("**/api/versions/made", route => route.fulfill({json: null}));
        await page.route("**/api/versions", route => asked++ ? route.fulfill({status: 500, json: {error: busy}}) : route.continue());
        await confirm(page).click();
        await until("what is known", async () => assert.equal(await said(), "The project has a newer version since the list was read, and it may be yours. " + busy));
        await expectListed(page, ["+ x.csv file"]);
        await speak();
        // The doubt isn't forgotten either.
        await write(root, "x.csv", "5f\n");
        await confirm(page).click();
        await closed(page);
        assert.equal(versionsOf(root), before + 1);
        assert.equal(recorded(root, "x.csv"), "5e");
    });

    await check("a refusal is no doubt", async () => {
        await write(root, "x.csv", "5f1\n");
        const before = await prepared("Refused", "+ x.csv file");
        await page.route("**/api/versions/save", route => route.fulfill({status: 409, json: {error: busy}}), {times: 1});
        await page.route("**/api/versions", route => route.abort());
        await confirm(page).click();
        await until("the reason", async () => assert.equal(await said(), busy + " Could not reach the local service."));
        await page.unroute("**/api/versions");
        await confirm(page).click();
        await closed(page);
        assert.equal(versionsOf(root), before + 1);
    });

    await check("what was said about a version goes with the next change", async () => {
        const saved = status(page).getByText("The version is saved.");
        await write(root, "x.csv", "5f2\n");
        await prepared("Said", "+ x.csv file");
        await confirm(page).click();
        await closed(page);
        await saved.waitFor();
        await type(page, "Dry.", " Always.");
        await until("the status bar", async () => assert.equal(await saved.count(), 0));
        await prepared("Drier", "+ Barn text");
        await confirm(page).click();
        await closed(page);
        await saved.waitFor();
        await write(root, "x.csv", "5g\n");
        await prepared("Later", "+ x.csv file");
        assert.equal(await saved.count(), 0, "it would stand beside the next version");
        await confirm(page).click();
        await closed(page);
    });

    await check("a suggestion follows a renewed list", async () => {
        await write(root, "x.csv", "5d\n");
        await write(root, "art/yard.svg", picture("teal"));
        await saveVersion(page).click({force: true});
        await expectListed(page, ["+ yard.svg new", "+ x.csv file"]);
        await expectNote(page, "Updated 2 files");
        git(root, ["add", "x.csv"]);
        git(root, ["commit", "-q", "-m", "Elsewhere"]);
        await tick(page, /^yard/).uncheck();
        await confirm(page).click();
        await expectListed(page, ["- yard.svg new"]);
        assert.equal(await dialog(page).getByRole("alert").locator("p").first().evaluate(node => getComputedStyle(node).color === getComputedStyle(node.parentNode).color), true);
        await tick(page, /^yard/).check();
        await expectNote(page, "New picture yard.svg");
        await confirm(page).click();
        await closed(page);
    });

    await check("every press has a mark of its own", async () => {
        assert(marks.length > 6);
        assert(marks.every(({mark}) => typeof mark === "string" && mark.length > 10));
        assert.equal(new Set(marks.map(({mark}) => mark)).size, marks.length);
    });

    await check("the list is renewed when another window saved first", async () => {
        await write(root, "x.csv", "6\n");
        await write(root, "y.txt", "= Yard\n\nBecause.\n");
        const other = await openKept(await serve(root, "y.txt"));
        await prepared("Mine", "+ x.csv file", "+ Yard text");
        await saveVersion(other).click();
        await expectListed(other, ["+ x.csv file", "+ Yard text"]);
        await tick(other, /^Yard/).uncheck();
        await tick(page, /^Yard/).uncheck();
        await noteField(other).fill("Mine");
        await confirm(other).click();
        await closed(other);
        const before = versionsOf(root);
        await write(root, "z.csv", "1\n");
        await confirm(page).click();
        await until("what is left", async () => assert.deepEqual(await listed(page), ["- Yard text", "+ z.csv new"]));
        assert.match(await alerts(page), /^The files you chose are the same as in the last version now\.\s+The list shows what is left\.\s+More files have changed\. Look through the list, then save the version\.$/);
        await expectNote(page, "Mine");
        // With nothing left, there is no list to look through.
        git(root, ["add", "-A"]);
        git(root, ["commit", "-q", "-m", "Elsewhere"]);
        await confirm(page).click();
        await closed(page);
        await status(page).getByText(nothing).waitFor();
        assert.equal(versionsOf(root), before + 1);
        await close(other);
    });

    await check("what changed meanwhile is found before the button says nothing has", async () => {
        await showVersions(page);
        await expectAvailable(page, false);
        await write(root, "x.csv", "7\n");
        await saveVersion(page).click({force: true});
        await expectListed(page, ["+ x.csv file"]);
        await cancel(page).click();
        await closed(page);
    });

    await check("a press in a document that the writer left is answered", async () => {
        await openDocument(page, "in/barn.adoc", "../y.txt");
        await canvas(page).getByText("Because.").waitFor();
        await quiet(page);
        let release, held = false;
        const late = new Promise(done => { release = done; });
        await page.route("**/api/versions", async route => { held = true; await late; return route.continue(); });
        await saveVersion(page).click();
        await until("the question", async () => assert(held));
        await fileTab(page, "barn.adoc");
        release();
        await status(page).getByText("No version is saved, because you changed to another document. Choose Save version… again.").waitFor();
        await quiet(page);
        assert.equal(await page.locator("dialog").count(), 0, "a dialog that nobody sees would block the window");
        await page.unroute("**/api/versions");
        await type(page, "Start.", " Go.");
        const left = page.locator(".status").getByText("No version is saved, because you changed to another document.");
        await until("the end of the message", async () => assert.equal(await left.count(), 0, "in any document"));
        await saveVersion(page).click();
        await expectListed(page, ["+ Barn text", "+ x.csv file"]);
        await cancel(page).click();
        await closed(page);
    });
    await close(page);
}

// Started without a settings file, a service forgets the writer's name too.
async function savingAcrossARestart() {
    const root = await kept("Restart", {"r.asc": "= Restart\n\nOne.\n", "p/x.csv": "1\n", "p/y.csv": "1\n"});
    const address = await serve(root, "r.asc");
    const {port} = new URL(address);
    const page = await openKept(address);
    const stop = async () => {
        const [service, stopped] = services.at(-1);
        service.kill();
        await stopped;
    };
    const start = () => serve(root, "r.asc", {port});
    const press = async (note, ...rows) => {
        await saveVersion(page).click({force: true});
        await expectListed(page, rows);
        if (note) await noteField(page).fill(note);
    };
    const name = async () => {
        await panel(page).getByLabel("Your name", {exact: true}).fill("Kim Berg");
        await panel(page).getByLabel("Your name", {exact: true}).press("Enter");
        await button(panel(page), "Save version…").waitFor();
    };
    const maybe = "The project has a newer version since the list was read, and it may be yours.";

    await check("after a restart the dialog leads on, and the note is kept", async () => {
        await type(page, "One.", " Two.");
        await write(root, "p/x.csv", "2\n");
        await write(root, "p/y.csv", "2\n");
        await press("Before the stop", "+ x.csv file", "+ y.csv file", "+ Restart text");
        await tick(page, /^y/).uncheck();
        const before = versionsOf(root);
        await page.route("**/api/versions/save", async route => { await route.fetch(); await stop(); return route.abort(); }, {times: 1});
        await confirm(page).click();
        await dialog(page).getByRole("alert").getByText("it isn't known whether the version was saved").waitFor();
        await start();
        await confirm(page).click();
        await closed(page);
        await status(page).getByText(maybe).waitFor();
        await panel(page).getByLabel("Your name", {exact: true}).waitFor();
        await until("focus", async () => assert(await panel(page).evaluate(node => node.contains(document.activeElement))));
        assert.equal(versionsOf(root), before + 1);
        await name();
        await press("", "+ y.csv file");
        await expectNote(page, "Before the stop");
        await cancel(page).click();
        await closed(page);
        await press("", "+ y.csv file");
        await expectNote(page, "Updated 1 file");
        await cancel(page).click();
        await closed(page);
    });

    await check("a kept note doesn't come up for another change", async () => {
        const restart = async () => { await stop(); await start(); };
        await press("Everything", "+ y.csv file");
        await page.route("**/api/versions/save", async route => { await route.fetch(); await restart(); return route.abort(); }, {times: 1});
        await confirm(page).click();
        await closed(page);
        await status(page).getByText(maybe).waitFor();
        await name();
        await write(root, "p/x.csv", "3\n");
        await press("", "+ x.csv file");
        await expectNote(page, "Updated 1 file");
        // The same when somebody else saved the change that it was for.
        await noteField(page).fill("For x");
        await restart();
        await confirm(page).click();
        await closed(page);
        await name();
        record(root, "Elsewhere", new Date());
        await write(root, "p/y.csv", "3\n");
        await press("", "+ y.csv file");
        await expectNote(page, "Updated 1 file");
        await cancel(page).click();
        await closed(page);
    });

    await check("a refusal that only the panel can solve leads there", async () => {
        const before = versionsOf(root);
        await press("Nameless", "+ y.csv file");
        await stop();
        await start();
        await confirm(page).click();
        await closed(page);
        await status(page).getByText("Enter your name first.").waitFor();
        await name();
        await press("", "+ y.csv file");
        await expectNote(page, "Nameless");
        git(root, ["switch", "-q", "-c", "elsewhere"]);
        await confirm(page).click();
        await closed(page);
        await panel(page).getByRole("button", {name: "Go back to the project's versions"}).or(panel(page).getByText(/^This project was changed by another program/)).first().waitFor();
        assert.equal(versionsOf(root), before);
    });
    await close(page);
}

async function savingManyFiles() {
    const files = Object.fromEntries(Array.from({length: 300}, (_, index) =>
        [`chapters/part ${index % 7}/page ${index}.${["adoc", "asc", "ad", "txt"][index % 4]}`, `= Page ${index}\n\nWords.\n`]));
    const root = await kept("Hundreds", {"index.asciidoc": "= Hundreds\n\nWords.\n", "one/readme.txt": "Plain.\n", "two/readme.txt": "Plain.\n", ...files});
    for (const [path, text] of Object.entries(files)) await write(root, path, text + "\nMore.\n");
    const page = await openKept(await serve(root, "index.asciidoc"), {viewport: {width: 900, height: 560}});
    await check("hundreds of files stay easy to handle", async () => {
        await saveVersion(page).click();
        await until("the list", async () => assert.equal((await listed(page)).length, 300));
        await expectNote(page, "Updated Page 0 and 299 other sections");
        assert.deepEqual((await listed(page)).slice(0, 4), ["+ Page 0 text", "+ Page 7 text", "+ Page 14 text", "+ Page 21 text"]);
        const inside = async locator => {
            const box = await locator.boundingBox();
            assert(box.y >= 0 && box.y + box.height <= 560 && box.x >= 0 && box.x + box.width <= 900, JSON.stringify(box));
        };
        for (const part of [noteField(page), confirm(page), cancel(page), dialog(page)]) await inside(part);
        const list = dialog(page).getByRole("list");
        assert(await list.evaluate(node => node.scrollHeight > node.clientHeight * 3 && node.clientHeight > 80));
        const last = dialog(page).getByRole("checkbox").last();
        await last.uncheck();
        await inside(last);
        await inside(confirm(page));
        const all = tick(page, "All files");
        await dialog(page).getByText("299 of 300 files chosen").waitFor();
        assert.equal(await all.evaluate(box => box.indeterminate), true);
        await all.click();
        await dialog(page).getByText("300 of 300 files chosen").waitFor();
        assert.deepEqual(await all.evaluate(box => [box.indeterminate, box.checked]), [false, true]);
        await all.click();
        await dialog(page).getByText("0 of 300 files chosen").waitFor();
        assert.equal(await all.evaluate(box => box.checked), false);
        await expectNote(page, "");
        await all.click();
        await noteField(page).fill("More everywhere");
        await confirm(page).click();
        await closed(page);
        assert.equal(git(root, ["show", "--name-only", "--format=", "HEAD"]).split("\n").length, 300);
    });
    await check("files with the same name are told apart", async () => {
        for (const path of ["one/readme.txt", "two/readme.txt", "index.asciidoc"]) await appendFile(join(root, path), "\nMore.\n");
        await saveVersion(page).click();
        await expectListed(page, ["+ Hundreds text", "+ readme.txtone/readme.txt text", "+ readme.txttwo/readme.txt text"]);
    });
    await close(page);
}

async function savingInSwedish() {
    const root = await kept("Gård", {
        "guide/start.asc": "= Gård\n\nOrd.\n\n== Nuts and bolts\n\nTvå.\n",
        "guide/bild.svg": picture("teal"),
        "a.csv": "1\n",
    });
    const page = await openKept(await serve(root, "guide/start.asc"), {language: "sv"});
    await check("the dialog is in Swedish", async () => {
        await type(page, "Två.", " Tre.");
        await type(page, "Ord.", " Mer.");
        await write(root, "guide/bild.svg", picture("navy"));
        await rm(join(root, "a.csv"));
        await write(root, "b.csv", "1\n");
        assert.equal(await saveVersion(page).innerText(), "Spara version…");
        await saveVersion(page).click();
        await expectListed(page, ["+ a.csv borttagen", "+ b.csv ny", "+ bild.svg utbytt bild", "+ Gård text"]);
        await expectNote(page, "Uppdaterade Gård och Nuts and bolts");
        await dialog(page).getByRole("heading", {name: "Spara version", exact: true}).waitFor();
        await dialog(page).getByText("Ingår i den här versionen").waitFor();
        await dialog(page).getByText("Vad har ändrats?").waitFor();
        await button(dialog(page), "Avbryt").waitFor();
        await button(dialog(page), "Spara version").click();
        await closed(page);
        assert.equal(git(root, ["log", "-1", "--format=%s"]), "Uppdaterade Gård och Nuts and bolts");
        await status(page).getByText("Versionen är sparad.").waitFor();
        await expectAvailable(page, false);
        assert.equal(await saveVersion(page).getAttribute("title"), "Ingenting har ändrats sedan den senaste versionen.");
    });
    await close(page);
}

// ---- the comparison ----

const comparison = page => shown(page).getByRole("region", {name: /^(Compare versions|Jämför versioner)$/});
const older = page => page.frameLocator(".asciidoc-editor:not([hidden]) .comparison .older iframe");
const newer = page => page.frameLocator(".asciidoc-editor:not([hidden]) .comparison .newer iframe");
const heads = page => comparison(page).locator(".comparison-side > button");
const place = page => comparison(page).locator(".comparison-place").filter({hasText: /\S/});
const unseen = page => comparison(page).locator(".comparison-unseen");
const expectUnseen = (page, text) => until("the line about changes that don't show", async () => assert.equal(await unseen(page).innerText(), text));
const changes = page => shown(page).locator(".versions-changes li > button");
const row = (page, note) => shown(page).locator(".timeline li > button", {hasText: note}).click();
const compareNow = page => button(panel(page), "Compare with now").click();
const expectPlace = (page, text) => until("the change", async () => assert.equal((await place(page).innerText()).split("\n")[0].trim(), text));
const expectSides = (page, expected) => until("the sides", async () => {
    assert.deepEqual(await heads(page).locator(".version-note").allTextContents(), expected);
    assert.equal(await heads(page).and(page.locator("[aria-pressed=true]")).count(), 1);
});
// A pointer that never rests, for all that waits for the writer.
async function whileMoving(page, body) {
    await page.evaluate(() => { window.moving = setInterval(() => window.dispatchEvent(new PointerEvent("pointermove")), 50); });
    await body();
    await page.evaluate(() => clearInterval(window.moving));
}
// What the writer reads, without what the comparison has added.
const words = frame => frame.locator("#content").evaluate(content => {
    const copy = content.cloneNode(true);
    for (const own of copy.querySelectorAll("[data-compare]:not([data-compare=word], [data-compare=around])")) own.remove();
    return copy.textContent.replace(/\s+/g, " ").trim();
});
const pageScroll = frame => frame.locator("body").evaluate(body => body.ownerDocument.defaultView.scrollY);
// How far down the window it stands.
const height = locator => locator.evaluate(node => node.getBoundingClientRect().top);
const scrollTo = (frame, y) => frame.locator("body").evaluate((body, y) => body.ownerDocument.defaultView.scrollTo(0, y), y);
const flow = label => `[graphviz]\n----\ndigraph {\n  n1 [label="${label}"];\n  n2 [label="Close"];\n  n1 -> n2;\n}\n----\n`;
const drawing = text => "data:image/svg+xml;base64," + Buffer.from(
    `<svg xmlns="http://www.w3.org/2000/svg" width="90" height="20"><title>${text.replace(/[<&]/g, "")}</title></svg>`).toString("base64");

// Two texts deep, with something of every kind that can change.
async function valves(name) {
    const root = await project(name, {
        "manual/valve.asc": "= Valve manual\n:imagesdir: art\n:stem:\n\nRead all of it first.\n\ninclude::parts/work.adoc[]\n\n== Storage\n\nKeep it dry.\n\n"
            + "ifdef::arctic[]\nWarm it up.\n\nendif::[]\n" + "Nothing new here.\n\n".repeat(30) + "== Spare parts\n\nimage::ring.svg[Ring]\n\nstem:[x^2]\n\n" + flow("Order"),
        "manual/parts/work.adoc": "== Work\n\n. Close the valve.\n. Wait a minute.\n\ninclude::../../common/flow.txt[]\n",
        "common/flow.txt": `Open the hatch slowly.\n\n${flow("Check")}`,
        "manual/art/ring.svg": picture("teal"),
    });
    git(root, ["init", "-q"]);
    git(root, ["config", "asciidoc-editor.branch", "main"]);
    record(root, "First draft", ago(9, 8, 0));
    await write(root, "common/flow.txt", `Open the hatch quickly.\n\n${flow("Repair")}`);
    record(root, "Faster work", ago(5, 9, 30));
    await write(root, "manual/parts/work.adoc", "== Work\n\n. Close the valve.\n. Put on gloves.\n. Wait a minute.\n\ninclude::../../common/flow.txt[]\n");
    await write(root, "manual/art/ring.svg", picture("navy"));
    const main = await readFile(join(root, "manual/valve.asc"), "utf8");
    await write(root, "manual/valve.asc", main.replace("x^2", "x^3"));
    record(root, "Gloves", ago(2, 14, 0));
    return root;
}

async function comparing() {
    const root = await valves("Valves");
    const document = "manual/valve.asc";
    const address = await serve(root, document);
    const drawn = [];
    // Stands in for the programs that draw equations and diagrams.
    const page = await openKept(address, {before: page => page.route("**/api/**", async route => {
        const request = route.request(), path = new URL(request.url()).pathname;
        if (path === "/api/project") {
            const reply = await route.fetch(), project = await reply.json();
            return route.fulfill({response: reply, json: {...project, pdfPreview: true, graphvizPreview: true, mathematicalPreview: true}});
        }
        if (/graphviz|diagram|math/.test(path)) {
            drawn.push(request.postData());
            return route.fulfill({json: {image: drawing(request.postData())}});
        }
        return route.continue();
    })});
    await showVersions(page);
    await expectNotes(page, ["No changes since the last version", "Gloves", "Faster work", "First draft"]);

    await check("compares the assembled document, and a change two files down is marked", async () => {
        assert.equal(await button(panel(page), "Compare with now").count(), 0, "now is no version");
        await row(page, "First draft");
        await compareNow(page);
        await expectPlace(page, "Change 1 of 5");
        await expectSides(page, ["First draft", "Now"]);
        assert.equal(await older(page).locator("del[data-compare=word]").first().textContent(), "Removed: slowly");
        assert.equal(await newer(page).locator("ins[data-compare=word]").first().textContent(), "Added: quickly");
        const [frame, next] = await comparison(page).locator("iframe").evaluateAll(frames => frames.map(frame => frame.title));
        assert.match(frame, /^First draft, .*\d/);
        assert.equal(next, "Now");
        assert.equal(await button(panel(page), "Compare with now").count(), 0, "it is what the writer sees");
        assert.equal(await shown(page).locator(".command-row").isVisible(), false);
        assert.equal(await shown(page).locator(".preview > iframe").isVisible(), false);
    });

    await check("the words are marked inside their paragraph, and nothing else on the page changes", async () => {
        const sentence = older(page).locator("p", {hasText: "Open the hatch"});
        assert.equal(await sentence.locator("del[data-compare=word]").count(), 1);
        const text = await words(older(page));
        for (const part of ["Open the hatch slowly.", "Close the valve.", "Keep it dry.", "Valve manual"]) assert(text.includes(part), part);
        assert(!text.includes("gloves") && !text.includes("quickly"), text);
    });

    await check("a step that was added stands beside a box that says so", async () => {
        const added = newer(page).locator("[data-compare-mark=added]", {hasText: "Put on gloves."});
        const box = older(page).locator("[data-compare=missing]", {hasText: "Not in this version"});
        await changes(page).filter({hasText: "Put on gloves."}).click();
        await expectPlace(page, "Change 1 of 5");
        assert(Math.abs(await height(added) - await height(box)) < 12, "at the same height");
    });

    await check("diagrams, equations and pictures are drawn on both sides, and a replaced one is marked", async () => {
        for (const frame of [older(page), newer(page)]) {
            await frame.locator("img[data-math-preview]").waitFor();
            await until("the pictures", async () => assert.deepEqual(await frame.locator("img").evaluateAll(all =>
                all.map(image => image.complete && image.naturalWidth > 0)), [true, true, true]));
        }
        for (const part of ["Order", "x^2", "x^3"]) assert(drawn.some(source => source.includes(part)), part);
        // The editor shows a diagram in an included file as its text, and so does this.
        assert.match(await older(page).locator(".listingblock").innerText(), /Check/);
        assert.match(await newer(page).locator(".listingblock").innerText(), /Repair/);
        await newer(page).getByText("Picture replaced", {exact: true}).waitFor();
        const [before, after] = await Promise.all([older(page), newer(page)].map(frame =>
            frame.locator("img[alt=Ring]").evaluate(image => image.src)));
        assert.notEqual(before, after);
        const kinds = await changes(page).locator(".change-label").allTextContents();
        assert.deepEqual(kinds, ["Added", "Changed", "Changed", "Picture replaced", "Changed"]);
    });

    await check("next and previous go through every change, on both pages", async () => {
        const next = button(comparison(page), "Next"), previous = button(comparison(page), "Previous");
        await changes(page).first().click();
        await expectPlace(page, "Change 1 of 5");
        assert.equal(await previous.getAttribute("aria-disabled"), "true");
        for (let at = 1; at <= 5; at += 1) {
            await expectPlace(page, `Change ${at} of 5`);
            assert.equal(await changes(page).and(page.locator("[aria-current=true]")).count(), 1);
            for (const frame of [older(page), newer(page)]) {
                const current = frame.locator("[data-compare-current]").first();
                const [top, window] = await current.evaluate(node => [node.getBoundingClientRect().top, node.ownerDocument.defaultView.innerHeight]);
                assert(top >= -1 && top < window, `change ${at} is in sight`);
            }
            if (at < 5) await next.click();
        }
        assert.equal(await next.getAttribute("aria-disabled"), "true");
        await next.focus();
        await page.keyboard.press("Enter");
        await expectPlace(page, "Change 5 of 5");
        await previous.click();
        await expectPlace(page, "Change 4 of 5");
    });

    await check("the two pages scroll together", async () => {
        await scrollTo(older(page), 0);
        await until("the top", async () => assert.equal(await pageScroll(newer(page)), 0));
        const same = async () => {
            const tops = await Promise.all([older(page), newer(page)].map(frame => height(frame.getByRole("heading", {name: "Storage"}))));
            assert(Math.abs(tops[0] - tops[1]) < 40, tops.join());
        };
        await older(page).getByRole("heading", {name: "Storage"}).evaluate(node =>
            node.ownerDocument.defaultView.scrollBy(0, node.getBoundingClientRect().top - 200));
        await until("the new page", same);
        await scrollTo(newer(page), 1e6);
        const end = frame => frame.locator("html").evaluate(root => root.scrollHeight - root.clientHeight - root.ownerDocument.defaultView.scrollY);
        await until("the end", async () => assert(await end(older(page)) < 2));
        const still = await Promise.all([pageScroll(older(page)), pageScroll(newer(page))]);
        await page.waitForTimeout(300);
        assert.deepEqual(await Promise.all([pageScroll(older(page)), pageScroll(newer(page))]), still, "they don't push each other");
    });

    await check("only the changed sections can be shown", async () => {
        const only = button(comparison(page), "Only changed sections");
        const quiet = older(page).getByText("Keep it dry.", {exact: true});
        assert.equal(await quiet.isVisible(), true);
        await only.click();
        assert.equal(await only.getAttribute("aria-pressed"), "true");
        await until("the short page", async () => assert.equal(await quiet.isVisible(), false));
        await older(page).getByText("1 section without changes: Storage").waitFor();
        await expectPlace(page, "Change 4 of 5");
        await only.click();
        await until("the whole page", async () => assert.equal(await quiet.isVisible(), true));
    });

    await check("another version can take either side, and the older one stands to the left", async () => {
        await row(page, "Faster work");
        await expectSides(page, ["Faster work", "Now"]);
        await expectPlace(page, "Change 1 of 3");
        await heads(page).nth(1).click();
        assert.equal(await rows(page).first().getAttribute("aria-current"), "true");
        await row(page, "First draft");
        await expectSides(page, ["First draft", "Faster work"]);
        await expectPlace(page, "Change 1 of 2");
        assert.equal(await heads(page).nth(0).getAttribute("aria-pressed"), "true", "the one that was just chosen");
        await compareNow(page);
        await expectSides(page, ["First draft", "Now"]);
        await expectPlace(page, "Change 1 of 5");
    });

    await check("versions that look the same say so", async () => {
        await whileMoving(page, async () => {
            await row(page, "Gloves");
            await expectSides(page, ["Gloves", "Now"]);
            await expectPlace(page, "These versions look the same.");
        });
        assert.equal(await unseen(page).innerText(), "");
        assert.equal(await changes(page).count(), 0);
        assert.equal(await button(comparison(page), "Next").count(), 0);
    });

    await check("only the last version that the writer picked is drawn", async () => {
        let release;
        const late = new Promise(done => { release = done; });
        await page.route("**/api/versions/file*", async route => { await late; return route.continue(); });
        await row(page, "First draft");
        await comparison(page).getByText("Preparing the comparison…").waitFor();
        await row(page, "Faster work");
        await expectSides(page, ["Faster work", "Now"]);
        release();
        await page.unroute("**/api/versions/file*");
        await expectPlace(page, "Change 1 of 3");
        await quiet(page);
        await expectPlace(page, "Change 1 of 3");
        assert.match(await words(older(page)), /quickly/);
    });

    await check("each mark has words or a shape of its own, in light and in dark", async () => {
        await row(page, "First draft");
        await expectPlace(page, "Change 1 of 5");
        for (const colorScheme of ["light", "dark"]) {
            await page.emulateMedia({colorScheme});
            const looks = frame => frame.locator("[data-compare-mark]").evaluateAll(marks => marks.map(mark => {
                const style = (node, pseudo) => getComputedStyle(node, pseudo);
                const bar = style(mark.querySelector("[data-compare=bar]"));
                return [mark.dataset.compareMark, bar.borderInlineStartStyle, parseFloat(bar.borderInlineStartWidth) > 2,
                    Boolean(mark.querySelector("[data-compare=tag]")?.textContent),
                    ...[...mark.querySelectorAll("[data-compare=word]")].map(word => style(word).textDecorationLine)];
            }));
            assert.deepEqual((await looks(newer(page))).slice(0, 2),
                [["added", "solid", true, true], ["changed", "solid", true, false, "underline"]]);
            assert.deepEqual((await looks(older(page))).slice(0, 1), [["changed", "solid", true, false, "line-through"]]);
            for (const frame of [older(page), newer(page)]) for (const [, , wide, tag, ...lines] of await looks(frame))
                assert(wide && (tag || lines.length), "a mark without words or a line");
        }
        await page.emulateMedia({colorScheme: "light"});
    });

    await check("neither page can be edited, and its links lead nowhere", async () => {
        for (const frame of [older(page), newer(page)]) {
            assert.equal(await frame.locator("[contenteditable]").count(), 0);
            await frame.getByText("Close the valve.").click();
            await page.keyboard.type("oops");
            assert(!(await words(frame)).includes("oops"));
        }
        await button(comparison(page), "Close").click();
        await until("the page", async () => assert.equal(await shown(page).locator(".preview > iframe").isVisible(), true));
        assert.equal(await canvas(page).getByText("oops").count(), 0);
    });
    await close(page);
}

async function comparingUnsavedText() {
    const root = await valves("Unsaved valves");
    const page = await openKept(await serve(root, "manual/valve.asc"));
    const place = () => canvas(page).locator("body").evaluate(body => {
        const page = body.ownerDocument, chosen = page.getSelection();
        return [page.defaultView.scrollY, chosen.anchorNode?.textContent, chosen.anchorOffset, page.hasFocus()];
    });
    await showVersions(page);
    await expectNotes(page, ["No changes since the last version", "Gloves", "Faster work", "First draft"]);

    await check("now has the text that isn't saved, and closing leads back to the same place", async () => {
        await type(page, "Keep it dry.", " And cool.");
        // End, which `type` presses, can scroll the whole page for a while.
        await until("a page that stands still", async () => {
            const [at] = await place();
            await page.waitForTimeout(200);
            assert.equal((await place())[0], at);
        });
        await canvas(page).getByText("Keep it dry. And cool.", {exact: true}).evaluate(node =>
            node.ownerDocument.defaultView.scrollBy(0, node.getBoundingClientRect().top - 90));
        const before = await place();
        assert(before[0] > 50 && before[3], before.join());
        await row(page, "Gloves");
        await compareNow(page);
        await expectPlace(page, "Change 1 of 1");
        assert.equal(await newer(page).locator("ins[data-compare=word]").textContent(), "Added: And cool.");
        await comparison(page).getByText("With text that isn't saved yet").waitFor();
        await page.keyboard.press("Escape");
        await until("the place", async () => assert.deepEqual(await place(), before));
        assert.equal(await comparison(page).count(), 0);
        await page.keyboard.insertText(" Always.");
        await canvas(page).getByText("Keep it dry. And cool. Always.", {exact: true}).waitFor();
        assert.equal((await readFile(join(root, "manual/valve.asc"), "utf8")).includes("cool"), false, "nothing is saved");
        await shown(page).getByTitle(/^Undo/).click();
        await canvas(page).getByText("Keep it dry. And cool.", {exact: true}).waitFor();
    });

    await check("the shortcut for saving works on a compared page too", async () => {
        await row(page, "Gloves");
        await compareNow(page);
        await expectPlace(page, "Change 1 of 1");
        await older(page).getByText("Close the valve.").click();
        await page.keyboard.press("ControlOrMeta+s");
        await until("the file", async () => assert.match(await readFile(join(root, "manual/valve.asc"), "utf8"), /And cool\./));
        await until("the header", async () => assert.equal(await comparison(page).getByText("With text that isn't saved yet").count(), 0));
        await expectPlace(page, "Change 1 of 1");
        await button(comparison(page), "Close").click();
    });

    await check("Escape on a compared page closes the comparison too", async () => {
        await row(page, "Gloves");
        await compareNow(page);
        await expectPlace(page, "Change 1 of 1");
        await newer(page).getByText("Close the valve.").click();
        await page.keyboard.press("Escape");
        await until("the end", async () => assert.equal(await comparison(page).count(), 0));
    });

    await check("now is drawn again when a file in the folder changes, and the reader keeps the place", async () => {
        await row(page, "First draft");
        await compareNow(page);
        await expectPlace(page, "Change 1 of 6");
        await changes(page).nth(2).click();
        await expectPlace(page, "Change 3 of 6");
        await write(root, "manual/art/ring.svg", picture("teal"));
        await leave(page);
        await comeBack(page);
        await expectPlace(page, "Change 3 of 5");
        await write(root, "manual/art/ring.svg", picture("navy"));
        await leave(page);
        await comeBack(page);
        await expectPlace(page, "Change 3 of 6");
    });

    await check("the preview variant counts for both sides", async () => {
        const warm = [older(page), newer(page)].map(frame => frame.getByText("Warm it up.", {exact: true}));
        assert.deepEqual(await Promise.all(warm.map(text => text.count())), [0, 0]);
        await button(comparison(page), "Close").click();
        await shown(page).locator(".command-menu summary", {hasText: "Review"}).click();
        await button(shown(page), "Preview variant…").click();
        const form = shown(page).getByRole("form", {name: "Preview variant", exact: true});
        await form.getByLabel("arctic preview setting").selectOption("set");
        await button(form, "Apply preview settings").click();
        await canvas(page).getByText("Warm it up.", {exact: true}).waitFor();
        await compareNow(page);
        await expectPlace(page, "Change 1 of 6");
        for (const text of warm) assert.equal(await text.count(), 1);
    });

    await check("the comparison says when the open text can be older than the files", async () => {
        const note = comparison(page).getByText("The project's files may have changed. Open the project again to see what they have now.");
        assert.equal(await note.count(), 0);
        for (const [branch, more] of [["elsewhere", ["-c"]], ["main", []]]) {
            git(root, ["switch", "-q", ...more, branch]);
            const asked = page.waitForResponse(reply => reply.url().endsWith("/api/versions"));
            await leave(page);
            await comeBack(page);
            await asked;
        }
        await note.waitFor();
    });

    await check("the other side of the panel closes the comparison", async () => {
        await showVersions(page, "Edit");
        await until("the end", async () => assert.equal(await comparison(page).count(), 0));
        assert.equal(await shown(page).locator(".command-row").isVisible(), true);
    });
    await close(page);
}

// A document that came later, one that lost a file, and a page that tries things.
async function comparingOddPages() {
    const away = "++++\n<META http-equiv=\"refresh\" content=\"0;url=/?gone\"><p>Raw words</p>\n++++\n";
    const root = await project("Odd pages", {"a.txt": `= A\n\nOld.\n\n${away}`,
        "note.ad": "= Note\n\nOne.\n\ninclude::gone/lost.adoc[]\n\n....\nUnresolved directive in x - include::never.adoc[]\n....\n"});
    git(root, ["init", "-q"]);
    git(root, ["config", "asciidoc-editor.branch", "main"]);
    record(root, "Only the first pages", ago(6, 8, 0));
    const trap = "++++\n<img src=x onerror=\"parent.document.title='ran'\"><script>parent.document.title='ran'</script><p contenteditable>Trap</p><a href=\"https://example.org/\">Away</a>\n++++\n\n" + away;
    await write(root, "sub/late.adoc", `= Late page\n\nWords.\n\nimage::none.png[A missing map]\n\n${trap}\nSee <<end>>.\n\n[#end]\nThe end.\n`);
    record(root, "The other page", ago(4, 8, 0));
    await write(root, "sub/late.adoc", "= Late page\n\nWords now.\n");
    record(root, "Shorter", ago(3, 8, 0));
    const address = await serve(root, "sub/late.adoc");
    const page = await openKept(address);
    await showVersions(page);

    await check("a version without the document says so", async () => {
        await panel(page).getByLabel("Show the whole project").check();
        await row(page, "Only the first pages");
        await compareNow(page);
        await comparison(page).getByText("This document wasn't there yet.").waitFor();
        await newer(page).getByText("Words now.").waitFor();
        assert.equal(await newer(page).locator("[data-compare]").count(), 0, "nothing to compare with");
    });

    await check("nothing in an old version runs or leads away", async () => {
        await row(page, "The other page");
        await until("the changes", async () => assert.match(await place(page).innerText(), /^Change 1 of \d+/));
        await older(page).getByText("This picture isn't on this computer").first().waitFor();
        assert.equal(await older(page).locator("img[alt='A missing map']").count(), 1);
        await older(page).getByText("Trap").click();
        await page.keyboard.type("oops");
        assert(!(await words(older(page))).includes("oops"), "raw text can't be edited either");
        for (const link of ["Away", "[end]"]) await older(page).locator("a", {hasText: link}).click();
        await page.waitForTimeout(500);
        assert.equal(page.context().pages().length, 1);
        assert.deepEqual(await comparison(page).locator("iframe").evaluateAll(frames => frames.map(frame => frame.contentWindow.location.href)),
            ["about:srcdoc", "about:srcdoc"]);
        assert.notEqual(await page.title(), "ran");
        await older(page).getByText("The end.").waitFor();
    });
    await close(page);

    const raw = await open(await serve(root, "a.txt"));
    await check("raw HTML can't put another page in the place of the document", async () => {
        await raw.waitForTimeout(500);
        assert.equal(await shown(raw).locator(".preview > iframe").evaluate(frame => frame.contentWindow.location.href), "about:srcdoc");
        await canvas(raw).getByText("Raw words").waitFor();
        await type(raw, "Old.", " And new.");
        await button(shown(raw), "Save to project").click();
        await until("the file", async () => assert.equal(await readFile(join(root, "a.txt"), "utf8"), `= A\n\nOld. And new.\n\n${away}`));
    });
    await close(raw);

    const other = await openKept(await serve(root, "note.ad"));
    await check("a file that can't be shown is named", async () => {
        await type(other, "One.", " Two.");
        await showVersions(other);
        await row(other, "Only the first pages");
        await compareNow(other);
        await expectPlace(other, "Change 1 of 1");
        assert.equal(await comparison(other).getByText("Some included files can't be shown: gone/lost.adoc", {exact: true}).count(), 2);
    });

    await check("a file that was missing shows once it is there", async () => {
        await write(root, "gone/lost.adoc", "Found again.\n");
        await leave(other);
        await comeBack(other);
        await newer(other).getByText("Found again.").waitFor();
        await expectPlace(other, "Change 1 of 3");
        assert.equal(await comparison(other).getByText(/^Some included files/).count(), 1);
    });
    await close(other);
}

// Changes that need more room than a window, or stand far into their block.
async function comparingLongBlocks() {
    const many = (count, text) => Array.from({length: count}, (_, at) => text(at));
    const code = last => "[source,js]\n----\n" + many(120, at => at === 110 ? `const last = ${last};` : `line${at}();`).join("\n") + "\n----\n";
    const wide = last => "|===\n" + many(3, row => many(24, at => `|columnnumber${row}x${at}${row === 1 && at === 23 ? last : ""}`).join(" ")).join("\n\n") + "\n|===\n";
    // The new text has words more near its start as well.
    const text = last => many(1500, at => at === 1400 ? last : "word" + at % 13).join(" ") + ".\n";
    const line = last => `[source%nowrap,js]\n----\nstart(${many(60, at => "part" + at).join(", ")}, ${last});\n----\n`;
    const tall = colour => picture(colour).replace(/height="30"/g, 'height="1500"');
    const long = (last, end) => `= Long blocks\n\nimage::../shapes/tall.svg[Tall]\n\n== Code\n\n${code(last)}\n== Line\n\n${line(last)}\n== Table\n\n${wide(last)}\n== Text\n\n${text(last)}\n== Quiet\n\nNothing.\n\n${end}`;
    const root = await kept("Long blocks", {"texts/long.asciidoc": long("first", "== End\n\nThe end.\n"), "shapes/tall.svg": tall("teal")});
    await write(root, "texts/long.asciidoc", long("second", "== End\n\nThe very end.\n"));
    let slow = null;
    const page = await openKept(await serve(root, "texts/long.asciidoc"), {before: page => page.route("**/tall.svg*", async route => {
        await slow;
        return route.continue();
    })});
    await showVersions(page);
    const sideways = frame => frame.locator("body").evaluate(body => body.ownerDocument.defaultView.scrollX);
    const seen = frame => frame.locator("[data-compare-current]").first().evaluate(place => {
        const {innerWidth, innerHeight} = place.ownerDocument.defaultView;
        const words = [...place.querySelectorAll("[data-compare=word]")];
        // A page that only lacks a word has none to show.
        return (words.length ? words : [place]).some(word => {
            const {left, right, top, bottom} = word.getBoundingClientRect();
            const code = word.closest("pre")?.getBoundingClientRect();
            return left >= 0 && right <= innerWidth && top >= 0 && bottom <= innerHeight && (!code || right <= code.right + 1);
        });
    });
    const all = async () => {
        for (let at = 1; at <= 5; at += 1) {
            await expectPlace(page, `Change ${at} of 5`);
            for (const [name, frame] of [["older", older(page)], ["newer", newer(page)]])
                await until(`the changed words of change ${at} on the ${name} page`, async () => assert.equal(await seen(frame), true));
            // One table can be a little wider than the other.
            assert(Math.abs(await sideways(older(page)) - await sideways(newer(page))) < 40, "as far to the side");
            if (at < 5) await button(comparison(page), "Next").click();
        }
    };

    await check("next goes to the changed words, far into a block and far to the side", async () => {
        await row(page, "Start");
        await compareNow(page);
        await expectPlace(page, "Change 1 of 5");
        await all();
        await changes(page).first().click();
        await button(comparison(page), "Only changed sections").click();
        await all();
        await button(comparison(page), "Only changed sections").click();
    });

    await check("the two pages scroll sideways together", async () => {
        await newer(page).locator("body").evaluate(body => body.ownerDocument.defaultView.scrollTo(300, 0));
        await until("the older page", async () => assert.equal(await sideways(older(page)), 300));
        await older(page).locator("body").evaluate(body => body.ownerDocument.defaultView.scrollTo(40, 0));
        await until("the newer page", async () => assert.equal(await sideways(newer(page)), 40));
    });

    await check("a change stays in sight when a picture above it comes in late", async () => {
        await button(comparison(page), "Close").click();
        let release;
        slow = new Promise(done => { release = done; });
        await compareNow(page);
        await expectPlace(page, "Change 1 of 5");
        await changes(page).nth(4).click();
        await expectPlace(page, "Change 5 of 5");
        await page.waitForTimeout(200);
        const end = frame => frame.locator("[data-compare-current]").first();
        const before = await height(end(older(page)));
        release();
        for (const frame of [older(page), newer(page)]) {
            await until("the picture", async () => assert.equal(await frame.locator("img").evaluate(image => image.naturalHeight), 1500));
            await until("the change", async () => assert(Math.abs(await height(end(frame)) - before) < 60, `${await height(end(frame))}, not ${before}`));
        }
    });

    await check("closing leads back to the same place when the keyboard was elsewhere", async () => {
        await button(comparison(page), "Close").click();
        await until("the page", async () => assert.equal(await comparison(page).count(), 0));
        await page.waitForTimeout(100);
        // Chrome finds the place by itself with this. Safari doesn't have it.
        await canvas(page).locator("html").evaluate(root => { root.style.overflowAnchor = "none"; });
        await scrollTo(canvas(page), 1e6);
        await rows(page).nth(1).focus();
        const before = await pageScroll(canvas(page));
        assert(before > 500, `${before}`);
        await compareNow(page);
        await expectPlace(page, "Change 1 of 5");
        await button(comparison(page), "Close").click();
        await until("the place", async () => assert.equal(await pageScroll(canvas(page)), before));
        assert.equal(await rows(page).nth(1).evaluate(row => row === document.activeElement), true);
    });
    await close(page);
}

// Text that is new or gone, a few blocks at a time.
async function comparingRuns() {
    const book = (more, notes) => `= Runs\n\nAbove.\n\n${more}== Notes\n\n${notes}\n\nBelow.\n\n|===\n|a |b\n|c |d\n`;
    const root = await kept("Runs", {"runs.ad": book("", "Gone one.\n\nGone two.\n\nKept.") + "|===\n"});
    const added = "== New part\n\nFirst.\n\n* One\n* Two\n\n=== Inside\n\nSecond.\n\n== Another part\n\nThird.\n\n";
    await write(root, "runs.ad", book(added, "New here.\n\nKept.\n\nMore.") + "|e |f\n|g |h\n|===\n");
    const page = await openKept(await serve(root, "runs.ad"));
    await showVersions(page);
    await row(page, "Start");
    await compareNow(page);

    await check("blocks that are new together are one change, and a new section has all that is in it", async () => {
        await expectPlace(page, "Change 1 of 6");
        assert.deepEqual((await changes(page).allTextContents()).map(text => text.replace(/\s+/g, " ").trim()), [
            "Added New part, and 5 more", "Added Another part, and 1 more", "Removed Gone one, and 1 more",
            "Added New here.", "Added More.", "Added e f, and 1 more",
        ]);
        assert.match(await place(page).innerText(), /New part, and 5 more/);
        assert.equal(await newer(page).locator("[data-compare=tag]", {hasText: "Added"}).count(), 12, "each block keeps its mark");
        assert.equal(await older(page).locator("[data-compare=missing]").count() > 6, true, "and its box");
    });

    await check("one line goes around all of a change", async () => {
        const around = frame => frame.locator("[data-compare=outline]").evaluate(outline => {
            const box = node => node.getBoundingClientRect(), line = box(outline);
            const blocks = [...outline.ownerDocument.querySelectorAll("[data-compare-current]")];
            const holds = blocks.every(node => box(node).top >= line.top - 1 && box(node).bottom <= line.bottom + 1
                && box(node).left >= line.left - 1 && box(node).right <= line.right + 1);
            const own = blocks.some(node => getComputedStyle(node).outlineStyle !== "none");
            return [blocks.length, holds, own, line.height > 0 && getComputedStyle(outline).outlineStyle];
        });
        for (const width of [1400, 1000]) {
            await page.setViewportSize({width, height: 900});
            await until("the line", async () => assert.deepEqual(await around(newer(page)), [6, true, false, "solid"]));
            await until("the line", async () => assert.deepEqual((await around(older(page))).slice(1), [true, false, "solid"]));
        }
        await changes(page).nth(3).click();
        await expectPlace(page, "Change 4 of 6");
        assert.deepEqual(await around(newer(page)), [1, false, true, false], "one block has a line of its own");
    });

    await check("the chosen change and a pressed button show in the system's own colours", async () => {
        await button(comparison(page), "Only changed sections").click();
        await page.emulateMedia({forcedColors: "active"});
        const back = locator => locator.evaluate(node => getComputedStyle(node).backgroundColor);
        assert.notEqual(await back(changes(page).nth(3)), await back(changes(page).nth(2)));
        assert.notEqual(await back(button(comparison(page), "Only changed sections")), await back(button(comparison(page), "Close")));
        assert.notEqual(await back(heads(page).nth(0)), await back(heads(page).nth(1)));
        await page.emulateMedia({forcedColors: "none"});
    });

    await check("every button can be reached in a narrow window, and a low one has room for the pages", async () => {
        const current = page;
        for (const [width, height] of [[500, 700], [420, 700], [720, 450]]) {
            await page.setViewportSize({width, height});
            await until(`${width} x ${height}`, async () => {
                const [outer, buttons, page] = await comparison(current).evaluate(region => {
                    const box = node => { const {left, right, height} = node.getBoundingClientRect(); return {left, right, height}; };
                    return [box(region), [...region.querySelectorAll("button")].map(box), box(region.querySelector(".comparison-page"))];
                });
                for (const {left, right} of buttons) assert(left >= outer.left && right <= outer.right + 1, `${left}-${right} in ${outer.right}`);
                assert(page.height >= 150, `a page of ${page.height}`);
            });
            // All of it, or nothing to see: a part of it tells nothing.
            const heading = comparison(page).getByRole("heading", {name: "Compare versions"});
            const [part, focused] = await heading.evaluate(node => {
                node.focus();
                return [node.clientWidth > 1 && node.scrollWidth > node.clientWidth, document.activeElement === node];
            });
            assert.deepEqual([width, part, focused], [width, false, true]);
        }
        await page.setViewportSize({width: 1400, height: 900});
    });
    await close(page);
}

// Blocks that are new or gone have no marked words.
async function comparingFarCells() {
    const table = last => "[cols=\"24*a\"]\n|===\n" + Array.from({length: 24}, (_, at) => `|columnnumber${at}\n`).join("") + `${last}|===\n`;
    const root = await kept("Far cells", {"wide.ad": `= Far cells\n\n${table("")}\nBelow.\n`});
    await write(root, "wide.ad", `= Far cells\n\n${table("\nAdded here.\n")}\nBelow.\n\nThe end.\n`);
    const page = await openKept(await serve(root, "wide.ad"));
    await showVersions(page);
    await check("next goes to a block far to the side that has no marked words", async () => {
        await row(page, "Start");
        await compareNow(page);
        await expectPlace(page, "Change 1 of 2");
        const sides = frame => frame.locator("[data-compare-current]").first().evaluate(block => {
            const {left, right} = block.getBoundingClientRect();
            return left >= 0 && right <= block.ownerDocument.defaultView.innerWidth;
        });
        const next = button(comparison(page), "Next");
        for (const frame of [older(page), newer(page)]) await until("the block", async () => assert.equal(await sides(frame), true));
        await next.click();
        await expectPlace(page, "Change 2 of 2");
        for (const frame of [older(page), newer(page)])
            await until("the start of the page", async () => assert.equal(await frame.locator("body").evaluate(body => body.ownerDocument.defaultView.scrollX), 0));
    });
    await close(page);
}

// Changes that no mark can show.
async function comparingUnseen() {
    const book = ({note = "a", more = "", word = "slowly", end = ""}) =>
        `= Tides\n${more}\n// ${note}\n\nTurn it ${word}.\n\ninclude::../shared/gauge.ad[]\n\n${"Quiet words.\n\n".repeat(20)}${end}`;
    const gauge = note => `// ${note}\n\n== Gauge\n\nRead it twice.\n`;
    const root = await kept("Tides", {"book/tides.asciidoc": book({}), "shared/gauge.ad": gauge("a")});
    const file = "book/tides.asciidoc";
    // Every step has one kind of change from the one before.
    await write(root, file, book({note: "b", word: "quickly"}));
    await write(root, "shared/gauge.ad", gauge("b"));
    record(root, "Comments and a word", ago(2, 9, 0));
    await write(root, file, book({note: "c", word: "quickly"}));
    record(root, "Only a comment", ago(2, 10, 0));
    await write(root, file, book({note: "c", word: "quickly", more: ":toc:\n"}));
    record(root, "The contents", ago(2, 11, 0));
    await write(root, file, book({note: "d", word: "quickly", more: ":toc:\n", end: "include::lost.ad[]\n"}));
    record(root, "A file that is not there", ago(2, 12, 0));
    await write(root, file, book({note: "e", word: "quickly", more: ":toc:\n", end: "include::lost.ad[]\n"}));
    const page = await openKept(await serve(root, file), {viewport: {width: 1000, height: 700}});
    await showVersions(page);
    const pair = async (older, newer) => {
        await heads(page).nth(1).click();
        await row(page, newer);
        await heads(page).nth(0).click();
        await row(page, older);
        await expectSides(page, [older, newer]);
    };

    await check("a changed comment is counted, not marked", async () => {
        // All that a screen reader hears, and each place where the pages stand.
        await page.evaluate(() => {
            const seen = window.seen = {lines: [], places: new Set(), focus: new Set()};
            const look = () => {
                const line = document.querySelector(".comparison-unseen"), page = document.querySelector(".comparison-page:not(.waiting)");
                const name = document.querySelector(".comparison-side.newer .version-note")?.textContent;
                if (line && !seen.watching) {
                    seen.watching = new MutationObserver(() => seen.lines.push(line.textContent));
                    seen.watching.observe(line, {childList: true, characterData: true, subtree: true});
                }
                if (page && name === "Comments and a word") {
                    const {top, bottom, left, right} = page.getBoundingClientRect();
                    seen.places.add([top, bottom, left, right].join());
                    seen.focus.add(document.activeElement.textContent);
                }
                if (!seen.done) requestAnimationFrame(look);
            };
            look();
        });
        await row(page, "Start");
        await compareNow(page);
        await expectPlace(page, "Change 1 of 2");
        await heads(page).nth(1).click();
        await row(page, "Comments and a word");
        await expectSides(page, ["Start", "Comments and a word"]);
        await expectPlace(page, "Change 1 of 1");
        await expectUnseen(page, "2 changes don't show on this page");
        assert.equal(await changes(page).count(), 1);
        assert.equal(await newer(page).locator("[data-compare-mark]").count(), 1);
        assert.match(await unseen(page).locator("[title]").getAttribute("title"), /^For example comments/);
    });

    await check("the line about them moves nothing and is said once", async () => {
        const seen = () => page.evaluate(() => { const {lines, places, focus} = window.seen; return {lines, places: [...places], focus: [...focus]}; });
        const before = await seen();
        assert.equal(before.places.length, 1, before.places.join(" / "));
        assert.deepEqual(before.lines.filter(line => line.startsWith("2 ")), ["2 changes don't show on this page"]);
        await changes(page).first().click();
        await button(comparison(page), "Only changed sections").click();
        await button(comparison(page), "Only changed sections").click();
        await page.waitForTimeout(200);
        assert.deepEqual((await seen()).lines, before.lines);
        assert(!before.focus.some(text => text.includes("show on this page")));
        await page.evaluate(() => { window.seen.done = true; window.seen.watching.disconnect(); });
    });

    await check("pages with only such changes look the same, and the line is still there", async () => {
        await pair("Comments and a word", "Only a comment");
        await expectPlace(page, "These versions look the same.");
        await expectUnseen(page, "1 change doesn't show on this page");
    });

    await check("a change that has no mark and can show is told", async () => {
        await pair("Only a comment", "The contents");
        await expectPlace(page, "The text has changes that can't be shown here.");
        await expectUnseen(page, "");
    });

    await check("nothing is counted while a file is missing, and the text isn't called the same", async () => {
        await whileMoving(page, async () => {
            await pair("A file that is not there", "Now");
            await expectPlace(page, "The text has changes that can't be shown here.");
        });
        await expectUnseen(page, "");
    });
    await close(page);
}

// Finding them takes a drawing of the page for each, which nobody waits for.
async function comparingManyUnseen() {
    const text = note => "= Long\n\n" + Array.from({length: 70}, (_, at) => `// ${note} ${at}\n\nWords ${at}.\n\n`).join("");
    const root = await kept("Many comments", {"long.asc": text("a")});
    await write(root, "long.asc", text("b"));
    record(root, "Other comments", ago(2, 9, 0));
    await write(root, "long.asc", text("b") + "The end.\n");
    const page = await openKept(await serve(root, "long.asc"));
    await showVersions(page);

    await check("the count waits for the writer, stops after enough changes and says so", async () => {
        await row(page, "Start");
        await whileMoving(page, async () => {
            await compareNow(page);
            await expectPlace(page, "Change 1 of 1");
            await page.waitForTimeout(3500);
            await expectUnseen(page, "");
        });
        await expectUnseen(page, "At least 50 changes don't show on this page");
    });

    await check("a count that stopped says nothing about the rest", async () => {
        await heads(page).nth(1).click();
        await row(page, "Other comments");
        await expectSides(page, ["Start", "Other comments"]);
        await expectUnseen(page, "At least 50 changes don't show on this page");
        assert.equal(await comparison(page).locator(".comparison-place").innerText(), "");
        await compareNow(page);
        await expectSides(page, ["Other comments", "Now"]);
        await row(page, "Start");
    });

    await check("a count that nobody waits for is given up", async () => {
        await row(page, "Other comments");
        await expectSides(page, ["Other comments", "Now"]);
        await expectPlace(page, "Change 1 of 1");
        await row(page, "Start");
        await expectPlace(page, "Change 1 of 1");
        await row(page, "Other comments");
        await expectSides(page, ["Other comments", "Now"]);
        await expectPlace(page, "Change 1 of 1");
        await page.waitForTimeout(1500);
        await expectUnseen(page, "");
        await row(page, "Start");
        await expectPlace(page, "Change 1 of 1");
        await button(comparison(page), "Close").click();
        await page.waitForTimeout(500);
        assert.equal(await comparison(page).count(), 0);
    });
    await close(page);
}

async function comparingInSwedish() {
    const root = await valves("Ventiler");
    const page = await openKept(await serve(root, "manual/valve.asc"), {language: "sv", viewport: {width: 1000, height: 700}});
    await check("the comparison is in Swedish and fits a small window", async () => {
        await showVersions(page, "Versioner");
        await row(page, "First draft");
        await button(panel(page, "Versioner"), "Jämför med nu").click();
        await expectPlace(page, "Ändring 1 av 5");
        await expectSides(page, ["First draft", "Nu"]);
        await older(page).getByText("Finns inte i den här versionen").first().waitFor();
        assert.equal(await newer(page).getByText("Utbytt bild").count(), 1);
        await button(comparison(page), "Bara ändrade avsnitt").click();
        await older(page).getByText("1 avsnitt utan ändringar: Storage").waitFor();
        const fits = async () => {
            const [left, right] = await comparison(page).locator("iframe").evaluateAll(all => all.map(frame => frame.getBoundingClientRect().toJSON()));
            assert(left.top === right.top && left.right <= right.left && right.right <= 1000 && left.width > 250, JSON.stringify([left, right]));
            return left.width;
        };
        const before = await fits();
        await button(comparison(page), "Visa eller dölj sidopanelen").click();
        await until("more room", async () => assert(await fits() > before + 50));
        await button(comparison(page), "Stäng").click();
        await until("the end", async () => assert.equal(await comparison(page).count(), 0));
    });
    await close(page);
}

// ---- restoring ----

const restoreIn = (page, parent = panel(page)) => parent.locator(".restore-version");
const restoreNow = page => button(dialog(page), "Restore");
// The rows of the dialog: the tick, the name, who else uses it, and a remark.
const offered = page => dialog(page).getByRole("listitem").evaluateAll(rows => rows.map(row => {
    const part = name => row.querySelector(name)?.textContent ?? "";
    return [(row.querySelector("input").checked ? "+ " : "- ") + row.querySelector(".version-dialog-name").firstChild.textContent,
        part(".version-dialog-uses"), part(".version-dialog-what")].filter(Boolean).join(" | ");
}));
const expectOffered = (page, expected) => until("the files", async () => assert.deepEqual(await offered(page), expected));
const reasons = async page => (await dialog(page).getByRole("alert").innerText()).replace(/\s+/g, " ");
const subjects = root => git(root, ["log", "--format=%s"]).split("\n");
const changedIn = (root, id) => git(root, ["-c", "core.quotePath=false", "show", "--name-only", "--format=", id]).split("\n").filter(Boolean).sort();
const isClean = root => assert.equal(git(root, ["status", "--porcelain"]), "");
const restored = "The files are restored.";
const teal = "0,128,128", navy = "0,0,128";
// The colour of a picture as the page shows it.
const colour = (page, alt) => canvas(page).locator(`img[alt="${alt}"]`).evaluate(async image => {
    await image.decode();
    const drawn = image.ownerDocument.createElement("canvas").getContext("2d");
    drawn.drawImage(image, 0, 0, 10, 10);
    return [...drawn.getImageData(4, 4, 1, 1).data].slice(0, 3).join();
});
const expectColour = (page, alt, expected) => until("the picture", async () => assert.equal(await colour(page, alt), expected));
// Later rows can have the same note within theirs.
const oldest = (page, note) => shown(page).locator(".timeline li > button").filter({has: page.getByText(note, {exact: true})}).last();
async function askToRestore(page, note) {
    await oldest(page, note).click();
    await restoreIn(page, shown(page).locator(".version-details")).click();
    await dialog(page).waitFor();
}
// Text that reaches the page while a dialog keeps the writer from it, such as
// a picture that took long to save.
const slipIn = (paragraph, text) => paragraph.evaluate((node, text) => {
    node.append(text);
    node.dispatchEvent(new InputEvent("input", {bubbles: true}));
}, text);
// The service does it, and the answer waits until `release`.
async function holdRestore(page) {
    let release, done = false;
    const late = new Promise(go => { release = go; });
    await page.route("**/api/versions/restore", async route => {
        const response = await route.fetch();
        done = true;
        await late;
        return route.fulfill({response});
    }, {times: 1});
    return {done: () => until("the restore", async () => assert(done)), release};
}

const greenhouse = {
    main: "guide/start.asc", frost: "shared/frost.txt", leaf: "leaf/quick.ad", old: "guide/parts/old.adoc", lock: "art/hatch lock.svg",
    first: "= Greenhouse guide\n:imagesdir: ../art\n\nRead this first.\n\nimage::hatch lock.svg[Lock]\n\ninclude::../shared/frost.txt[]\n\n"
        + "include::parts/old.adoc[]\n\n== Vents\n\nOpen them.\n",
    second: "= Greenhouse guide\n:imagesdir: ../art\n\nRead this first.\n\nimage::hatch lock.svg[Lock]\n\ninclude::../shared/frost.txt[]\n\n"
        + "include::parts/new.asciidoc[]\n\n== Vents\n\nOpen them wide.\n",
};
async function grown(name) {
    const {main, frost, leaf, old, lock, first, second} = greenhouse;
    const root = await kept(name, {
        [main]: first, [frost]: "== Frost\n\nCover the beds.\n", [old]: "== Old part\n\nFrom before.\n", [lock]: picture("teal"),
        [leaf]: "= Quick leaflet\n\nTurn it off.\n\nimage::../art/hatch lock.svg[Small lock]\n\ninclude::../shared/frost.txt[]\n",
        "leaf/winter.adoc": "= Winter plan\n\nBe warm.\n\ninclude::../shared/frost.txt[]\n",
        "notes.csv": "1\n",
    });
    git(root, ["commit", "-q", "--amend", "-m", "First draft"], ago(9, 8, 0));
    await write(root, main, second);
    await write(root, frost, "== Frost\n\nCover the beds twice.\n");
    await write(root, lock, picture("navy"));
    await write(root, "guide/parts/new.asciidoc", "== New part\n\nJust added.\n");
    await rm(join(root, old));
    record(root, "New pictures", ago(2, 14, 0));
    return root;
}

async function restoring() {
    const {main, frost, leaf, old, lock, first, second} = greenhouse;
    const root = await grown("Greenhouse");
    const disk = path => readFile(join(root, path), "utf8");
    const page = await openKept(await serve(root, main));
    await button(shown(page), "Show included references").click();
    await canvas(page).getByText("Just added.").waitFor();
    await openDocument(page, main, "../" + leaf);
    await button(shown(page), "Show included references").click();
    await canvas(page).getByText("Cover the beds twice.").waitFor();
    await expectColour(page, "Small lock", navy);
    await fileTab(page, "start.asc");
    await expectColour(page, "Lock", navy);
    await showVersions(page);
    const all = ["+ Greenhouse guide", "+ Frost | also used in 2 other documents: Quick leaflet · Winter plan", "+ old.adoc | comes back",
        "+ hatch lock.svg | also used in 1 other document: Quick leaflet"];

    await check("the dialog has what that version used and what differs from now", async () => {
        await expectNotes(page, ["No changes since the last version", "New pictures", "First draft"]);
        assert.equal(await restoreIn(page).count(), 0, "now is no version");
        await askToRestore(page, "First draft");
        await dialog(page).getByRole("heading", {name: /^Restore “.+ · First draft”\?$/}).waitFor();
        await dialog(page).getByText("These files go back to how they were").waitFor();
        await expectOffered(page, all);
    });

    await check("a shared file names the other documents", async () => {
        const text = await dialog(page).getByRole("listitem").nth(1).innerText();
        assert.match(text.replace(/\s+/g, " "), /^Frost also used in 2 other documents: Quick leaflet · Winter plan$/);
        assert.equal(await dialog(page).getByText("couldn't be checked").count(), 0);
    });

    await check("the dialog says what happens to today's text", async () => {
        await dialog(page).getByText("Your current text is already in the last version. All versions stay, so you can go back.").waitFor();
        await cancel(page).click();
        await closed(page);
        await type(page, "Read this first.", " Today.");
        await askToRestore(page, "First draft");
        await dialog(page).getByText("Your current text is saved as a version first. It is called “Before restoring”. All versions stay, so you can go back.").waitFor();
    });

    await check("text that isn't saved can go back to the last version", async () => {
        await cancel(page).click();
        await closed(page);
        // Every file is the same in the folder, and only one differs on the page.
        await askToRestore(page, "New pictures");
        await expectOffered(page, ["+ Greenhouse guide"]);
        await cancel(page).click();
        await closed(page);
        await askToRestore(page, "First draft");
    });

    await check("leaving the dialog changes nothing", async () => {
        await tick(page, /^Frost/).uncheck();
        await page.keyboard.press("Escape");
        await closed(page);
        assert.deepEqual([await disk(main), await disk(frost), versionsOf(root)], [second, "== Frost\n\nCover the beds twice.\n", 2]);
        assert.equal(await bar(page).getAttribute("data-tab-modified"), "true", "the text isn't saved either");
        await canvas(page).getByText("Read this first. Today.", {exact: true}).waitFor();
        await askToRestore(page, "First draft");
        await expectOffered(page, all);
        await cancel(page).click();
        await closed(page);
    });

    await check("restoring brings back text and a picture, and both open tabs show it", async () => {
        await type(page, "Cover the beds twice.", " Tonight.");
        await fileTab(page, "quick.ad");
        await type(page, "Turn it off.", " Now.");
        await fileTab(page, "start.asc");
        await askToRestore(page, "First draft");
        await restoreNow(page).click();
        await closed(page);
        await status(page).getByText(restored).waitFor();
        assert.deepEqual([await disk(main), await disk(frost), await disk(old), await disk(lock)],
            [first, "== Frost\n\nCover the beds.\n", "== Old part\n\nFrom before.\n", picture("teal")]);
        for (const text of ["Read this first.", "Cover the beds.", "From before.", "Open them."]) await canvas(page).getByText(text, {exact: true}).waitFor();
        assert.equal(await canvas(page).getByText("Just added.").count(), 0);
        await expectColour(page, "Lock", teal);
        await fileTab(page, "quick.ad");
        await canvas(page).getByText("Cover the beds.", {exact: true}).waitFor();
        await expectColour(page, "Small lock", teal);
        await canvas(page).getByText("Turn it off. Now.", {exact: true}).waitFor();
        for (const name of ["quick.ad", "start.asc"]) {
            await fileTab(page, name);
            assert.equal(await bar(page).getAttribute("data-tab-modified"), "false", name);
        }
    });

    await check("unsaved text is in Before restoring", async () => {
        assert.deepEqual(subjects(root), ["Restored “First draft”", "Before restoring", "New pictures", "First draft"]);
        const before = path => git(root, ["show", "HEAD~1:" + path]) + "\n";
        assert.equal(before(main), second.replace("first.", "first. Today."));
        assert.equal(before(frost), "== Frost\n\nCover the beds twice. Tonight.\n");
        assert.match(before(leaf), /Turn it off\. Now\./);
        assert.deepEqual(changedIn(root, "HEAD~1"), [main, leaf, frost].sort());
        assert.deepEqual(changedIn(root, "HEAD"), [lock, main, old, frost].sort(), "nothing else is touched");
        isClean(root);
    });

    await check("a file the old version lacked stays in the folder", async () => {
        assert.equal(await disk("guide/parts/new.asciidoc"), "== New part\n\nJust added.\n");
        assert.equal(await disk("notes.csv"), "1\n");
    });

    await check("the timeline keeps every version", async () => {
        await expectNotes(page, ["No changes since the last version", "Restored “First draft”", "Before restoring", "New pictures", "First draft"]);
        assert.equal(await panel(page).locator(".timeline [aria-current=true] .version-time").innerText(), "Now");
        await said(page).getByText(restored).waitFor();
        await until("the keyboard", async () => assert.equal(await page.evaluate(() => document.activeElement.closest(".timeline li")?.innerText.includes("Now") ?? false), true));
        await expectAvailable(page, false);
        await noGitWords(page);
    });

    await check("undo doesn't bring the old text back, and saving goes on", async () => {
        const undo = shown(page).getByTitle(/^Undo/);
        assert.equal(await undo.isDisabled(), true);
        await canvas(page).getByText("Read this first.", {exact: true}).click();
        await page.keyboard.press("ControlOrMeta+z");
        await page.waitForTimeout(300);
        await canvas(page).getByText("Read this first.", {exact: true}).waitFor();
        await type(page, "Open them.", " Slowly.");
        await type(page, "Cover the beds.", " Later.");
        for (const [before, after] of [["Cover the beds. Later.", "Cover the beds."], ["Open them. Slowly.", "Open them."]]) {
            await undo.click();
            await canvas(page).getByText(before, {exact: true}).waitFor({state: "detached"});
            await canvas(page).getByText(after, {exact: true}).waitFor();
        }
        assert.equal(await undo.isDisabled(), true, "the steps start with the restored text");
        await type(page, "Open them.", " Slowly.");
        await type(page, "Cover the beds.", " Later.");
        await page.keyboard.press("ControlOrMeta+s");
        await until("the saved text", async () => {
            assert.equal(await disk(main), first.replace("Open them.", "Open them. Slowly."));
            assert.equal(await disk(frost), "== Frost\n\nCover the beds. Later.\n");
        });
        // The other tab goes on from the restored text too.
        await fileTab(page, "quick.ad");
        await canvas(page).getByText("Cover the beds. Later.", {exact: true}).waitFor();
        assert.equal(await shown(page).getByTitle(/^Undo/).isDisabled(), false, "a step in a text that wasn't restored stays");
        await fileTab(page, "start.asc");
    });

    await check("an unticked shared file stays", async () => {
        await askToRestore(page, "New pictures");
        await expectOffered(page, ["+ Greenhouse guide", "+ Frost | also used in 2 other documents: Quick leaflet · Winter plan",
            "+ hatch lock.svg | also used in 1 other document: Quick leaflet"]);
        await tick(page, /^Frost/).uncheck();
        await restoreNow(page).click();
        await closed(page);
        assert.deepEqual([await disk(main), await disk(frost), await disk(lock)], [second, "== Frost\n\nCover the beds. Later.\n", picture("navy")]);
        await canvas(page).getByText("Cover the beds. Later.", {exact: true}).waitFor();
        await canvas(page).getByText("Just added.", {exact: true}).waitFor();
        await expectColour(page, "Lock", navy);
        assert.equal(await disk(old), "== Old part\n\nFrom before.\n", "nothing is removed");
        assert.deepEqual(changedIn(root, "HEAD"), [lock, main].sort());
        isClean(root);
    });

    await check("Before restoring brings back what was there", async () => {
        const count = versionsOf(root);
        await expectNotes(page, ["No changes since the last version", "Restored “New pictures”", "Before restoring",
            "Restored “First draft”", "Before restoring", "New pictures", "First draft"]);
        await rows(page).filter({hasText: "Before restoring"}).first().click();
        await restoreIn(page).click();
        await dialog(page).getByText("Your current text is already in the last version.").waitFor();
        await restoreNow(page).click();
        await closed(page);
        assert.equal(await disk(main), first.replace("Open them.", "Open them. Slowly."));
        await expectColour(page, "Lock", teal);
        assert.equal(versionsOf(root), count + 1, "nothing had changed, so there is no version before it");
        await expectNotes(page, ["No changes since the last version", "Restored “Before restoring”", "Restored “New pictures”", "Before restoring",
            "Restored “First draft”", "Before restoring", "New pictures", "First draft"]);
    });
    await close(page);
}

async function restoringFromTheComparison() {
    const {main, first} = greenhouse;
    const root = await grown("Compared house");
    const page = await openKept(await serve(root, main));
    await showVersions(page);
    const bar = page => comparison(page).locator(".comparison-bar");
    const heading = name => dialog(page).getByRole("heading", {name}).waitFor();

    await check("the comparison restores the version on the pressed side", async () => {
        await row(page, "New pictures");
        await compareNow(page);
        await heads(page).nth(1).click();
        await expectSides(page, ["New pictures", "Now"]);
        await row(page, "First draft");
        await expectSides(page, ["First draft", "New pictures"]);
        assert.deepEqual(await bar(page).getByRole("button").evaluateAll(all => all.map(one => one.textContent).slice(0, 3)),
            ["Only changed sections", "Restore…", "Close"]);
        await restoreIn(page, bar(page)).click();
        await heading(/· First draft”/);
        await page.keyboard.press("Escape");
        await closed(page);
        await comparison(page).waitFor();
        await heads(page).nth(1).click();
        await restoreIn(page, bar(page)).click();
        // It is what the project has now.
        await status(page).getByText("These files already look like that version.").waitFor();
        await said(page).getByText("These files already look like that version.").waitFor();
        assert.equal(await dialog(page).count(), 0);
    });

    await check("with now on the pressed side it restores the other one, and the comparison closes", async () => {
        await heads(page).nth(0).click();
        await heads(page).nth(1).click();
        await shown(page).locator(".timeline li > button").first().click();
        await expectSides(page, ["First draft", "Now"]);
        await heads(page).nth(1).click();
        await restoreIn(page, bar(page)).click();
        await heading(/· First draft”/);
        await restoreNow(page).click();
        await closed(page);
        await until("the end of the comparison", async () => assert.equal(await comparison(page).count(), 0));
        assert.equal(await panel(page).locator(".timeline [aria-current=true] .version-time").innerText(), "Now");
        assert.equal(await readFile(join(root, main), "utf8"), first);
        await canvas(page).getByText("Open them.", {exact: true}).waitFor();
        await status(page).getByText(restored).waitFor();
        await oldest(page, "First draft").click();
        await compareNow(page);
        await comparison(page).getByText("These versions look the same.").waitFor();
        await button(comparison(page), "Close").click();
    });

    await check("a document that wasn't there has nothing to restore", async () => {
        await write(root, "guide/late.txt", "= Late page\n\nWords.\n\nimage::../art/hatch lock.svg[Lock]\n");
        await openDocument(page, main, "late.txt");
        await canvas(page).getByText("Words.").waitFor();
        await showVersions(page);
        await panel(page).getByLabel("Show the whole project").check();
        await oldest(page, "First draft").click();
        await restoreIn(page).click();
        await status(page).getByText("This document isn't in that version, so there is nothing to restore.").waitFor();
        assert.equal(await dialog(page).count(), 0);
    });
    await close(page);
}

// What can get in the way between the list and the restored files.
async function restoringInTheMiddle() {
    const {main, frost, leaf, lock, first, second} = greenhouse;
    const root = await grown("Busy house");
    const disk = path => readFile(join(root, path), "utf8");
    const address = await serve(root, main);
    const page = await openKept(address);
    const changed = "The project file changed on disk. Keep a copy of this draft and reopen the saved file.";
    await button(shown(page), "Show included references").click();
    await openDocument(page, main, "../" + leaf);
    await fileTab(page, "start.asc");
    await showVersions(page);
    // Back to how the project was, as a version of its own.
    const again = async () => {
        await askToRestore(page, "New pictures");
        await restoreNow(page).click();
        await closed(page);
        await canvas(page).getByText("Open them wide.", {exact: true}).waitFor();
        assert.equal(await disk(main), second);
    };

    await check("a document that can't be saved stops the restore and is named", async () => {
        await fileTab(page, "quick.ad");
        await type(page, "Turn it off.", " Wait.");
        const theirs = (await disk(leaf)) + "\nFrom elsewhere.\n";
        await write(root, leaf, theirs);
        await fileTab(page, "start.asc");
        await askToRestore(page, "First draft");
        await tick(page, /^Frost/).uncheck();
        await restoreNow(page).click();
        await until("the reason", async () => assert.equal(await reasons(page), `${leaf}. ${changed}`));
        assert.deepEqual([await disk(main), await disk(leaf), versionsOf(root)], [second, theirs, 2]);
        assert.match((await offered(page))[1], /^- Frost/, "the ticks stay");
        await cancel(page).click();
        await closed(page);
        await fileTab(page, "quick.ad");
        await canvas(page).getByText("Turn it off. Wait.", {exact: true}).waitFor();
        page.once("dialog", dialog => dialog.accept());
        await button(page, "Close quick.ad").click();
        await openDocument(page, main, "../" + leaf);
        await canvas(page).getByText("From elsewhere.").waitFor();
        await fileTab(page, "start.asc");
    });

    await check("a file that another program changes after the list was read is kept first", async () => {
        await askToRestore(page, "First draft");
        await write(root, frost, "== Frost\n\nWritten elsewhere.\n");
        await write(root, "notes.csv", "2\n");
        await restoreNow(page).click();
        await closed(page);
        assert.equal(await disk(frost), "== Frost\n\nCover the beds.\n");
        assert.equal(git(root, ["show", "HEAD~1:" + frost]), "== Frost\n\nWritten elsewhere.");
        assert.equal(git(root, ["show", "HEAD~1:notes.csv"]), "2");
        assert.equal(await disk("notes.csv"), "2\n");
        // The page had an older text than the folder, and it can't tell whether anything has it.
        await status(page).getByText(`${frost}. ${changed}`).waitFor();
        await canvas(page).getByText("Cover the beds twice.", {exact: true}).waitFor();
        await button(shown(page), "Open the project again").click();
        await canvas(page).locator("h1").waitFor();
        await button(shown(page), "Show included references").click();
        await canvas(page).getByText("Cover the beds.", {exact: true}).waitFor();
        await openDocument(page, main, "../" + leaf);
        await fileTab(page, "start.asc");
        await showVersions(page);
        await again();
    });

    await check("one press makes one restore, and the dialog stays until the answer", async () => {
        const count = versionsOf(root);
        const asked = [];
        page.on("request", request => { if (request.url().endsWith("/versions/restore")) asked.push(request.postDataJSON()); });
        await askToRestore(page, "First draft");
        const {done, release} = await holdRestore(page);
        await restoreNow(page).evaluate(button => { button.click(); button.click(); });
        await done();
        await dialog(page).getByText("Restoring…").waitFor();
        assert.equal(await bar(page).getAttribute("data-tab-saving"), "true", "the window guard");
        await restoreNow(page).click({force: true});
        await cancel(page).click({force: true});
        await page.keyboard.press("Escape");
        await page.keyboard.press("Escape");
        await page.waitForTimeout(200);
        assert.equal(await dialog(page).isVisible(), true);
        release();
        await closed(page);
        assert.equal(asked.length, 1);
        assert(asked[0].mark.length > 10);
        assert.equal(versionsOf(root), count + 1);
        await again();
    });

    await check("text that comes in while it runs stays, and the writer hears of it", async () => {
        await askToRestore(page, "First draft");
        const {done, release} = await holdRestore(page);
        await restoreNow(page).click();
        await done();
        await slipIn(canvas(page).getByText("Read this first.", {exact: true}), " Slipped in.");
        await until("the text", async () => assert.equal(await bar(page).getAttribute("data-tab-modified"), "true"));
        release();
        await closed(page);
        await status(page).getByText(`${main}. ${changed}`).waitFor();
        await canvas(page).getByText("Read this first. Slipped in.", {exact: true}).waitFor();
        await canvas(page).getByText("Cover the beds.", {exact: true}).waitFor();
        await expectColour(page, "Lock", teal);
        await button(shown(page), "Open the project again").waitFor();
        // It can't be saved over the restored text.
        await button(shown(page), "Save to project").click();
        await status(page).getByText(changed).waitFor();
        assert.equal(await disk(main), first);
        await canvas(page).getByText("Read this first. Slipped in.", {exact: true}).waitFor();
        page.once("dialog", dialog => dialog.accept());
        await page.reload();
        await canvas(page).getByText("Read this first.", {exact: true}).waitFor();
        await showVersions(page);
        await again();
    });

    await check("the same for text that comes into an included file", async () => {
        await button(shown(page), "Show included references").click();
        const beds = canvas(page).getByText("Cover the beds twice.", {exact: true});
        await beds.waitFor();
        await askToRestore(page, "First draft");
        const {done, release} = await holdRestore(page);
        await restoreNow(page).click();
        await done();
        await slipIn(beds, " Slipped in.");
        await until("the text", async () => assert.equal(await bar(page).getAttribute("data-tab-modified"), "true"));
        release();
        await closed(page);
        await status(page).getByText(`${frost}. ${changed}`).waitFor();
        await canvas(page).getByText("Open them.", {exact: true}).waitFor();
        await canvas(page).getByText("Cover the beds twice. Slipped in.", {exact: true}).waitFor();
        await button(shown(page), "Save included edits").click();
        await status(page).getByText(changed).waitFor();
        assert.equal(await disk(frost), "== Frost\n\nCover the beds.\n");
        page.once("dialog", dialog => dialog.accept());
        await page.reload();
        await canvas(page).getByText("Open them.", {exact: true}).waitFor();
        await showVersions(page);
        await again();
    });

    await check("text that comes in after the list is part of Before restoring", async () => {
        await write(root, "guide/parts/new.asciidoc", "== New part\n\nJust added.\n\n== Shared words\n");
        await askToRestore(page, "First draft");
        await tick(page, /^Greenhouse guide/).uncheck();
        await slipIn(canvas(page).getByText("Read this first.", {exact: true}), " Late.");
        await until("the text", async () => assert.equal(await bar(page).getAttribute("data-tab-modified"), "true"));
        await restoreNow(page).click();
        await closed(page);
        assert.equal(await disk(main), second.replace("first.", "first. Late."));
        assert.equal(git(root, ["show", "HEAD~1:" + main]) + "\n", second.replace("first.", "first. Late."));
        await write(root, "guide/parts/new.asciidoc", "== New part\n\nJust added.\n");
        await again();
    });

    await check("a file that only differs because of late text is shown before it is restored", async () => {
        await openDocument(page, main, "../" + leaf);
        await button(shown(page), "Show included references").click();
        await canvas(page).getByText("Cover the beds twice.", {exact: true}).waitFor();
        await fileTab(page, "start.asc");
        await write(root, lock, picture("red"));
        await askToRestore(page, "New pictures");
        const others = ["+ hatch lock.svg | also used in 1 other document: Quick leaflet"];
        await expectOffered(page, others);
        const behind = page.frameLocator(".asciidoc-editor[hidden] .preview > iframe");
        await slipIn(behind.getByText("Cover the beds twice.", {exact: true}), " Late.");
        await page.waitForTimeout(400);
        const count = versionsOf(root);
        await restoreNow(page).click();
        await until("the reason", async () => assert.equal(await reasons(page), "More files have changed. Look through the list, then choose Restore."));
        await expectOffered(page, ["+ Frost | also used in 2 other documents: Quick leaflet · Winter plan", ...others]);
        assert.equal(versionsOf(root), count);
        await restoreNow(page).click();
        await closed(page);
        assert.equal(git(root, ["show", "HEAD~1:" + frost]), "== Frost\n\nCover the beds twice. Late.");
        assert.equal(await disk(frost), "== Frost\n\nCover the beds twice.\n");
        assert.match(git(root, ["show", "HEAD~1:" + lock]), /red/);
    });

    await check("unsaved text in another window is never written over", async () => {
        const other = await openKept(address);
        await type(other, "Read this first.", " Elsewhere.");
        await askToRestore(page, "First draft");
        await restoreNow(page).click();
        await closed(page);
        await button(shown(other), "Save to project").click();
        await status(other).getByText(changed).waitFor();
        await canvas(other).getByText("Read this first. Elsewhere.", {exact: true}).waitFor();
        assert.equal(await disk(main), first);
        await other.context().close();
        await again();
    });

    await check("a window that closes in the middle leaves a whole restore", async () => {
        const other = await openKept(address);
        await showVersions(other);
        await askToRestore(other, "First draft");
        await write(root, "notes.csv", "3\n");
        const count = versionsOf(root);
        await restoreNow(other).evaluate(button => button.click());
        await other.context().close();
        await until("both versions", async () => assert.equal(versionsOf(root), count + 2));
        await until("the files", async () => assert.equal(await disk(main), first));
        assert.equal(git(root, ["show", "HEAD~1:notes.csv"]), "3");
        await until("the end of it", async () => isClean(root));
    });
    await close(page);
}

async function restoringWithoutAnAnswer() {
    const {main, frost, first, second} = greenhouse;
    const root = await grown("Quiet house");
    const disk = path => readFile(join(root, path), "utf8");
    const address = await serve(root, main);
    const page = await openKept(address);
    await showVersions(page);
    const doubt = "The local service doesn't answer, so it isn't known whether the files were restored. Choose Restore again when it answers. The same files are never restored twice.";
    const reopen = () => shown(page).getByText("The project's files may have changed. Open the project again to see what they have now.").waitFor();
    const loseOne = () => page.route("**/api/versions/restore", async route => { await route.fetch(); return route.abort(); }, {times: 1});
    const silence = async () => { for (const path of ["", "/made"]) await page.route("**/api/versions" + path, route => route.abort()); };
    const speak = async () => { for (const path of ["", "/made"]) await page.unroute("**/api/versions" + path); };
    const fresh = async text => {
        await button(shown(page), "Open the project again").click();
        await until("the text", async () => assert.equal(await canvas(page).getByText(text, {exact: true}).count(), 1));
        await showVersions(page);
    };

    await check("a restore whose answer is lost happens once, and the project can be opened again", async () => {
        const count = versionsOf(root);
        await askToRestore(page, "First draft");
        await loseOne();
        await restoreNow(page).click();
        await closed(page);
        await status(page).getByText(restored).waitFor();
        await reopen();
        assert.equal(versionsOf(root), count + 1);
        assert.equal(await disk(main), first);
        await fresh("Open them.");
    });

    await check("without the service the dialog says that it doesn't know, and a second press restores nothing twice", async () => {
        await askToRestore(page, "New pictures");
        await tick(page, /^Frost/).uncheck();
        const count = versionsOf(root);
        await loseOne();
        await silence();
        await restoreNow(page).click();
        await until("the doubt", async () => assert.equal(await reasons(page), doubt));
        await tick(page, /^Frost/).click({force: true, timeout: 1000}).catch(() => {});
        assert.match((await offered(page))[1], /^- Frost/, "the press that is in doubt stays as it was");
        await restoreNow(page).click();
        await until("the same answer", async () => assert.equal(await restoreNow(page).getAttribute("aria-disabled"), null));
        assert.equal(await reasons(page), doubt);
        await speak();
        await restoreNow(page).click();
        await closed(page);
        await status(page).getByText(restored).waitFor();
        await reopen();
        assert.equal(versionsOf(root), count + 1);
        assert.deepEqual([await disk(main), await disk(frost)], [second, "== Frost\n\nCover the beds.\n"]);
        await fresh("Open them wide.");
    });

    await check("a request that never came is sent again", async () => {
        const count = versionsOf(root);
        await askToRestore(page, "First draft");
        await page.route("**/api/versions/restore", route => route.abort(), {times: 1});
        await silence();
        await restoreNow(page).click();
        await until("the doubt", async () => assert.equal(await reasons(page), doubt));
        assert.equal(versionsOf(root), count);
        await speak();
        await restoreNow(page).click();
        await closed(page);
        await canvas(page).getByText("Open them.", {exact: true}).waitFor();
        assert.equal(versionsOf(root), count + 1);
    });

    await check("leaving in doubt says that the files may have changed", async () => {
        await askToRestore(page, "New pictures");
        await loseOne();
        await silence();
        await restoreNow(page).click();
        await until("the doubt", async () => assert.equal(await reasons(page), doubt));
        await speak();
        await cancel(page).click();
        await closed(page);
        await reopen();
        await fresh("Open them wide.");
    });

    await check("a service that has forgotten its versions isn't believed", async () => {
        await write(root, "notes.csv", "2\n");
        const count = versionsOf(root);
        await askToRestore(page, "First draft");
        await tick(page, /^hatch/).uncheck();
        await page.route("**/api/versions/made", route => route.fulfill({json: null}));
        await loseOne();
        await restoreNow(page).click();
        await until("what is known", async () => assert.equal(await reasons(page), "The project has a newer version since the list was read, and it may be yours. The list shows what is left."));
        await expectOffered(page, ["- hatch lock.svg | also used in 1 other document: Quick leaflet"]);
        await reopen();
        assert.equal(versionsOf(root), count + 2);
        await page.unroute("**/api/versions/made");
        await cancel(page).click();
        await closed(page);
        await fresh("Open them.");
    });

    await check("a press in doubt isn't repeated when the project has a newer version", async () => {
        await askToRestore(page, "New pictures");
        await loseOne();
        await silence();
        await restoreNow(page).click();
        await until("the doubt", async () => assert.equal(await reasons(page), doubt));
        await speak();
        // The service was started again meanwhile, and somebody went on writing.
        await page.route("**/api/versions/made", route => route.fulfill({json: null}));
        const later = second.replace("wide", "wider");
        await write(root, main, later);
        const count = versionsOf(root);
        await restoreNow(page).click();
        await until("what is known", async () => assert.equal(await reasons(page), "The project has a newer version since the list was read, and it may be yours. The list shows what is left."));
        await expectOffered(page, ["+ Greenhouse guide"]);
        assert.deepEqual([await disk(main), versionsOf(root)], [later, count]);
        await page.unroute("**/api/versions/made");
        await cancel(page).click();
        await closed(page);
        await write(root, main, second);
        await fresh("Open them wide.");
        await askToRestore(page, "First draft");
        await restoreNow(page).click();
        await closed(page);
        await canvas(page).getByText("Open them.", {exact: true}).waitFor();
    });

    await check("a refusal leaves the dialog open with the ticks", async () => {
        const count = versionsOf(root);
        const busy = "Another program is working with this project's history. Try again in a moment.";
        await askToRestore(page, "New pictures");
        await tick(page, /^Frost/).uncheck();
        await page.route("**/api/versions/restore", route => route.fulfill({status: 409, json: {error: busy}}), {times: 1});
        await restoreNow(page).click();
        await until("the reason", async () => assert.equal(await reasons(page), busy));
        assert.match((await offered(page))[1], /^- Frost/);
        assert.equal(versionsOf(root), count);
        await tick(page, "All files").check();
        await tick(page, "All files").uncheck();
        await dialog(page).getByText("Choose at least one file.").waitFor();
        assert.equal(await restoreNow(page).getAttribute("aria-disabled"), "true");
        await restoreNow(page).click({force: true});
        assert.equal(versionsOf(root), count);
        git(root, ["switch", "-q", "-c", "elsewhere"]);
        await tick(page, "All files").check();
        await restoreNow(page).click();
        await closed(page);
        await status(page).getByText("This project was changed by another program, so its versions can't be changed here.").waitFor();
        await until("the button", async () => assert.equal(await restoreIn(page).count(), 0, "a paused project restores nothing"));
        assert.equal(await disk(main), first);
    });
    await close(page);
}

// What another window or a stopped service has restored isn't on this page.
async function restoringInTwoWindows() {
    const {main, frost, first, second} = greenhouse;
    const root = await grown("Two windows");
    const address = await serve(root, main);
    const page = await openKept(address), other = await openKept(address);
    const same = "These files already look like that version.";
    const older = "The page shows another text than the project folder has now. Open the project again to see that text.";
    const again = button(shown(page), "Open the project again");
    for (const window of [page, other]) {
        await button(shown(window), "Show included references").click();
        await canvas(window).getByText("Cover the beds twice.", {exact: true}).waitFor();
        await showVersions(window);
        await oldest(window, "First draft").waitFor();
    }

    await check("a window with an older text says so when another one was faster", async () => {
        await askToRestore(page, "First draft");
        await askToRestore(other, "First draft");
        await restoreNow(other).click();
        await closed(other);
        await restoreNow(page).click();
        await closed(page);
        await said(page).getByText(same).waitFor();
        await status(page).getByText(`${main}, ${frost}. ${older}`).waitFor();
        await again.waitFor();
        await canvas(page).getByText("Open them wide.", {exact: true}).waitFor();
        await expectColour(page, "Lock", teal);
        // The same without a dialog.
        const looked = page.waitForResponse(response => response.url().endsWith("/versions/pictures"));
        await restoreIn(page).click();
        await looked;
        await quiet(page);
        await status(page).getByText(`${main}, ${frost}. ${older}`).waitFor();
        assert.equal(await dialog(page).count(), 0);
        await again.click();
        await canvas(page).getByText("Open them.", {exact: true}).waitFor();
        await showVersions(page);
        await oldest(page, "First draft").click();
        await restoreIn(page).click();
        await status(page).getByText(same).waitFor();
        assert.equal(await again.count(), 0);
        await other.context().close();
    });

    await check("a text that a stopped service had restored already is named", async () => {
        await button(shown(page), "Show included references").click();
        await canvas(page).getByText("Cover the beds.", {exact: true}).waitFor();
        await askToRestore(page, "New pictures");
        const silent = ["", "/made"].map(path => "**/api/versions" + path);
        await page.route("**/api/versions/restore", async route => {
            await write(root, frost, "== Frost\n\nCover the beds twice.\n");
            for (const path of silent) await page.route(path, route => route.abort());
            return route.abort();
        }, {times: 1});
        await restoreNow(page).click();
        await until("the doubt", async () => assert.match(await reasons(page), /isn't known whether the files were restored/));
        for (const path of silent) await page.unroute(path);
        await restoreNow(page).click();
        await closed(page);
        await said(page).getByText(restored).waitFor();
        await status(page).getByText(`${frost}. ${older}`).waitFor();
        await again.waitFor();
        await canvas(page).getByText("Open them wide.", {exact: true}).waitFor();
        assert.equal(await readFile(join(root, main), "utf8"), second);
        assert.notEqual(first, second);
    });
    await close(page);
}

// Most Macs and Windows computers open a picture by a name in other letters.
async function restoringInOtherLetters() {
    const root = await kept("Other letters", {
        "yard/shed.adoc": "= Shed\n\nOld shed.\n\nimage::../art/Lock.svg[Lock]\n\nimage::../art/lock.svg[Same lock]\n",
        "yard/gate.txt": "= Gate\n\nimage::../art/LOCK.svg[Lock]\n",
        "art/lock.svg": picture("teal"),
    });
    await write(root, "art/lock.svg", picture("red"));
    record(root, "Red lock", ago(2, 9, 0));
    await write(root, "yard/shed.adoc", "= Shed\n\nNew shed.\n\nimage::../art/Lock.svg[Lock]\n\nimage::../art/lock.svg[Same lock]\n");
    await write(root, "art/lock.svg", picture("navy"));
    record(root, "Newer", ago(1, 9, 0));
    if (!await access(join(root, "art/Lock.svg")).then(() => true, () => false)) {
        console.log("Skipped a picture in other letters: needs a disk that ignores the case of letters.");
        return;
    }
    const page = await openKept(await serve(root, "yard/shed.adoc"));
    await expectColour(page, "Lock", navy);
    await showVersions(page);
    await check("the timeline and the comparison know a picture that is written in other letters", async () => {
        await expectNotes(page, ["No changes since the last version", "Newer", "Red lock", "Start"]);
        await oldest(page, "Red lock").click();
        await button(panel(page), "Compare with now").click();
        await until("the changes", async () => assert.equal(await newer(page).getByText("Picture replaced", {exact: true}).count(), 2));
        await button(comparison(page), "Close").click();
    });
    await check("a picture that is written in other letters is restored under its own name", async () => {
        await askToRestore(page, "Start");
        await expectOffered(page, ["+ Shed", "+ lock.svg | also used in 1 other document: Gate"]);
        await restoreNow(page).click();
        await closed(page);
        await status(page).getByText(restored).waitFor();
        await canvas(page).getByText("Old shed.").waitFor();
        await expectColour(page, "Lock", teal);
        await expectColour(page, "Same lock", teal);
        assert.equal(await readFile(join(root, "art/lock.svg"), "utf8"), picture("teal"));
        assert.deepEqual(changedIn(root, "HEAD"), ["art/lock.svg", "yard/shed.adoc"]);
        assert.deepEqual(await readdir(join(root, "art")), ["lock.svg"]);
    });
    await close(page);
}

// Files that the page includes without editing them, or has missed.
async function restoringOtherFiles() {
    const [book, log, care, gone] = ["book.ad", "data/log.csv", "parts/care.asciidoc", "parts/gone.txt"];
    const root = await kept("Other files", {
        [book]: "= Station book\n\n----\ninclude::data/log.csv[]\n----\n\ninclude::parts/care.asciidoc[]\n\ninclude::parts/gone.txt[]\n",
        [log]: "1;one\n", [care]: "== Care\r\n\r\nOld care.\r\n", [gone]: "== Gone\n\nWas here.\n",
    });
    await write(root, log, "2;two\n");
    await write(root, care, "== Care\r\n\r\nNew care.\r\n");
    await rm(join(root, gone));
    record(root, "Later", ago(1, 9, 0));
    const page = await openKept(await serve(root, book));
    await button(shown(page), "Show included references").click();
    for (const text of ["2;two", "New care."]) await canvas(page).getByText(text).waitFor();
    await showVersions(page);
    await check("an included file of any kind comes back on the page, also one that was missing", async () => {
        await askToRestore(page, "Start");
        await expectOffered(page, ["+ log.csv", "+ Care", "+ gone.txt | comes back"]);
        await restoreNow(page).click();
        await closed(page);
        for (const text of ["1;one", "Old care.", "Was here."]) await canvas(page).getByText(text).waitFor();
        await status(page).getByText(restored).waitFor();
        assert.equal(await button(shown(page), "Open the project again").count(), 0);
        await type(page, "Was here.", " Again.");
        await type(page, "Old care.", " Daily.");
        await page.keyboard.press("ControlOrMeta+s");
        await until("the files", async () => {
            assert.equal(await readFile(join(root, care), "utf8"), "== Care\r\n\r\nOld care. Daily.\r\n");
            assert.equal(await readFile(join(root, gone), "utf8"), "== Gone\n\nWas here. Again.\n");
        });
    });

    await check("the keyboard is enough", async () => {
        const focused = () => page.evaluate(() => document.activeElement.textContent);
        const tabTo = async name => {
            for (let step = 0; step < 12 && await focused() !== name; step++) await page.keyboard.press("Tab");
            assert.equal(await focused(), name);
        };
        await oldest(page, "Later").focus();
        await page.keyboard.press("Enter");
        await tabTo("Restore…");
        await page.keyboard.press("Enter");
        await dialog(page).waitFor();
        const count = versionsOf(root);
        await page.keyboard.press("Space");
        await dialog(page).getByText("Choose at least one file.").waitFor();
        await page.keyboard.press("Space");
        await page.keyboard.press("Enter");
        await expectOffered(page, ["+ log.csv", "+ Care"]);
        assert.equal(versionsOf(root), count, "Return on a box restores nothing");
        await tabTo("Cancel");
        await page.keyboard.press("Enter");
        await closed(page);
        await until("the button", async () => assert.equal(await focused(), "Restore…"));
        await page.keyboard.press("Enter");
        await dialog(page).waitFor();
        await tabTo("Restore");
        await page.keyboard.press("Enter");
        await closed(page);
        await until("the timeline", async () => assert.match(await focused(), /^Now/));
        assert.equal(await readFile(join(root, log), "utf8"), "2;two\n");
    });
    await close(page);
}

async function restoringManyFiles() {
    const numbers = Array.from({length: 60}, (_, index) => index + 1);
    const chapter = (index, text) => `== Chapter ${index}\n\n${text}\n`;
    const book = "= Long book\n\n" + numbers.map(index => `include::chapters/c${index}.adoc[]\n\n`).join("");
    const others = Object.fromEntries(numbers.slice(0, 23).map(index => [`more/book ${index}.asc`, `= Book ${index}\n\ninclude::../chapters/c1.adoc[]\n`]));
    const root = await kept("Many", {"book.adoc": book, ...others, ...Object.fromEntries(numbers.map(index => [`chapters/c${index}.adoc`, chapter(index, "Before.")]))});
    for (const index of numbers) await write(root, `chapters/c${index}.adoc`, chapter(index, "After."));
    record(root, "All new", ago(1, 9, 0));
    const page = await openKept(await serve(root, "book.adoc"), {viewport: {width: 900, height: 560}});
    await button(shown(page), "Show included references").click();
    await until("the chapters", async () => assert.equal(await canvas(page).getByText("After.", {exact: true}).count(), 60));
    await showVersions(page);
    await check("sixty files stay easy to handle, and a file in many documents names a few", async () => {
        await askToRestore(page, "Start");
        await dialog(page).getByText("60 of 60 files chosen").waitFor();
        assert.equal((await offered(page))[0], "+ Chapter 1 | also used in 23 other documents: Book 1 · Book 2 · Book 3 · Book 4 · Book 5, and 18 more");
        for (const part of [dialog(page), cancel(page), restoreNow(page)]) {
            const box = await part.boundingBox();
            assert(box.y >= 0 && box.y + box.height <= 560 && box.x >= 0 && box.x + box.width <= 900, JSON.stringify(box));
        }
        await restoreNow(page).click();
        await closed(page);
        await until("the chapters", async () => assert.equal(await canvas(page).getByText("Before.", {exact: true}).count(), 60));
        assert.equal(changedIn(root, "HEAD").length, 60);
    });
    await check("a use that can't be told is mentioned", async () => {
        await write(root, "more/unsure.txt", "= Unsure\n\ninclude::{somewhere}/c1.adoc[]\n");
        await askToRestore(page, "All new");
        assert.match((await offered(page))[0], /, and 18 more and possibly others$/);
        await dialog(page).getByText("Some documents couldn't be checked, so other documents can use these files too.").waitFor();
        await cancel(page).click();
        await closed(page);
    });
    await close(page);
}

async function restoringInSwedish() {
    const root = await grown("Växthus");
    const page = await openKept(await serve(root, greenhouse.main), {language: "sv", viewport: {width: 460, height: 420}});
    await check("the restore dialog is in Swedish and fits a small window", async () => {
        await showVersions(page, "Versioner");
        await askToRestore(page, "First draft");
        await dialog(page).getByRole("heading", {name: /^Återställ ”.* · First draft”\?$/}).waitFor();
        await dialog(page).getByText("De här filerna återställs").waitFor();
        await expectOffered(page, ["+ Greenhouse guide", "+ Frost | används också i 2 andra dokument: Quick leaflet · Winter plan", "+ old.adoc | kommer tillbaka",
            "+ hatch lock.svg | används också i 1 annat dokument: Quick leaflet"]);
        const box = await dialog(page).boundingBox();
        assert(box.x >= 0 && box.x + box.width <= 460 && box.y >= 0 && box.y + box.height <= 420, JSON.stringify(box));
        await button(dialog(page), "Återställ").click();
        await closed(page);
        await status(page).getByText("Filerna är återställda.").waitFor();
        assert.deepEqual(subjects(root), ["Restored “First draft”", "New pictures", "First draft"]);
    });
    await close(page);
}

// ---- run ----

try {
    browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
    await withoutGit();
    await withoutVersions();
    await longName();
    if (available("git", ["--version"])) {
        await starting();
        await lostAnswers();
        await savingFirst();
        await timeline();
        await hiddenPicture();
        await foundHistory();
        await swedish();
        await longHistory();
        await backWithoutAnAnswer();
        await changedByAnotherTool();
        await savingVersions();
        await savingWithoutVersions();
        await lateText();
        await olderText();
        await lostSaves();
        await savingAcrossARestart();
        await savingManyFiles();
        await savingInSwedish();
        await comparing();
        await comparingUnsavedText();
        await comparingOddPages();
        await comparingLongBlocks();
        await comparingRuns();
        await comparingFarCells();
        await comparingUnseen();
        await comparingManyUnseen();
        await comparingInSwedish();
        await restoring();
        await restoringFromTheComparison();
        await restoringInTheMiddle();
        await restoringWithoutAnAnswer();
        await restoringInTwoWindows();
        await restoringInOtherLetters();
        await restoringOtherFiles();
        await restoringManyFiles();
        await restoringInSwedish();
    } else {
        console.log("Skipped versions-workflows.mjs: needs Git on PATH.");
    }
} finally {
    await browser?.close();
    for (const [service, stopped] of services) {
        service.kill();
        await stopped;
    }
    await rm(folder, {recursive: true, force: true, maxRetries: 5});
}
