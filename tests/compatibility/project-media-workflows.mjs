import { projectService, editorDist, publisherArgs } from "./project-service.mjs";
import { chooseCommand, guardProjectSource } from "./editor-workflow.mjs";
import { geometryChecks, pdfPython, skipped } from "./pdf-text.mjs";
import { available, skipSuite } from "./tools.mjs";

// Optional: ffmpeg creates the video and audio this suite inserts.
const ffmpeg = process.env.FFMPEG ?? "ffmpeg";
if (!available(ffmpeg)) skipSuite(import.meta.filename, "ffmpeg (set FFMPEG or add it to PATH)");
import assert from "node:assert/strict";
import {execFileSync, spawn} from "node:child_process";
import {once} from "node:events";
import {copyFile, mkdtemp, mkdir, readFile, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {pathToFileURL} from "node:url";
import {setTimeout as delay} from "node:timers/promises";

const {chromium} = await import(process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href : "playwright");
const root = await mkdtemp(join(tmpdir(), "asciidoc-project-media-"));
const owner = "chapters/manual.adoc";
const before = [
    "= Workshop manual", ":imagesdir: ../assets", "",
    ".A shop video", "video::old.webm[poster=Old preview.png,width=112,start=0.1,end=0.8,opts=muted]",
    "", ":imagesdir: ../other", "", "Check the sound at this location.", "",
].join("\r\n");
const replaced = before.replace("old.webm", "New clip.webm").replace("Old preview.png", "Panel poster.png");
const after = replaced + "\r\n.Workshop tone\r\naudio::Reference tone.wav[]\r\n";
let server;
let browser;
try {
    for (const folder of ["chapters", "assets", "other"]) await mkdir(join(root, folder));
    await writeFile(join(root, owner), before);
    const png = new URL("../fixtures/artwork-placement/equipment-logo.png", import.meta.url);
    await copyFile(png, join(root, "assets", "Old preview.png"));
    await copyFile(png, join(root, "assets", "Panel poster.png"));
    execFileSync(ffmpeg, ["-v", "error", "-f", "lavfi", "-i", "color=c=gray:s=32x24:d=1:r=10",
        "-pix_fmt", "yuv420p", "-c:v", "libvpx", join(root, "assets", "old.webm")]);
    await copyFile(join(root, "assets", "old.webm"), join(root, "assets", "New clip.webm"));
    execFileSync(ffmpeg, ["-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=1",
        "-c:a", "pcm_s16le", join(root, "other", "Reference tone.wav")]);
    await copyFile(join(root, "other", "Reference tone.wav"), join(root, "other", "Spare tone.wav"));
    const args = [
        "--project-root", root, "--document", owner, "--edit-project-files",
        "--dist", editorDist, "--port", "0",
        ...publisherArgs,
    ];
    if (process.env.PDF_THEME_FILE) args.push("--theme", process.env.PDF_THEME_FILE);
    server = spawn(projectService, args);
    const url = await serverUrl(server);
    browser = await chromium.launch({channel: process.env.BROWSER_CHANNEL ?? "chrome"});
    const page = await browser.newPage({viewport: {width: 1330, height: 900}});
    await guardProjectSource(page.context());
    page.setDefaultTimeout(15000);
    await page.route(/^https?:\/\//, route =>
        new URL(route.request().url()).origin === url.origin ? route.continue() : route.abort());
    await page.goto(url.href);
    const canvas = page.frameLocator(".preview > iframe");
    const video = canvas.locator(".videoblock video");
    const audio = canvas.locator(".audioblock audio");
    const form = page.getByRole("form", {name: "Video properties", exact: true});
    const chooser = page.getByRole("group", {name: "Project file chooser", exact: true});
    const search = chooser.getByRole("searchbox", {name: "Filter files in this folder", exact: true});
    const sourceHidden = async () => assert.equal(await page.locator("textarea.source").isVisible(), false);
    const verifyClip = async (target, folder, filename, time = "") => {
        await target.waitFor();
        // A project reload or redo may replace the media node before the
        // original fires loadedmetadata. Resolve the current node each time.
        const deadline = performance.now() + 15000;
        let media;
        do {
            media = await target.evaluate(element => ({
                src: element.currentSrc || element.src, ready: element.readyState,
                duration: element.duration, error: element.error?.message,
            }));
            if (media.ready >= 1 && decodeURIComponent(new URL(media.src).pathname).endsWith(`/${folder}/${filename}`)) break;
            assert(performance.now() < deadline, `Could not load ${filename}: ${JSON.stringify(media)}`);
            await delay(80);
        } while (true);
        const url = new URL(media.src);
        const [path, fragment, duration] = [decodeURIComponent(url.pathname), url.hash, media.duration];
        assert(path.endsWith(`/${folder}/${filename}`), path);
        assert.equal(fragment, time);
        assert.equal(duration, 1);
    };
    const choose = async ({label, folder, filename, excludes}) => {
        await page.getByRole("button", {name: label, exact: true}).click();
        await chooser.getByRole("button", {name: `Open ${folder}`, exact: true}).click();
        await chooser.getByRole("button", {name: `Choose ${filename}`, exact: true}).waitFor();
        for (const name of excludes) {
            assert.equal(await chooser.getByRole("button", {name: `Choose ${name}`, exact: true}).count(), 0);
        }
        await search.fill(filename.toUpperCase());
        await search.press("Enter");
        await chooser.waitFor({state: "hidden"});
    };
    const save = async expected => {
        const [reply] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/project-file" && response.request().method() === "PUT"),
            page.getByRole("button", {name: "Save to project", exact: true}).click(),
        ]);
        assert.equal(reply.status(), 200, reply.ok() ? "" : await reply.text());
        assert.equal(await readFile(join(root, owner), "utf8"), expected);
    };
    await sourceHidden();
    await verifyClip(video, "assets", "old.webm", "#t=0.1,0.8");
    await canvas.locator(".videoblock").hover();
    await canvas.getByRole("button", {name: "Edit media", exact: true}).click();
    const openVideo = form.getByRole("button", {name: "Choose project video…", exact: true});
    await openVideo.click();
    await search.press("Escape");
    assert(await openVideo.evaluate(button => button === button.ownerDocument.activeElement));
    assert.equal(await form.getByRole("textbox", {name: "Video URL or path", exact: true}).inputValue(), "old.webm");
    await choose({label: "Choose project video…", folder: "assets", filename: "New clip.webm", excludes: ["Panel poster.png"]});
    await choose({label: "Choose project poster…", folder: "assets", filename: "Panel poster.png", excludes: ["New clip.webm"]});
    await verifyClip(video, "assets", "old.webm", "#t=0.1,0.8");
    await form.getByRole("button", {name: "Apply media properties", exact: true}).click();
    await verifyClip(video, "assets", "New clip.webm", "#t=0.1,0.8");
    const posterActual = await video.evaluate(async element => {
        const image = new element.ownerDocument.defaultView.Image();
        image.src = element.poster;
        await image.decode();
        return [decodeURIComponent(new URL(image.src).pathname), image.naturalWidth, image.naturalHeight];
    });
    assert(posterActual[0].endsWith("/assets/Panel poster.png"));
    assert.deepEqual(posterActual.slice(1), [8, 6]);
    await save(replaced);
    await canvas.getByText("Check the sound at this location.", {exact: true}).click();
    await chooseCommand(page, "insert", "Insert block…");
    const insert = page.getByRole("form", {name: "Insert block", exact: true});
    await insert.getByLabel("Block type", {exact: true}).selectOption({label: "Audio"});
    await insert.getByRole("textbox", {name: "Title", exact: true}).fill("Workshop tone");
    await choose({label: "Choose project audio…", folder: "other", filename: "Reference tone.wav", excludes: []});
    assert.equal(await insert.getByRole("textbox", {name: "Media URL or path", exact: true}).inputValue(), "Reference tone.wav");
    await insert.getByRole("button", {name: "Insert", exact: true}).click();
    await verifyClip(audio, "other", "Reference tone.wav");
    await save(after);
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    await audio.waitFor({state: "hidden"});
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    await verifyClip(audio, "other", "Reference tone.wav");
    await page.reload();
    await sourceHidden();
    await verifyClip(audio, "other", "Reference tone.wav");
    await verifyClip(video, "assets", "New clip.webm", "#t=0.1,0.8");
    if (geometryChecks) {
        const [published] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
                && response.request().method() === "POST", {timeout: 60000}),
            page.getByRole("button", {name: "PDF preview", exact: true}).click(),
        ]);
        assert.equal(published.status(), 200, published.ok() ? "" : await published.text());
        assert.equal(published.request().postDataJSON().source, after);
        const proof = execFileSync(pdfPython, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
assert any(image.image.size == (8, 6) for page in pdf.pages for image in page.images)
links = []
for page in pdf.pages:
    for annotation in page.get("/Annots", []):
        action = annotation.get_object().get("/A") or {}
        if action.get("/S") == "/URI":
            links.append(action.get("/URI"))
print(json.dumps(links))
`], {input: await published.body(), encoding: "utf8"});
        assert.deepEqual(JSON.parse(proof), ["../assets/New%20clip.webm", "../other/Reference%20tone.wav"]);
        console.log("The PDF links to both media files.");
    } else skipped("PDF geometry checks");
    await sourceHidden();
    console.log("Chrome loaded the selected project video, local poster, and inserted audio with Source hidden. Playback timing, scoped paths, Escape, Undo/Redo, reopened media and exact CRLF all matched.");
} finally {
    await browser?.close();
    if (server && server.exitCode === null && server.signalCode === null) {
        const exited = once(server, "exit");
        server.kill();
        await exited;
    }
    await rm(root, {recursive: true, force: true});
}

function serverUrl(process) {
    return new Promise((resolve, reject) => {
        let output = "";
        process.stdout.on("data", chunk => {
            output += chunk;
            const url = output.match(/http:\/\/127\.0\.0\.1:\d+\//);
            if (url) resolve(new URL(url[0]));
        });
        process.stderr.on("data", chunk => { output += chunk; });
        process.once("error", reject);
        process.once("exit", code => reject(new Error(`Publisher stopped (${code})\n${output}`)));
    });
}
