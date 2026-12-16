// Hash project content once per run. Includes, images, fonts and themes can
// change a PDF even when the opening document is unchanged.
import {createHash} from "node:crypto";
import {createReadStream} from "node:fs";
import {readFile,readdir,stat} from "node:fs/promises";
import {join,resolve,relative} from "node:path";
import {spawnSync} from "node:child_process";

export async function digest(path) {
    const hash = createHash("sha256");
    for await (const chunk of createReadStream(path)) hash.update(chunk);
    return hash.digest("hex");
}

export async function projectHash(folder,output) {
    const root = resolve(folder);
    const hash = createHash("sha256");
    if (root === resolve(output)) throw Error("Store the comparison outside the project.");
    async function visit(dir) {
        const entries = await readdir(dir,{withFileTypes:true});
        for (const entry of entries.sort((a,b)=>a.name < b.name ? -1 : 1)) {
            const path = join(dir,entry.name);
            if (entry.name === ".git" || path === resolve(output) || entry.name === ".DS_Store") continue;
            if (entry.isDirectory()) await visit(path);
            if (entry.isFile()) hash.update(JSON.stringify([relative(root,path), await digest(path)]));
        }
    }
    await visit(root);
    return hash.digest("hex");
}

export function publisherVersion() {
    const cmd = "asciidoctor-pdf";
    let result = spawnSync(cmd,["--version"],{encoding:"utf8"});
    if (result.error?.code === "ENOENT") {
        const gems = resolve("target/pdf-gems");
        result = spawnSync("ruby",[join(gems,"bin",cmd),"--version"],{
            encoding:"utf8",env:{...process.env,GEM_HOME:gems,GEM_PATH:gems}
        });
    }
    if (result.status !== 0) throw Error(result.stderr || "Cannot identify Asciidoctor PDF");
    return result.stdout.trim().split("\n")[0];
}

export async function reusable(name,signature) {
    try {
        const prior = JSON.parse(await readFile(name+".json","utf8"));
        return !prior.error && prior.signature === signature &&
            (await stat(name+".pdf")).size === prior.bytes && prior.pdfHash === await digest(name+".pdf");
    } catch (e) {
        if (e.code === "ENOENT" || e instanceof SyntaxError) return false;
        throw e;
    }
}
