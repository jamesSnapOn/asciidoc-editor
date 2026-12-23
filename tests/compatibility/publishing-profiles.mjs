import { projectService, editorDist, publisherArgs } from "./project-service.mjs";
import { pdfChecks, pdfPython } from "./pdf-text.mjs";
import { hasGem, skipSuite } from "./tools.mjs";
// Run each publishing variant in a disposable project. A profile starts only
// after the previous publisher and browser have closed.
import assert from "node:assert/strict";
import {execFileSync, spawn} from "node:child_process";
import {once} from "node:events";
import {cp, copyFile, mkdir, mkdtemp, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {createInterface} from "node:readline";

const fixtures = resolve("tests/fixtures");
const dist = editorDist;
const geometryPython = pdfPython;

// Each image has a distinct intrinsic size or fill so the proofs can identify
// the actual asset used on the canvas and in the PDF, including after Undo.
function swatch(width, height, color) {
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}">`
        + `<rect width="${width}" height="${height}" fill="${color}"/></svg>\n`;
}

async function prepareIcons(root) {
    // The geometry checks use Pillow to inspect embedded images. Generate
    // these tiny PNG and JPEG files with that same interpreter.
    execFileSync(geometryPython, ["-c", `
from pathlib import Path
from PIL import Image
import sys
root = Path(sys.argv[1])
for path, width, color in [
    ("Documents/assets/symbols/warning.png", 19, "#d42737"),
    ("Documents/assets/symbols/gauge.png", 23, "#118833"),
    ("Documents/assets/symbols/gauge.jpg", 25, "#2255aa"),
    ("alternate-icons/warning.jpg", 27, "#bb6600"),
    ("Documents/images/icons/warning.png", 31, "#6644aa"),
    ("spaced icons/warning.png", 37, "#333333"),
]:
    target = root / path
    target.parent.mkdir(parents=True, exist_ok=True)
    Image.new("RGB", (width, 13), color).save(target)
`, root], {timeout: 10000});
    await writeFile(join(root, "alternate-icons/warning.svg"), swatch(41, 13, "#d42737"));
    // The folder picker starts in the bound draft. Its untouched download
    // must match these CRLFs and the spaces after the imported settings.
    const manual = [
        "= Native project icon files", ":back-cover-image: none", ":title-page-background-image: none",
        ":imagesdir: fallback-art", ":folder-choice: assets/symbols", ":file-choice: png", ":icons: image",
        ":iconsdir: {folder-choice}  ", ":icontype: {file-choice}  ", ":warning-caption: Alert",
        "", "WARNING: Use the fixture.  ", "",
    ].join("\r\n");
    await writeFile(join(root, "Documents/manual.adoc"), manual);
}

const stationery = "assets/stationery";
async function prepareStationery(root) {
    const folder = join(root, stationery);
    await mkdir(folder, {recursive: true});
    await writeFile(join(folder, "Stationery portrait.svg"), swatch(40, 20, "#cc2211"));
    await writeFile(join(folder, "Stationery landscape.svg"), swatch(40, 20, "#118833"));
}

