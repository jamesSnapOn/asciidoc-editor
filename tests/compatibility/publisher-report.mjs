// Read the saved PDFs directly. No project service or publisher is needed.
import {execFileSync} from "node:child_process";
import {readFile,readdir,writeFile,mkdir} from "node:fs/promises";
import {join,resolve} from "node:path";
import {reusable} from "./publisher-cache.mjs";
import assert from "node:assert/strict";

const [path="pdf-comparison",...samples]=process.argv.slice(2);
const dir=resolve(path,"manuals");
const html=s=>String(s).replaceAll("&","&amp;").replaceAll("<","&lt;").replaceAll(">","&gt;").replaceAll('"',"&quot;");
const run=(exe,...args)=>execFileSync(exe,args,{encoding:"utf8",maxBuffer:32*1024*1024});
const flatten=items=>items.flatMap(item=>[item,...flatten(item.kids)]);
const key=s=>s.normalize("NFKC").toLowerCase().replace(/^\s*\d+(\.\d+)*\.?\s+/,"").replace(/\s+/g," ").trim();
const tokens=s=>s.normalize("NFKC").toLowerCase().match(/[\p{L}\d]+/gu)??[];
async function inspect(stem,mode){
    const name=stem+"."+mode;
    const record=JSON.parse(await readFile(join(dir,name+".json"),"utf8"));
    assert(await reusable(join(dir,name),record.signature),"Missing, invalid or changed PDF: "+name);
    const file=join(dir,name+".pdf");
    const outlines=flatten(JSON.parse(run("qpdf","--json","--json-key=outlines",file)).outlines);
    const pages=Number(run("qpdf","--show-npages",file));
    const text=run("pdftotext","-layout",file,"-").split("\f");
    const markers=text.flatMap((s,i)=>[...new Set(s.match(/<<<|\{_[\w-]+\}|include::|image::/g)??[])].map(m=>({page:i+1,m})));
    const paper=run("pdfinfo",file).match(/^Page size:\s+(.+)$/m)?.[1];
    return {record,file,href:"manuals/"+encodeURIComponent(name+".pdf"),pages,paper,markers,
        titles:outlines.map(o=>({title:o.title,page:o.destpageposfrom1})),words:new Set(tokens(text.join(" ")))};
}
const rows=[];
for(const name of (await readdir(dir)).filter(n=>n.endsWith(".asciidoctor.json")).sort()){
    const stem=name.slice(0,-".asciidoctor.json".length);
    const a=await inspect(stem,"asciidoctor"), t=await inspect(stem,"typst");
    assert.equal(a.record.sha256,t.record.sha256);
    assert.equal(JSON.parse(a.record.signature)[2],JSON.parse(t.record.signature)[2],"Different project snapshots");
    const remaining=t.titles.slice();
    const headings=a.titles.filter(h=>h.page!==1 || remaining.some(o=>key(o.title)===key(h.title)))
        .filter(h=>key(h.title)!=="table of contents").map(h=>{
            const index=remaining.findIndex(o=>key(o.title)===key(h.title));
            return {title:h.title,original:h.page,draft:index<0?null:remaining.splice(index,1)[0].page};
        });
    const moved=headings.filter(h=>h.draft && h.original!==h.draft).length;
    const missing=headings.filter(h=>!h.draft).length;
    const absent=[...a.words].filter(w=>!t.words.has(w));
    const leaks=t.markers.filter(item=>!a.markers.some(orig=>orig.m===item.m));
    rows.push({stem,a,t,headings,moved,missing,extra:remaining,absent,leaks});
}
assert(rows.length,"No PDF pairs found");
const median=values=>{
    const sorted=values.toSorted((a,b)=>a-b);
    return (sorted[Math.floor((values.length-1)/2)]+sorted[Math.floor(values.length/2)])/2;
};
const sum=fn=>rows.reduce((n,r)=>n+fn(r),0);
const stats={
    pairs:rows.length,
    baselineMedian:median(rows.map(r=>r.a.record.seconds)),draftMedian:median(rows.map(r=>r.t.record.seconds)),
    faster:sum(r=>r.t.record.seconds<r.a.record.seconds),
    originalPages:sum(r=>r.a.pages),draftPages:sum(r=>r.t.pages),
    samePages:sum(r=>r.a.pages===r.t.pages),headings:sum(r=>r.headings.length),
    moved:sum(r=>r.moved),missing:sum(r=>r.missing),extra:sum(r=>r.extra.length),
    markers:sum(r=>r.leaks.length>0),identicalLocations:sum(r=>r.a.pages===r.t.pages && r.headings.length>0 && !r.moved && !r.missing && !r.extra.length)
};
console.log(stats);
function link(pdf,label,page=1){
    return '<a href="'+pdf.href+'#page='+page+'">'+html(label)+'</a>';
}
function detail(r){
    const {a,t,stem,headings,extra,absent,leaks}=r;
    const table=headings.map(h=>'<tr class="'+(h.original===h.draft?"":"diff")+'"><td>'+html(h.title)+'</td><td>'+
        link(a,h.original,h.original)+'</td><td>'+(h.draft?link(t,h.draft,h.draft):"Unmatched")+'</td></tr>').join("");
    const delta=t.pages-a.pages;
    const warn=[a.record.warning,t.record.warning].filter(Boolean).map(html).join(" ");
    return '<details><summary><span>'+html(stem)+'</span><span>'+a.record.seconds.toFixed(3)+' → '+t.record.seconds.toFixed(3)+' s</span><span>'+
        a.pages+' → '+t.pages+' <b>'+(delta>0?"+":"")+(delta||"")+'</b></span><span>'+r.moved+' / '+(headings.length-r.missing)+
        (leaks.length?" •":"")+'</span></summary><section><p>'+link(a,"Asciidoctor PDF")+' &nbsp; '+link(t,"Typst draft")+'</p><p>'+
        html(a.paper)+' → '+html(t.paper)+'</p>'+(warn?'<p>'+warn+'</p>':"")+
        (leaks.length?'<p>Check possible unprocessed markup on '+leaks.map(l=>link(t,"page "+l.page+" ("+l.m+")",l.page)).join(", ")+'</p>':"")+
        '<p>'+absent.length+' of '+a.words.size+' distinct reference words were absent from the draft text extraction. '+
        html(absent.slice(0,20).join(", "))+'</p>'+(extra.length?'<p>Additional draft bookmarks include '+html(extra.map(e=>e.title).join(", "))+'</p>':"")+
        '<table><thead><tr><th>Section</th><th>Asciidoctor</th><th>Typst</th></tr></thead><tbody>'+table+'</tbody></table></section></details>';
}
const figures=[];
await mkdir(join(path,"pages"),{recursive:true});
for(const item of samples){
    const [prefix,original,draft,caption]=item.split(":");
    const matches=rows.filter(r=>r.stem.startsWith(prefix));
    assert.equal(matches.length,1,"Specify a unique manual prefix");
    const {a,t}=matches[0];
    const pair=[[a,original],[t,draft]].map(([pdf,num],i)=>{
        assert(Number.isInteger(+num) && +num>0 && +num<=pdf.pages);
        const png="pages/"+figures.length+"-"+i;
        run("pdftoppm","-scale-to","960","-f",num,"-l",num,"-singlefile","-png",pdf.file,join(path,png));
        return '<figure><figcaption>'+link(pdf,(i?"Typst":"Asciidoctor")+" · p. "+num,num)+
            '</figcaption><img loading="lazy" src="'+png+'.png" alt="'+html(caption)+'"></figure>';
    });
    figures.push('<article><h3>'+html(caption)+'</h3><small>'+html(matches[0].stem)+'</small><div class="pair">'+pair.join("")+'</div></article>');
}
const page='<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>PDF publisher comparison</title><style>'+
'body{background:#f4f6f7;color:#213241;margin:36px auto;padding:0 24px;max-width:1120px;font:16px/1.5 system-ui;font-variant-numeric:tabular-nums}h1,h2,h3{letter-spacing:-.03em;margin-bottom:6px}h1{font-size:38px}p{max-width:90ch}a,b{color:#006958}section,article,.metrics,details{background:white;border:1px solid #dfe6e9;border-radius:8px}article,section,.metrics{padding:18px;margin:12px 0}article h3{margin:0}summary,.labels,.metrics,.pair{display:grid;grid-template-columns: minmax(230px,3fr) 1.3fr 1fr 1fr;gap:12px;align-items:center;padding:11px 16px}.metrics{grid-template-columns:repeat(3,1fr);padding:22px}strong{font-size:28px;display:block}.labels,small,figcaption{font-size:14px;color:#4a6171;font-weight:600}.pair{grid-template-columns:1fr 1fr;padding:0;align-items:start}figure{margin:10px 0}img{margin-top:8px;width:100%;border:1px solid #dae2e7}details{margin:3px 0}summary{cursor:pointer;font-size:14px}summary span:first-child{overflow-wrap:anywhere}summary span:first-child:before{content:"＋ ";color:#006958}details[open] summary span:first-child:before{content:"− "}summary:hover,summary:focus{background:#def4ef}section{margin:0;border:0;border-top:1px solid #dfe6e9}table{width:100%;text-align:left;border-collapse:collapse}td,th{padding:5px;border-bottom:1px solid #dfe6e9}.diff{background:#fff5e0}@media(max-width:750px){summary,.labels{grid-template-columns:2fr 1fr 1fr 1fr;padding:8px}.metrics,.pair{grid-template-columns:1fr}}</style>'+
'<main><small>PDF PREVIEW &nbsp; / &nbsp; '+stats.pairs+' MANUALS</small><h1>Asciidoctor PDF and Typst</h1>'+
'<p>Use Typst to review a draft quickly. Check final text, artwork and pagination in Asciidoctor PDF. Typst returned sooner for '+stats.faster+' of '+stats.pairs+' manuals. The draft text check flagged possible markup in '+stats.markers+' manuals.</p>'+
'<div class="metrics"><div><strong>'+stats.baselineMedian.toFixed(3)+' → '+stats.draftMedian.toFixed(3)+' s</strong>Median preview request</div><div><strong>'+
stats.samePages+' / '+stats.pairs+'</strong>Same page count</div><div><strong>'+stats.moved+' / '+(stats.headings-stats.missing)+'</strong>Matched sections that moved</div></div>'+
'<p>Asciidoctor appears first in each pair. The timings cover the local preview request through PDF delivery. Each batch used up to '+rows[0].a.record.jobs+' workers for Asciidoctor and '+rows[0].t.record.jobs+' for Typst. These are individual observations under different machine loads. '+html(process.env.COMPARISON_NOTE??'')+'</p>'+
'<h2>Manuals</h2><p>Expand a row to open either PDF or jump to a section by physical page. Highlighted sections moved. A dot flags possible raw markup found only in the draft.</p>'+
'<div class="labels"><span>Document</span><span>Time</span><span>Pages</span><span>Moved</span></div>'+rows.map(detail).join("")+
'<p>Matching uses bookmark text in reading order, ignoring leading numbers, case and spacing. It omits the cover and English contents bookmark. '+stats.missing+' reference entries and '+stats.extra+' draft entries were unmatched. Text checks use distinct words from Poppler. Hyphenation, fonts and drawing labels can affect the results. Matching counts do not guarantee identical content.</p>'+
(figures.length?'<h2>Selected pages</h2>'+figures.join(""):"")+'</main></html>';
await writeFile(join(path,"index.html"),page);
await writeFile(join(path,"comparison.json"),JSON.stringify({stats,manuals:rows.map(({a,t,...r})=>({...r,asciidoctor:a.pages,typst:t.pages,seconds:[a.record.seconds,t.record.seconds]}))},null,2));
