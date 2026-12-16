// Use the same WebAssembly and bindings in WebView2 and in the standalone file.
// Loading a sibling module from a file URL would require a local web server.
async function unpack(id) {
    const node = document.getElementById(id);
    const bytes = atob(node.textContent);
    node.remove();
    const data = new Uint8Array(bytes.length);
    for (let i = 0; i < bytes.length; i++) data[i] = bytes.charCodeAt(i);
    const stream = new Blob([data]).stream().pipeThrough(new DecompressionStream("gzip"));
    return new Response(stream).arrayBuffer();
}

const startup = document.getElementById("startup");
let swedish = false;
try {
    swedish = localStorage.getItem("ade_language") === "sv";
    const theme = localStorage.getItem("ade_theme");
    if (theme === "dark" || (theme !== "light" && matchMedia("(prefers-color-scheme: dark)").matches)) {
        startup.classList.add("dark");
    }
} catch {
    // The browser may disable local storage for standalone files.
}
if (swedish) {
    document.documentElement.lang = "sv";
    document.title = "Öppnar AsciiDoc Editor";
    startup.querySelector("p").textContent = "Öppnar redigeraren…";
}
try {
    const moduleUrl = URL.createObjectURL(new Blob([await unpack("bindings")], { type: "text/javascript" }));
    try {
        const { default: init } = await import(moduleUrl);
        await init({ module_or_path: await unpack("engine") });
    } finally {
        URL.revokeObjectURL(moduleUrl);
    }

    // Desktop startup recovers a draft asynchronously. Only signal success
    // after the writer can see the first rendered document.
    const deadline = performance.now() + 30000;
    while (!document.querySelector(".preview > iframe")?.contentDocument
            ?.querySelector("#content[data-editor-rendered]")) {
        if (performance.now() > deadline) throw new Error("No document canvas");
        await new Promise(resolve => setTimeout(resolve, 50));
    }
    startup.remove();
    const updateTitle = () => {
        document.title = document.documentElement.lang === "sv"
            ? "AsciiDoc Editor - Utvärdering" : "AsciiDoc Editor - Writer Review";
    };
    updateTitle();
    new MutationObserver(updateTitle).observe(document.documentElement, { attributeFilter: ["lang"] });
} catch (error) {
    console.error(error);
    document.title = swedish ? "AsciiDoc Editor - Startfel" : "AsciiDoc Editor - Could not start";
    startup.querySelector("p").textContent = swedish
        ? "Det gick inte att öppna redigeraren. Beskriv vad som hände för den som skickade filen. Bifoga en skärmbild."
        : "The editor couldn’t open. Please tell the person who sent you this copy what happened and include a screenshot.";
}
