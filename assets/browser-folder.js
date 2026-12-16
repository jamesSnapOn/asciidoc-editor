// Static browser host. Only files in an explicitly selected folder are exposed
// to the same project adapter used by embedded editors.
(() => {
    if (document.querySelector('meta[name="asciidoc-project"]')) return;

    const types = {
        document: /\.(adoc|asc|asciidoc|ad|txt)$/i,
        source: /\.(adoc|asc|asciidoc|ad|txt|csv|tsv|xml|json|yaml|yml|rb|py|js|rs|java|c|cpp|h|css|html|sh|md)$/i,
        image: /\.(png|jpe?g|gif|webp|svg|bmp|avif)$/i,
        artwork: /\.(png|jpe?g|gif|webp|svg|pdf)$/i,
        audio: /\.(mp3|wav|ogg|m4a|flac)$/i,
        video: /\.(mp4|webm|mov|ogv)$/i,
    };
    const t = (en, sv) => document.documentElement.lang === "sv" ? sv : en;
    const valid = path => path.split("/").every(part => part && !part.startsWith(".") && !/[:\\\x00-\x1f]/.test(part));
    const basename = path => path.split("/").pop();
    function resolve(owner, target) {
        if (!target || target.startsWith("/") || /[:\\]/.test(target)) return null;
        const path = owner.split("/").slice(0, -1);
        for (const part of target.split("/")) {
            if (part === "..") {
                if (!path.length) return null;
                path.pop();
            } else if (part && part !== ".") path.push(part);
        }
        return path.join("/");
    }
    function relative(owner, path) {
        const a = owner.split("/").slice(0, -1), b = path.split("/");
        while (a.length && a[0] === b[0]) { a.shift(); b.shift(); }
        return [...a.map(() => ".."), ...b].join("/");
    }
    const supported = path => Object.values(types).some(pattern => pattern.test(path));

    async function pick() {
        const files = new Map();
        if (window.showDirectoryPicker) {
            const root = await window.showDirectoryPicker({mode: "readwrite"});
            async function walk(directory, prefix) {
                for await (const entry of directory.values()) {
                    const path = prefix + entry.name;
                    if (!valid(path)) continue;
                    if (entry.kind === "directory") await walk(entry, path + "/");
                    else if (supported(path)) files.set(path, entry);
                }
            }
            await walk(root, "");
            return {name: root.name, files, writable: true};
        }
        // Directory uploads provide read-only File objects. Keep them local.
        const input = document.createElement("input");
        input.type = "file";
        input.webkitdirectory = true;
        await new Promise((ok, cancel) => {
            input.onchange = ok;
            input.oncancel = () => cancel(new DOMException("", "AbortError"));
            input.click();
        });
        for (const file of input.files) {
            const path = file.webkitRelativePath.split("/").slice(1).join("/");
            if (valid(path) && supported(path)) files.set(path, file);
        }
        return {name: input.files[0]?.webkitRelativePath.split("/")[0], files, writable: false};
    }

    // A folder grant belongs to this workspace. Keep its file handles and
    // object URLs out of navigation history and other browser windows.
    const folders = new Map();
    function share(folder) {
        const token = crypto.randomUUID();
        folder.urlFor = path => {
            const url = new URL(location.pathname, location.origin);
            url.searchParams.set("folder", token);
            url.searchParams.set("file", path);
            return url.href;
        };
        folder.urls = new Map();
        folder.media = mediaResolver(folder.files, folder.urls);
        folders.set(token, folder);
        return folder.urlFor;
    }

    const readFile = entry => entry instanceof File ? entry : entry.getFile();
    async function snapshot(file) {
        const bytes = await file.arrayBuffer();
        const digest = await crypto.subtle.digest("SHA-256", bytes);
        const revision = Array.from(new Uint8Array(digest), b => b.toString(16).padStart(2, "0")).join("");
        const source = new TextDecoder("utf-8", {fatal: true, ignoreBOM: true}).decode(bytes);
        return {source, revision};
    }

    function adapter(folder, document, urlFor) {
        const {name, files, writable} = folder;
        const project = {
            name, document, composeOnOpen: true, assetsRoot: "/_ade-folder/",
            url(owner, target) {
                const path = resolve(owner, target);
                return files.has(path) && types.document.test(path) ? urlFor(path) : null;
            },
            async read(owner, target) {
                const path = resolve(owner, target);
                if (!files.has(path) || !types.source.test(path))
                    throw t("This file is missing from the project folder.", "Filen saknas i projektmappen.");
                return {document: path, ...await snapshot(await readFile(files.get(path)))};
            },
            list(owner, folder, kind) {
                const entries = new Map(), prefix = folder ? folder + "/" : "";
                for (const path of files.keys()) {
                    if (!path.startsWith(prefix) || !types[kind]?.test(path)) continue;
                    const name = path.slice(prefix.length).split("/")[0];
                    const item = {name, path: prefix + name};
                    if (item.path === path) item.target = relative(owner, path);
                    entries.set(name, item);
                }
                return [...entries.values()].sort((a,b) =>
                    Number(!!a.target) - Number(!!b.target) || a.name.localeCompare(b.name));
            }
        };
        if (writable) project.save = async (path, revision, source) => {
            const handle = files.get(path);
            if (!handle || !types.document.test(path)) throw t("Choose a project document.", "Välj ett projektdokument.");
            const stream = await handle.createWritable({mode: "exclusive"});
            try {
                const before = await snapshot(await handle.getFile());
                if (revision !== before.revision)
                    throw t("The file changed on disk. Your draft is still open.", "Filen har ändrats på disken. Utkastet är kvar.");
                await stream.write(source);
                await stream.close();
            } catch (error) {
                await stream.abort().catch(() => {});
                throw error;
            }
            return (await snapshot(new Blob([source]))).revision;
        };
        return project;
    }

    function mediaResolver(files, urls) {
        return (fragment, base) => {
            for (const node of fragment.querySelectorAll("img[src], video[src], audio[src], source[src], video[poster]")) {
                for (const attribute of ["src", "poster"]) {
                    const value = node.getAttribute(attribute);
                    if (!value) continue;
                    let url, path;
                    try {
                        url = new URL(value, base);
                        if (url.origin !== location.origin || !url.pathname.startsWith("/_ade-folder/")) continue;
                        path = decodeURIComponent(url.pathname.slice("/_ade-folder/".length));
                    } catch { continue; }
                    // The virtual folder is never an HTTP endpoint. Leave the
                    // authored alt text visible for missing or unsupported files.
                    node.removeAttribute(attribute);
                    if (!files.has(path) || ![types.image, types.video, types.audio].some(type => type.test(path))) {
                        node.title ||= t("Missing project media", "Mediefilen saknas i projektet") + " · " + path;
                        continue;
                    }
                    if (!urls.has(path)) urls.set(path, Promise.resolve(readFile(files.get(path))).then(file => URL.createObjectURL(file)));
                    urls.get(path).then(src => node.setAttribute(attribute, src + url.hash))
                        .catch(() => urls.delete(path));
                }
            }
        };
    }

    window.adeOpenFolderDocument = async href => {
        const params = new URL(href).searchParams;
        const token = params.get("folder"), path = params.get("file");
        if (!token || !path) return null;
        try {
            const folder = folders.get(token);
            if (!folder?.files.has(path) || !types.document.test(path)) throw new Error();
            const file = await snapshot(await readFile(folder.files.get(path)));
            const project = adapter(folder, path, folder.urlFor);
            if (folder.writable) project.revision = file.revision;
            const baseUrl = project.assetsRoot + path.split("/").slice(0,-1).map(p => encodeURIComponent(p) + "/").join("");
            return {theme: "auto", value: file.source, project, baseUrl, bindMedia: folder.media};
        } catch {
            setTimeout(() => window.adeChooseFolder(basename(path), "", true), 0);
            return null;
        }
    };

    // Keep the folder available in the original tab when a writer returns
    // from a topic. Always confirm the document before opening another tab.
    let recent;
    window.adeReleaseFolder = token => {
        const folder = folders.get(token);
        if (!folder) return;
        for (const url of folder.urls.values()) url.then(src => URL.revokeObjectURL(src)).catch(() => {});
        folder.urls.clear();
        // Keep only the most recent picker choice available for reopening.
        if (recent?.folder !== folder) folders.delete(token);
    };
    window.adeChooseFolder = (filename, target, expired = false) => {
        if (document.querySelector(".folder-dialog")) return;
        const dialog = document.createElement("dialog");
        dialog.className = "folder-dialog";
        dialog.setAttribute("aria-labelledby", "folder-title");
        const add = (tag, text, parent = dialog) => {
            const node = document.createElement(tag);
            node.textContent = text;
            parent.append(node);
            return node;
        };
        const heading = add("h2", t("Open project", "Öppna projekt"));
        heading.id = "folder-title";
        const detail = add("p", expired
            ? t("Choose the folder again to reconnect this document.", "Välj mappen igen för att återansluta dokumentet.")
            : t("Choose the folder that contains your manuals, topics and images. Then open a document in a new tab. Your current draft stays here.",
                "Välj mappen med manualer, avsnitt och bilder. Öppna sedan ett dokument i en ny flik. Ditt utkast finns kvar här."));
        const requested = target && add("strong", basename(target));
        const results = add("div", "");
        const status = add("p", "");
        status.setAttribute("role", "status");
        const bar = add("footer", "");
        const cancel = add("button", t("Cancel", "Avbryt"), bar);
        const choose = add("button", t("Choose folder…", "Välj mapp…"), bar);
        cancel.onclick = () => dialog.close();
        dialog.onclose = () => dialog.remove();
        document.querySelector(".asciidoc-editor:not([hidden])").append(dialog);
        dialog.showModal();
        choose.focus();
        const show = async existing => {
            choose.disabled = true;
            results.replaceChildren();
            status.textContent = t("Looking for documents…", "Söker efter dokument…");
            try {
                const folder = existing?.folder ?? await pick();
                if (!dialog.open) return;
                const docs = [...folder.files.keys()].filter(path => types.document.test(path)).sort();
                if (!docs.length) {
                    status.textContent = t("No AsciiDoc files found. Choose another folder.", "Inga AsciiDoc-filer hittades. Välj en annan mapp.");
                    return;
                }
                if (requested) requested.remove();
                heading.textContent = folder.name;
                bar.classList.add("folder-selected");
                choose.textContent = t("Change folder…", "Byt mapp…");
                detail.textContent = t("Open a document in a new tab. Your current draft stays here.",
                    "Öppna ett dokument i en ny flik. Ditt utkast finns kvar här.");
                const matches = docs.filter(path => basename(path) === filename);
                const included = matches.length === 1 && target ? resolve(matches[0], target) : null;
                const first = included && docs.includes(included) ? included : null;
                const choices = [...new Set([...(first ? [first] : []), ...matches, ...docs])];
                status.textContent = target && !first
                    ? t("Couldn’t match this reference. Choose the file from the list.", "Kunde inte hitta referensen. Välj filen i listan.")
                    : folder.writable ? "" : t("Use Save .adoc to download a copy.", "Ladda ned en kopia med Spara .adoc.");
                const search = add("input", "", results);
                search.type = "search";
                search.placeholder = t("Find a document", "Sök efter ett dokument");
                search.setAttribute("aria-label", search.placeholder);
                const list = add("div", "", results);
                list.className = "folder-documents";
                let urlFor = existing?.urlFor;
                const render = () => {
                    list.replaceChildren();
                    for (const path of window.wasmBindings.filterProjectPaths(search.value, choices)) {
                        const button = add("button", "", list);
                        window.wasmBindings.setDocumentIcon(button);
                        const label = add("span", basename(path), button);
                        const parent = path.split("/").slice(0, -1).join(" / ");
                        if (parent) add("small", parent, label);
                        button.title = path;
                        button.onclick = () => {
                            urlFor ??= share(folder);
                            recent = {folder, urlFor};
                            for (const [token, grant] of folders) {
                                if (grant !== folder && !document.querySelector('[data-workspace-scope="' + token + '"]'))
                                    window.adeReleaseFolder(token);
                            }
                            window.adeOpenDocument(urlFor(path));
                            dialog.close();
                        };
                    }
                    if (!list.childElementCount) add("p", t("No matching documents.", "Inga matchande dokument."), list);
                    list.scrollTop = 0;
                };
                search.onkeydown = event => {
                    if (event.key === "Enter") list.querySelector("button")?.click();
                };
                search.oninput = render;
                render();
                search.focus();
            } catch (error) {
                status.textContent = error.name === "AbortError" ? "" :
                    t("The folder couldn’t be read. Check access and choose it again.", "Det gick inte att läsa mappen. Kontrollera behörigheten och välj den igen.");
            } finally { choose.disabled = false; }
        };
        choose.onclick = () => show();
        if (recent && !expired) show(recent);
    };
})();
