// Run from the repository root against a trusted project. No writes to the project.
import { editorDist } from "./project-service.mjs";
import {digest,projectHash,publisherVersion,reusable} from "./publisher-cache.mjs";
import {spawn} from "node:child_process";
import {createInterface} from "node:readline";
import {once} from "node:events";
import {mkdir,readFile,writeFile} from "node:fs/promises";
import {resolve,basename} from "node:path";
import {createHash} from "node:crypto";
import assert from "node:assert/strict";

const [root,output,...documents] = process.argv.slice(2);
assert(documents.length && output && root, "Expected PROJECT OUTPUT MANUAL [MANUAL…] (manuals relative to PROJECT)");
const modes = (process.env.PUBLISHERS ?? "asciidoctor,typst").split(",");
const suffix = process.platform === "win32" ? ".exe" : "";
const exe = process.env.EDITOR_PROJECT_SERVICE ?? "service/target/debug/asciidoc-project" + suffix;
const adapter = resolve(process.env.TYPST_ADAPTER ?? "publishers/typst/target/release/asciidoc-typst" + suffix);
const queue = [];
const project = await projectHash(root,output);
for (const mode of modes) {
    assert(["typst","asciidoctor"].includes(mode));
    const engine = mode === "typst" ? await digest(adapter) : publisherVersion();
    for (const file of documents) {
        const name = resolve(output,basename(file)+"."+mode);
        const signature = JSON.stringify([file,mode,project,engine]);
        if (await reusable(name,signature)) console.log(file,mode,"cached");
        else queue.push({file,mode,name,signature});
    }
}
assert(new Set(documents.map(d=>basename(d))).size === documents.length,"Use distinct manual names");
await mkdir(output,{recursive:true});
let failed = false;

async function worker() {
    const args = ["--port","0","--read-only","--project-root",root,"--document",documents[0],
        "--dist",editorDist,"--discover"];
    if (modes.includes("typst")) args.push("--typst-adapter",adapter);
    const child = spawn(exe,args,{stdio:["ignore","pipe","inherit"]});
    const exit = once(child,"exit");
    try {
        const [line] = await Promise.race([once(createInterface({input:child.stdout}),"line"),
            exit.then(()=>{throw Error("Project service exited before startup");})]);
        const base = new URL(line.split(" ").at(-1));
        while (queue.length) {
            const {file,mode,name,signature} = queue.shift();
            const source = await readFile(resolve(root,file),"utf8");
            const sha256 = createHash("sha256").update(source).digest("hex");
            const endpoint = mode === "typst" ? "api/typst-preview" : "api/pdf-preview";
            const body = JSON.stringify({source,projectDocument:file});
            const start = performance.now();
            const r = await fetch(new URL(endpoint,base),{method:"POST",headers:{"Content-Type":"application/json"},body,signal:AbortSignal.timeout(255000)});
            const bytes = Buffer.from(await r.arrayBuffer());
            const seconds = Number(((performance.now()-start)/1000).toFixed(3));
            const valid = r.ok && bytes.subarray(0,5).toString()==="%PDF-" && bytes.subarray(-128).includes("%%EOF");
            const warning = decodeURIComponent(r.headers.get("x-asciidoc-publishing-diagnostics")??"");
            const record = {file,sha256,mode,signature,jobs,pdfHash:createHash("sha256").update(bytes).digest("hex"),seconds,bytes:bytes.length,warning,error:valid?null:bytes.toString("utf8",0,500)};
            if (valid) await writeFile(name+".pdf",bytes);
            else failed = true;
            await writeFile(name+".json", JSON.stringify(record,null,2));
            console.log(file,mode,seconds,valid?bytes.length:record.error,warning.slice(0,140));
        }
    } finally {
        child.kill();
        await exit;
    }
}
const jobs = Number(process.env.PUBLISHER_JOBS ?? 1);
assert(Number.isInteger(jobs) && jobs>0);
await Promise.all(Array.from({length:Math.min(queue.length,jobs)},worker));
if (failed) process.exitCode = 1;
