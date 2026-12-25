// Each case creates its own temporary publisher, project and isolated browser.
// Run one case at a time, even on machines with many CPU cores.
import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {once} from "node:events";
import {fileURLToPath} from "node:url";

const projects = {
    "project-content": ["", "font-tasks"],
    "publication-context": [""],
    "root-project-save": [""],
    "comment-project": [""],
    "include-file-picker": ["", "inspect", "attribute", "attribute inspect", "read-only"],
    "include-heading-nesting": ["", "opaque"],
    "include-indentation": ["", "fixed"],
    "include-line-picker": ["", "new", "opaque"],
    "include-listing": ["", "literal", "mixed", "mixed literal", "mixed repeated", "ambiguous", "program", "insert", "insert literal"],
    "include-optional": ["", "required", "inherited"],
    "include-tag-picker": [""],
    "included-block-insertion": ["", "excerpt"],
    "included-callout": ["", "excerpt"],
    "included-paragraph-deletion": ["", "excerpt", "linked", "sole"],
    "included-paragraph-duplicate": ["", "anchored", "filtered"],
    "included-paragraph-move": ["", "excerpt", "filtered"],
    "included-section-deletion": [""],
    "included-section-move": ["", "repeat", "excerpt", "filtered", "nested", "collision", "generated"],
    "legacy-included-heading": ["", "implicit", "implicit lines", "repeat", "modern repeat", "modern", "modern symmetric"],
    "project-cover": ["", "page-art"],
    "project-files": ["", "read-only"],
    "project-image": ["", "read-only", "direct-root", "scoped", "inline", "new-draft", "settings-folder"],
    "project-link": [""],
    "project-media": [""],
};
if (process.env.VERIFY_MATH_PDF === "1") projects["project-content"].push("math");
import {requested, writeProfileResults} from "./profile-report.mjs";
const cases = Object.entries(projects).flatMap(([name, variants]) => variants.map(variant => ({
    id: [name, ...variant.split(" ").filter(Boolean)].join("/"),
    file: name === "project-content" ? name : name + "-workflows",
    args: variant.split(" ").filter(Boolean).map(option => "--" + option),
})));
if (requested.includes("--list")) {
    console.log(cases.map(c => c.id).join("\n"));
    process.exit(0);
}
assert(requested.every(id => cases.some(c => c.id === id)), "Unknown project workflow. See --list.");
const selected = cases.filter(c => !requested.length || requested.includes(c.id));
const failures = [];
const outcomes = [];
for (const {id, file, args} of selected) {
    console.log("Checking", id);
    const child = spawn(process.execPath, [fileURLToPath(new URL(file + ".mjs", import.meta.url)), ...args],
        {stdio: "inherit"});
    const [code] = await once(child, "exit");
    if (code !== 0) failures.push(id);
    outcomes.push([id,code === 0]);
    await writeProfileResults("project", outcomes, outcomes.length === selected.length);
    console.log(code === 0 ? "Passed" : "Failed", id);
}
console.log("Passed", selected.length - failures.length, "of", selected.length, "project workflows");
if (failures.length) {
    console.error("Failed project workflows", failures.join(" "));
    process.exitCode = 1;
}
