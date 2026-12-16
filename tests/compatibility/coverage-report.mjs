// A portable review copy. Embed only the public catalog and pass/fail states,
// never fixture contents, project filenames, browser traces or server URLs.
export function coverageHtml(stories, results, runs) {
    const escape = value => value.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
    const status = id => !results.has(id) ? "Missing" : results.get(id) === "pass" ? "Passed" : "Failed";
    const ids = [...new Set(stories.flatMap(s => s.cases))];
    const passes = id => status(id) === "Passed";
    const passing = stories.filter(s => s.cases.every(passes)).length;
    const rows = stories.map(({story, cases}, index) => {
        const good = cases.filter(passes).length;
        const items = cases.map(id => {
            const name = id.replace(/[-_]+/g, " ").replaceAll("/", " · ");
            return `<li class="${status(id)}"><span>${escape(name)}</span><b>${status(id)}</b></li>`;
        });
        return `<details ${good < cases.length ? "open" : ""}>
            <summary><small>${String(index + 1).padStart(2, "0")}</small>${escape(story)}
            <b class="${good === cases.length ? "Passed" : "Failed"}">${good} / ${cases.length}</b></summary>
            <ul>${items.join("")}</ul></details>`;
    });
    const count = prefix => ids.filter(id => id.startsWith(prefix + "/")).length;
    const editor = ids.length - count("project") - count("publishing") - count("diagram");
    return `<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>Rich text workflow coverage</title>
<style>
*{box-sizing:border-box}body{margin:auto;padding:3rem 5%;max-width:1060px;background:#fcfcfa;color:#192838;font:16px/1.5 system-ui}
header{border-top:5px solid #126b60;padding-top:1.6rem}small{font:600 .85rem ui-monospace,monospace;color:#4e616d}
h1{font-size:clamp(2rem,4vw,3rem);line-height:1.12;letter-spacing:-.04em;margin:.55em 0}
p{max-width:78ch;margin:.7rem 0;color:#465963}strong{color:#163d46}
nav{display:flex;align-items:center;gap:1em;padding:1.2rem 0;background:#fcfcfa;position:sticky;top:0;border-bottom:1px solid #aebfc2}
input{flex:1;min-width:0;padding:.65rem .85rem;border:1px solid #82949e;border-radius:6px;color:inherit;font:inherit}
summary,li{display:flex;align-items:baseline;gap:1rem}details{border-bottom:1px solid #d5dddd}
summary{cursor:pointer;padding:1em .2em;font-weight:600;list-style:none}summary:hover,summary:focus-visible{background:#edf5f2}
summary:before{content:"+";color:#096450}details[open] summary:before{content:"−"}
summary::-webkit-details-marker{display:none}b{margin-left:auto;white-space:nowrap;font-size:.88rem;font-variant-numeric:tabular-nums}
.Passed b,b.Passed{color:#09634b}.Failed b,b.Failed,.Missing b{color:#a5361e}
ul{margin:0 0 1em;padding:.5rem 1rem .5rem 3rem;background:#f1f5f4}
li{padding:.32rem 0;font-size:.94rem}li span:first-letter{text-transform:uppercase}
[hidden]{display:none}
</style>
<header><small>ASCIIDOC EDITOR &nbsp; / &nbsp; DESKTOP &nbsp; / &nbsp; SOURCE HIDDEN</small>
<h1>Rich text workflow coverage</h1>
<p><strong>${passing} of ${stories.length} writer stories passed</strong> · ${ids.filter(passes).length} of ${ids.length} distinct checks passed</p>
<p>${editor} editor cases, ${count("project")} project scenarios, ${count("publishing")} publishing profiles and ${count("diagram")} diagram families.</p>
<p>Expand a story to review its checks. Some checks belong to several stories. The latest result for each check is shown across ${runs} run reports, including any retests. Results apply to the listed actions and configured profiles.</p></header>
<nav><input type="search" aria-label="Filter stories and checks" placeholder="Find a story or check, e.g. caption"><output aria-live="polite"></output></nav>
<main>${rows.join("")}</main>
<script>
const input=document.querySelector("input"), rows=Array.from(document.querySelectorAll("details"));
function filter(){
    const term=input.value.trim().toLowerCase().replace(/[-_]+/g," ");
    let visible=0;
    for(const row of rows){
        row.hidden=!row.textContent.toLowerCase().includes(term);
        if(!row.hidden) visible++;
    }
    document.querySelector("output").textContent=visible+" of "+rows.length+" stories";
}
input.addEventListener("input",filter);
filter();
</script></html>`;
}
