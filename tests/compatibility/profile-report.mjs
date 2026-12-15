import {writeFile} from "node:fs/promises";

// A profile only qualifies after its strict browser process has finished,
// including teardown and the guard that watches Source in new tabs.
const report = process.argv.find(arg => arg.startsWith("--report="))?.slice(9);
export const requested = process.argv.slice(2).filter(arg => !arg.startsWith("--report="));

export async function writeProfileResults(profile, outcomes, complete) {
    if (!report) return;
    await writeFile(report, JSON.stringify({
        profile,
        checks: outcomes.map(([id, passed]) => ({id: profile + "/" + id, outcome: passed ? "pass" : "failed"})),
        complete,
    }, null, 2) + "\n");
}
