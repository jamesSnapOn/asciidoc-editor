// Run the core browser checks: the ones that need only Node.js, Chrome,
// Playwright and this repository's own builds.
//
//   node tests/compatibility/core.mjs
//
// Checks that need other tools (Asciidoctor PDF, Poppler, Python with pypdf,
// ffmpeg, diagram or math gems) skip themselves and say what they need.
// Set those tools up as described in docs/asciidoc-compatibility.md to run them.
import {spawn} from "node:child_process";
import {once} from "node:events";
import {existsSync} from "node:fs";
import {mkdir, readFile} from "node:fs/promises";
import {createServer} from "node:http";
import {createRequire} from "node:module";
import {extname, join, normalize, resolve, sep} from "node:path";
import {fileURLToPath} from "node:url";
import {editorDist, projectService} from "./project-service.mjs";

const repository = fileURLToPath(new URL("../../", import.meta.url));
const here = name => fileURLToPath(new URL(name, import.meta.url));

// Find Playwright: PLAYWRIGHT_MODULE, then this repository, then target/compatibility-tools.
function findPlaywright() {
    if (process.env.PLAYWRIGHT_MODULE) return existsSync(process.env.PLAYWRIGHT_MODULE) ? process.env.PLAYWRIGHT_MODULE : null;
    try {
        createRequire(join(repository, "package.json")).resolve("playwright");
        return "";
    } catch {}
    const isolated = join(repository, "target/compatibility-tools/node_modules/playwright/index.mjs");
    return existsSync(isolated) ? isolated : null;
}

const problems = [];
const playwright = findPlaywright();
if (playwright === null) problems.push(
    "Playwright was not found. Run: npm install --prefix target/compatibility-tools playwright\n"
    + "  Or set PLAYWRIGHT_MODULE to the full path of node_modules/playwright/index.mjs.");
if (!existsSync(join(editorDist, "index.html"))) problems.push(
    `There is no web build in ${editorDist}. Build the editor first (see docs/development.md),\n`
    + "  or set EDITOR_DIST to the folder that contains index.html.");
if (!existsSync(projectService)) problems.push(
    `The project service is not built at ${projectService}. Run:\n`
    + "  cargo build --manifest-path service/Cargo.toml --locked -j 1");
if (problems.length) {
    for (const problem of problems) console.error(problem);
    process.exit(2);
}

// Serve the web build the way Trunk would, on a free local port.
const types = {".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css",
    ".wasm": "application/wasm", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png",
    ".jpg": "image/jpeg", ".ico": "image/x-icon", ".tsv": "text/tab-separated-values", ".woff2": "font/woff2",
    ".ttf": "font/ttf", ".txt": "text/plain"};
const server = createServer(async (request, response) => {
    let path = decodeURIComponent(new URL(request.url, "http://localhost").pathname);
    if (path.endsWith("/")) path += "index.html";
    const file = normalize(join(editorDist, path));
    if (!file.startsWith(editorDist + sep)) return response.writeHead(403).end();
    try {
        const body = await readFile(file);
        response.writeHead(200, {"content-type": types[extname(file).toLowerCase()] ?? "application/octet-stream"});
        response.end(body);
    } catch {
        response.writeHead(404).end();
    }
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const url = `http://127.0.0.1:${server.address().port}/`;

const env = {...process.env, EDITOR_DIST: editorDist, EDITOR_PROJECT_SERVICE: projectService};
if (playwright) env.PLAYWRIGHT_MODULE = playwright;
const reports = resolve(repository, "target/core");
await mkdir(reports, {recursive: true});

const checks = [
    ["Writer matrix inventory", "check-matrix.mjs", ["--inventory"]],
    ["Standalone fixtures", "run.mjs", [url, "--strict", `--report=${join(reports, "editor.json")}`]],
    ["Project workflows", "project-profiles.mjs", [`--report=${join(reports, "projects.json")}`]],
    ["Browser folder", "browser-folder-workflows.mjs", [`--url=${url}`]],
    ["Hosted project", "hosted-project-workflows.mjs", [`--url=${url}`]],
    ["Local project", "local-project-workflows.mjs", [`--url=${url}`]],
    ["Preferences", "preferences-workflows.mjs", [`--url=${url}`]],
    ["Workspace", "workspace-workflows.mjs", [`--url=${url}`]],
    ["Start screen", "start-screen-workflows.mjs", [`--url=${url}`]],
    ["Start screen of the project service", "project-launcher-workflows.mjs", []],
    ["Versions", "versions-workflows.mjs", []],
    ["Mac web view", "mac-webview-workflows.mjs", []],
];
const only = process.argv.slice(2);
const results = [];
try {
    for (const [name, script, args, missing] of checks) {
        if (only.length && !only.some(word => name.toLowerCase().includes(word.toLowerCase()))) continue;
        if (missing) {
            console.log(`\n=== ${name}: skipped (${missing})`);
            results.push([name, "SKIP"]);
            continue;
        }
        console.log(`\n=== ${name}`);
        let output = "";
        const child = spawn(process.execPath, [here(script), ...args], {cwd: repository, env, stdio: ["ignore", "pipe", "inherit"]});
        child.stdout.on("data", chunk => {
            output += chunk;
            process.stdout.write(chunk);
        });
        const [code] = await once(child, "exit");
        const skipped = [...new Set(output.match(/^Skipped .*$/gm) ?? [])];
        results.push([name, code === 0 ? "PASS" : "FAIL", skipped]);
    }
} finally {
    server.close();
}

console.log("\nCore browser checks");
for (const [name, outcome, skipped = []] of results) {
    console.log(`  ${outcome.padEnd(4)}  ${name}`);
    for (const line of skipped) console.log(`        ${line}`);
}
const failed = results.filter(([, outcome]) => outcome === "FAIL").length;
console.log(failed ? `${failed} of ${results.length} failed.` : "No failures.");
process.exit(failed ? 1 : 0);