const profiles = [
    {name: "templates", options: ["--template-directory", "_themes", "--writer-templates", "library"],
        query: ["writer-templates", "named-style-profile", "image-width-profile"],
        env: {PDF_TABLE_TEMPLATE: "Named Writer Style"},
        cases: ["apply-template-named-styles", "inherit-image-width-from-pdf-theme", "save-and-publish-a-template-copy"]},
    {name: "fixed", options: ["--theme", "_themes/named-writer-style-theme.yml"],
        query: ["fixed-style-profile"], cases: ["apply-fixed-publishing-named-styles"]},
    {name: "frames", options: ["--theme", "_themes/figure-border-theme.yml"], env: {PDF_TEST_IMAGE_BORDER: "1"},
        cases: ["apply-active-template-frames-to-images", "suppress-and-restore-template-figure-border"]},
    // The browser and the publisher must see the same linked PNG. A browser
    // route alone cannot provide files to Asciidoctor PDF's working directory.
    {name: "image-moves", query: ["move-figure-pdf"], env: {PDF_GEOMETRY_PYTHON: geometryPython},
        prepare: root => copyFile(join(root, "equipment-logo.png"), join(root, "gauge-move.png")),
        cases: ["move-one-inline-image-to-a-figure", "move-inline-image-out-of-a-heading",
            "move-the-only-image-out-of-a-heading", "move-inline-image-out-of-a-table-cell",
            "move-inline-image-out-of-a-compound-cell", "move-inline-image-out-of-a-nested-table"]},
    {name: "columns", options: ["--theme", "_themes/columns-theme.yml"], query: ["column-break-profile"],
        cases: ["move-text-to-the-next-published-column"]},
    {name: "code", options: ["--require", "rouge"], query: ["rouge-profile", "autofit-profile"],
        cases: ["choose-the-first-printed-source-line-number", "choose-document-code-highlighting", "fit-verbatim-text-to-paper-width"]},
    {name: "svg", document: "svg-fallback/manual.adoc", query: ["svg-fallback-profile"],
        cases: ["keep-svg-inert-in-the-assembled-project-canvas"]},
    {name: "icons", document: "Documents/manual.adoc", options: ["--working-directory", "Documents"], prepare: prepareIcons,
        env: {PDF_GEOMETRY_PYTHON: geometryPython, PDF_TEST_ICON_ASSET: "1", PDF_TEST_INLINE_IMAGE_ICONS: "1",
            PDF_TEST_PROJECT_ICONS: "1", PDF_TEST_ICON_SPACE_GUARD: "1"},
        cases: ["set-document-icon-display-mode", "edit-a-local-image-icon", "choose-a-project-image-icon",
            "choose-project-icon-folder-and-file-type"]},
    // Cover image macros use the document's imagesdir. This fixture keeps
    // the PDF beside the manual, as the project artwork picker would.
    {name: "covers", env: {PDF_GEOMETRY_PYTHON: geometryPython, PDF_TEST_COVER_FILE: "{docdir}/cover-pages.pdf",
        PDF_TEST_EMBED_COVER_FILE: join(fixtures, "artwork-placement/cover-pages.pdf")},
        cases: ["choose-front-and-back-cover-pdf-pages", "upload-embedded-front-and-back-cover-pdfs",
            "format-raster-front-and-back-covers", "choose-title-page-artwork"]},
    {name: "stationery", query: ["artwork-placement-profile"], prepare: prepareStationery,
        env: {PDF_GEOMETRY_PYTHON: geometryPython, PDF_TEST_LAYOUT_ART: stationery},
        cases: ["choose-backgrounds-for-portrait-and-landscape-pages"]},
    {name: "artwork", document: "manual.adoc", query: ["artwork-placement-profile"],
        cases: ["position-and-size-title-page-logo-and-overlays", "position-two-sided-artwork-and-restore-the-shared-background",
            "hide-and-restore-a-page-background", "select-a-pdf-page-for-the-page-background", "embed-an-image-file-as-a-cover",
            "preserve-bare-artwork-path-when-adding-placement"]},
];
import {requested, writeProfileResults} from "./profile-report.mjs";
if (requested.includes("--list")) {
    console.log(profiles.map(p => p.name).join("\n"));
    process.exit(0);
}
// Optional: these profiles measure published pages.
if (!pdfChecks || !pdfPython) {
    skipSuite(import.meta.filename, "Asciidoctor PDF, Poppler's pdftotext and Python with pypdf and Pillow (set PDF_GEOMETRY_PYTHON)");
}
const outcomes = [];
assert(requested.every(name => profiles.some(p => p.name === name)), "Unknown publishing profile");
// The code profile also needs the rouge gem for highlighting.
const rouge = await hasGem("rouge");
for (const profile of profiles.filter(p => !requested.length || requested.includes(p.name))) {
    if (profile.name === "code" && !rouge) {
        console.log("Skipped the code profile: needs the rouge gem where Asciidoctor PDF runs.");
        continue;
    }
    const root = await mkdtemp(join(tmpdir(), "editor-profile-"));
    const theme = join(root, "_themes");
    let server;
    try {
        await cp(join(fixtures, "artwork-placement"), root, {recursive: true});
        await cp(join(fixtures, "svg-fallback"), join(root, "svg-fallback"), {recursive: true});
        await mkdir(theme);
        await cp(join(fixtures, "templates"), theme, {recursive: true});
        await cp(join(fixtures, "templates/image-width"), theme, {recursive: true});
        await copyFile(join(fixtures, "column-breaks/columns-theme.yml"), join(theme, "columns-theme.yml"));
        await profile.prepare?.(root);
        const options = (profile.options || []).map(s => s.startsWith("--") || s === "rouge" ? s : join(root, s));
        server = spawn(projectService, ["--dist", dist, "--port", "0",
            "--project-root", root, "--document", profile.document || "manual.adoc",
            ...publisherArgs, ...options],
            {stdio: ["ignore", "pipe", "ignore"]});
        const lines = createInterface({input: server.stdout});
        const timer = setTimeout(() => server.kill(), 30000);
        const first = await lines[Symbol.asyncIterator]().next();
        clearTimeout(timer);
        lines.close();
        const url = first.value?.match(/http:\/\/127\.0\.0\.1:\d+\//)?.[0];
        assert(url, "The publishing service did not start for " + profile.name);
        console.log("Testing publishing profile", profile.name);
        const browser = spawn(process.execPath, ["tests/compatibility/run.mjs", profile.query ? url + "?" + profile.query.join("&") : url,
            "--strict", ...profile.cases.map(id => "--case=" + id),
            ...(profile.name === "image-moves" && process.env.IMAGE_MOVES_REPORT
                ? ["--report=" + process.env.IMAGE_MOVES_REPORT] : [])], {
            env: {...process.env, ...profile.env}, stdio: "inherit",
        });
        const [code] = await once(browser, "exit");
        if (code !== 0) process.exitCode = 1;
        outcomes.push([profile.name,code === 0]);
        await writeProfileResults("publishing", outcomes, false);
    } finally {
        if (server?.pid && server.exitCode === null && server.signalCode === null) {
            const stopped = once(server, "exit");
            server.kill();
            await stopped;
        }
        await rm(root, {recursive: true, force: true});
    }
}
await writeProfileResults("publishing", outcomes, true);
