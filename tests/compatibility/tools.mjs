import {spawnSync} from "node:child_process";
import {basename} from "node:path";

// True when the command starts. Optional tools are named in docs/asciidoc-compatibility.md.
export function available(command, args = ["-version"]) {
    return Boolean(command) && !spawnSync(command, args, {stdio: "ignore"}).error;
}

// End an optional suite without failing when a tool it needs is missing.
export function skipSuite(script, needs) {
    console.log(`Skipped ${basename(script)}: needs ${needs}.`);
    process.exit(0);
}

// True when the Ruby that runs the publisher can load the gem, for example
// rouge or asciidoctor-diagram. Uses the same gem folder as the publisher.
export async function hasGem(name) {
    const {publisherCommand} = await import("./project-service.mjs");
    if (!publisherCommand) return false;
    const result = spawnSync("ruby", ["-e", `gem ${JSON.stringify(name)}`], {stdio: "ignore", env: publisherCommand.env});
    return !result.error && result.status === 0;
}
