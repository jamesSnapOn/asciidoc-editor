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
        const onlyDocument = !tabs.some(tab => tab.host !== active.host);
        strip.setAttribute("aria-label", t("Open files", "Öppna filer"));
        for (const tab of tabs) {
            const {bar, button, close, host, owner} = tab;
            const prefix = owner ? t("PDF preview · ", "PDF-förhandsvisning · ") : "";
            const name = prefix + bar.dataset.tabName;
            const path = prefix + (bar.dataset.tabPath || bar.dataset.tabName);
            const dirty = !owner && bar.dataset.tabModified === "true";
            host.hidden = active.host !== host;
            button.tabIndex = active === tab ? 0 : -1;
            button.setAttribute("aria-selected", String(active === tab));
            button.dataset.modified = dirty;
            button.title = path + (dirty ? t(" · Unsaved changes", " · Osparade ändringar") : "");
            const label = tabs.some(other => other.bar !== bar && other.bar.dataset.tabName === bar.dataset.tabName) ? path : name;
            // The visual unsaved dot must not change the accessible filename.
            button.setAttribute("aria-label", label);
            if (button.textContent !== label) button.textContent = label;
            close.hidden = !owner && onlyDocument;
            close.disabled = close.hidden || (!owner && bar.dataset.tabSaving === "true");
            close.title = t("Close ", "Stäng ") + name;
            close.setAttribute("aria-label", close.title);
            if (active === tab) document.title = name + " — AsciiDoc Editor";
        }
    }

    function activate(tab, anchor = "") {
        // Preserve the last editing target while focus moves across the strip.
        if (active && active !== tab && document.activeElement?.tagName === "IFRAME") {
            active.lastFocus = document.activeElement;
        }
        active = tab;
        if (tab.owner && tab.bar.dataset.tabPdf === "background") tab.bar.dispatchEvent(new Event("showpdf"));
        if (tab.preview && tab.bar.dataset.tabPdf === "active") tab.bar.dispatchEvent(new Event("hidepdf"));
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
        if (tab.owner) {
            tab.bar.dispatchEvent(new Event("closepdf"));
            return;
        }
        if (tab.bar.dataset.tabModified === "true" && !confirm(t(
            "Close “" + tab.bar.dataset.tabName + "” without saving your changes?",
            "Stäng ”" + tab.bar.dataset.tabName + "” utan att spara ändringarna?"))) return;
        if (tab.preview) removePreview(tab);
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

    function removePreview(tab) {
        const preview = tab.preview;
        tabs.splice(tabs.indexOf(preview), 1);
        preview.item.remove();
        tab.preview = null;
        if (active === preview) activate(tab);
    }

    // Both tabs share a mounted editor. Rust owns the rendered PDF, its
    // object URL and any in-flight render, even while the document is active.
    function syncPreview(tab) {
        const state = tab.bar.dataset.tabPdf;
        if (state && !tab.preview) {
            tab.preview = createTab(tab.host, tab.bar, tab);
            const pane = tab.host.querySelector(".pdf-pane");
            pane.id = tab.host.id + "-pdf";
            tab.preview.button.setAttribute("aria-controls", pane.id);
        }
        if (!state && tab.preview) removePreview(tab);
        if (state === "active" && active === tab) activate(tab.preview);
        if (state === "background" && active === tab.preview) activate(tab);
    }

    function createTab(host, bar, owner) {
        const item = document.createElement("div");
        const button = document.createElement("button");
        button.role = "tab";
        button.setAttribute("aria-controls", host.id);
        const close = document.createElement("button");
        close.className = "close-tab";
        close.textContent = "×";
        const tab = {host, bar, item, button, close, owner};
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
        return tab;
    }

    function addTab(host, editor, bar, folder) {
        const tab = createTab(host, bar);
        tab.editor = editor;
        tab.folder = folder;
        host.addEventListener("focusin", event => {
            if (!strip.contains(event.target) && active?.host === host) active.lastFocus = event.target;
        });
        tab.observer = new MutationObserver(records => {
            if (records.some(record => record.attributeName === "data-tab-pdf")) syncPreview(tab);
            update();
        });
        tab.observer.observe(bar, {attributes:true, attributeFilter:["data-tab-modified","data-tab-saving","data-tab-name","data-tab-path","data-tab-pdf"]});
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
        const match = requested && tabs.find(tab => !tab.owner && tab.folder === folder && tab.bar.dataset.tabPath === requested);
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
            const existing = path && tabs.find(tab => !tab.owner && tab.folder === folder && tab.bar.dataset.tabPath === path);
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
