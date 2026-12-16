// Reconcile the complete inventory with strict runs and any targeted reruns.
// The last observed result for an ID wins. Missing results fail the audit.
import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";
import {readFile, writeFile} from "node:fs/promises";
import {fileURLToPath} from "node:url";

const file = name => new URL(name, import.meta.url);
const stories = JSON.parse(await readFile(file("matrix.json"), "utf8"));
const matrix = await readFile(file("../../docs/asciidoc-formatting-coverage.md"), "utf8");
const rows = matrix.split("\n").filter(line => line.startsWith("| ") && !/^\| (Writer story|---)/.test(line));
assert.equal(stories.length, rows.length, "each matrix row needs a named workflow group");
const inventory = (script, ...args) => execFileSync(process.execPath, [fileURLToPath(file(script)), ...args, "--list"], {
    encoding: "utf8", env: {
        ...process.env, PDF_TABLE_TEMPLATE: "primary", PDF_SECOND_TEMPLATE: "secondary",
        PDF_RUNNING_TEMPLATE_FILE: "running-fields-theme.yml",
        PDF_INVALID_TEMPLATE: "invalid", PDF_INVALID_TEMPLATE_FILE: "invalid.yml",
        PDF_GEOMETRY_PYTHON: "yes", VERIFY_MATH_PDF: "1",
    },
}).trim().split("\n");
const cases = inventory("run.mjs","http://127.0.0.1/?pdf-preview&writer-templates");
const projects = inventory("project-profiles.mjs").map(id => "project/" + id);
const profiles = inventory("publishing-profiles.mjs").map(id => "publishing/" + id);
const available = new Set([...cases, ...projects, ...profiles, "diagram/sequence", "diagram/graphviz"]);
assert.equal(available.size, cases.length + projects.length + profiles.length + 2, "Duplicate workflow ID");
assert.equal(new Set(stories.map(s => s.story)).size, rows.length, "Duplicate matrix story");
const assigned = new Set();
for (const [index, {story, cases}] of stories.entries()) {
    assert(rows[index].includes(" · " + (index + 1) + ".**"), "Missing row number for " + story);
    assert(cases.length && new Set(cases).size === cases.length, "Empty or duplicate checks for " + story);
    for (const id of cases) {
        assert(available.has(id), "No workflow registered for " + id);
        assigned.add(id);
    }
}
for (const id of available) assert(assigned.has(id), "Assign a writer story to " + id);
console.log(stories.length, "writer stories,", cases.length, "editor cases,", projects.length, "project scenarios,",
    profiles.length, "publishing profiles and 2 diagram families");
const report = process.argv.find(arg => arg.startsWith("--html="))?.slice(7);
const args = process.argv.slice(2).filter(arg => !arg.startsWith("--html="));
if (args.includes("--inventory")) process.exit(0);
assert(args.length, "Supply the JSON reports from the browser runs, earliest first.");
const results = new Map();
for (const path of args) {
    const data = JSON.parse(await readFile(path, "utf8"));
    assert(data.complete === true, "Incomplete browser run in " + path);
    const seen = new Set();
    const record = (id, result) => {
        assert(available.has(id), "Unknown workflow " + id + " in " + path);
        assert(data.checks ? id.startsWith(data.profile + "/") : cases.includes(id),
            "Wrong profile for " + id + " in " + path);
        assert(!seen.has(id), "Duplicate workflow " + id + " in " + path);
        seen.add(id);
        results.set(id, result);
    };
    if (data.checks) {
        for (const {id, outcome} of data.checks) record(id, outcome);
    } else {
        // Standalone runs omit publishing assertions even for some shared IDs.
        const flags = new URL(data.profile).searchParams;
        assert(flags.has("pdf-preview"), "Expected the publishing editor in " + path);
        for (const item of data.imports) {
            const failed = ["preview","noOp","edit","reopened"].find(key => item[key] !== "pass");
            record(item.id, item.error || (failed ? failed + " failed or missing" : "pass"));
        }
        for (const {id, outcome} of [...data.toolbar,...data.canvas]) record(id, outcome);
    }
}
const missing = id => results.get(id) !== "pass";
for (const {story, cases} of stories) {
    const problems = cases.filter(missing);
    console.log(problems.length ? "FAIL" : "PASS", story, "(" + (cases.length - problems.length) + "/" + cases.length + ")");
}
const problems = [...available].filter(missing);
if (report) {
    const {coverageHtml} = await import("./coverage-report.mjs");
    await writeFile(report, coverageHtml(stories, results, args.length));
}
if (problems.length) {
    for (const id of problems) console.error(id, results.get(id) ?? "missing result");
    process.exitCode = 1;
}
