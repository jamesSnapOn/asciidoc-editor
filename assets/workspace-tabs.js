// One desktop workspace, one WASM runtime. A mounted editor owns its canvas,
// selection, undo stack, pending saves and source. Switching never reloads it.
(() => {
    const tabs = [];
    let active, serial = 0;
    const t = (en, sv) => document.documentElement.lang === "sv" ? sv : en;
    const strip = document.createElement("div");
    strip.className = "document-tabs";
    strip.role = "tablist";

    function update() {
        strip.hidden = tabs.length < 2;
        strip.setAttribute("aria-label", t("Open files", "Öppna filer"));
        for (const tab of tabs) {
            const {bar, button, close, host} = tab;
            const name = bar.dataset.tabName;
            const path = bar.dataset.tabPath || name;
            const dirty = bar.dataset.tabModified === "true";
            host.hidden = active !== tab;
            button.tabIndex = host.hidden ? -1 : 0;
            button.setAttribute("aria-selected", String(!host.hidden));
            button.dataset.modified = dirty;
            button.title = path + (dirty ? t(" · Unsaved changes", " · Osparade ändringar") : "");
            const label = tabs.some(other => other !== tab && other.bar.dataset.tabName === name) ? path : name;
            if (button.textContent !== label) button.textContent = label;
            close.disabled = bar.dataset.tabSaving === "true";
            close.title = t("Close ", "Stäng ") + name;
            close.setAttribute("aria-label", close.title);
            if (!host.hidden) document.title = name + " — AsciiDoc Editor";
        }
    }

    function activate(tab, anchor = "") {
        // Preserve the last editing target while focus moves across the strip.
        if (active && active !== tab && document.activeElement?.tagName === "IFRAME") {
            active.lastFocus = document.activeElement;
        }
        active = tab;
        tab.host.prepend(strip);
        update();
        tab.button.scrollIntoView({block:"nearest", inline:"nearest"});
        // Sync cookies for the editors that were inactive during preference changes.
        window.dispatchEvent(new Event("focus"));
        if (tab.lastFocus?.isConnected) tab.lastFocus.focus({preventScroll:true});
        if (anchor) {
            const canvas = tab.host.querySelector(".preview iframe")?.contentDocument;
            let id = anchor.slice(1);
            try { id = decodeURIComponent(id); } catch { /* literal percent sign */ }
            canvas?.getElementById(id)?.scrollIntoView();
        }
    }

    function closeTab(tab) {
        if (tabs.length < 2 || tab.close.disabled) return;
        if (tab.bar.dataset.tabModified === "true" && !confirm(t(
            "Close “" + tab.bar.dataset.tabName + "” without saving your changes?",
            "Stäng ”" + tab.bar.dataset.tabName + "” utan att spara ändringarna?"))) return;
        const index = tabs.indexOf(tab);
        tabs.splice(index, 1);
        if (active === tab) activate(tabs[Math.max(0, index - 1)]);
        tab.observer.disconnect();
        tab.item.remove();
        tab.editor.destroy();
        tab.editor.free();
        tab.host.remove();
        if (tab.folder && !tabs.some(other => other.folder === tab.folder))
            window.adeReleaseFolder?.(tab.folder);
        update();
    }

    function addTab(host, editor, bar, folder) {
        const item = document.createElement("div");
        const button = document.createElement("button");
        button.role = "tab";
        button.setAttribute("aria-controls", host.id);
        const close = document.createElement("button");
        close.className = "close-tab";
        close.textContent = "×";
        const observer = new MutationObserver(update);
        const tab = {host, editor, bar, folder, item, button, close, observer};
        host.addEventListener("focusin", event => {
            if (!strip.contains(event.target)) tab.lastFocus = event.target;
        });
        button.onclick = () => activate(tab);
        close.onclick = () => closeTab(tab);
        button.onkeydown = event => {
            const i = tabs.indexOf(tab);
            if (event.key === "Delete") return closeTab(tab);
            const next = {ArrowLeft:i-1, ArrowRight:i+1, Home:0, End:tabs.length-1}[event.key];
            if (next === undefined) return;
            event.preventDefault();
            activate(tabs[(next + tabs.length) % tabs.length]);
            active.button.focus();
        };
        item.append(button, close);
        strip.append(item);
        tabs.push(tab);
        observer.observe(bar, {attributes:true, attributeFilter:["data-tab-modified","data-tab-saving","data-tab-name","data-tab-path"]});
        activate(tab);
    }

    // A reference can use a different relative path from the previous visit.
    // Reuse a matching open document even when its backing store is offline.
    function requestedPath(params) {
        if (params.has("folder")) return params.get("file");
        if (!params.has("from") || !params.has("include")) return null;
        const path = params.get("from").split("/").slice(0, -1);
        for (const part of params.get("include").split("/")) {
            if (part === "..") {
                if (!path.length) return null;
                path.pop();
            } else if (part && part !== ".") path.push(part);
        }
        return path.join("/");
    }

    async function open(href, name, text, isNew = false) {
        const url = new URL(href, location.href);
        if (url.origin !== location.origin) return;
        const folder = url.searchParams.get("folder");
        const requested = !name && requestedPath(url.searchParams);
        const match = requested && tabs.find(tab => tab.folder === folder && tab.bar.dataset.tabPath === requested);
        if (match) return activate(match, url.hash);
        const host = document.createElement("div");
        host.id = "editor-" + (++serial);
        host.setAttribute("data-asciidoc-desktop", "");
        host.dataset.workspaceScope = folder || "service";
        host.hidden = true;
        document.body.append(host);
        let editor;
        try {
            editor = await window.wasmBindings.mountWorkspaceTab(host, url.href, name, text, isNew);
            const bar = host.querySelector(".workspace-bar");
            const path = bar.dataset.tabPath;
            // Also check the canonical adapter path after concurrent opens.
            const existing = path && tabs.find(tab => tab.folder === folder && tab.bar.dataset.tabPath === path);
            if (existing) {
                editor.destroy();
                editor.free();
                host.remove();
                activate(existing, url.hash);
                return;
            }
            addTab(host, editor, bar, folder);
        } catch (error) {
            host.remove();
            const reason = t("Could not open this document. ", "Det gick inte att öppna dokumentet. ") + error;
            if (active) alert(reason);
            else document.body.textContent = reason;
        }
    }

    // Record iframe focus before a pointer interaction moves it to the tab bar.
    strip.addEventListener("pointerdown", () => {
        if (document.activeElement?.tagName === "IFRAME") active.lastFocus = document.activeElement;
    });
    window.adeOpenDocument = href => open(href);
    window.adeOpenFile = (name, text, isNew) => open(location.href, name, text, isNew);
    document.addEventListener("click", event => {
        const link = event.target.closest("a[data-open-document]");
        if (!link || !active) return;
        active.lastFocus = link;
        event.preventDefault();
        open(link.href);
    });
    new MutationObserver(update).observe(document.documentElement, {attributes:true, attributeFilter:["lang"]});
    window.addEventListener("beforeunload", event => {
        if (tabs.some(tab => tab.bar.dataset.tabModified === "true" || tab.bar.dataset.tabSaving === "true")) {
            event.preventDefault();
            event.returnValue = true;
        }
    });
    window.addEventListener("TrunkApplicationStarted", () => open(location.href), {once:true});
})();
