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

    const CONFIG = ".asciidoc-editor.json";
    // Lists a folder's project files. The project's dot file is let through
    // at the root only, as data: it is never one of the project's files.
    async function walk(root) {
        const files = new Map();
        let config = null;
        async function visit(directory, prefix) {
            for await (const entry of directory.values()) {
                const path = prefix + entry.name;
                if (!prefix && entry.name === CONFIG && entry.kind === "file") config = entry;
                else if (!valid(path)) continue;
                else if (entry.kind === "directory") await visit(entry, path + "/");
                else if (supported(path)) files.set(path, entry);
            }
        }
        await visit(root, "");
        return {files, config};
    }

    async function pick() {
        if (window.showDirectoryPicker) {
            const root = await window.showDirectoryPicker({mode: "readwrite"});
            const {files} = await walk(root);
            return {name: root.name, files, writable: true, root};
        }
        const files = new Map();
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
        folder.token = token;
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
        if (writable && folder.root) {
            project.create = async (path, source) => {
                if (!valid(path) || !types.document.test(path) || /[[{}]/.test(path))
                    throw t("Choose a file name that ends with .adoc, .asc, .asciidoc, .ad or .txt.",
                        "Välj ett filnamn som slutar med .adoc, .asc, .asciidoc, .ad eller .txt.");
                const directory = await makeFolder(folder.root, path.split("/").slice(0, -1));
                if (await taken(directory, basename(path)))
                    throw t("The project already has a file with this name. Choose another name.",
                        "Projektet har redan en fil med det namnet. Välj ett annat namn.");
                files.set(path, await writeNew(directory, basename(path), source));
                return path;
            };
            // Copies a file into the folder under a free name, as the
            // project service does. Nothing is ever replaced.
            project.importFile = async (target, file) => {
                const parts = target ? target.split("/") : [];
                const name = file.name.replace(/[[\]{}#?%/\\:*"<>|\x00-\x1f]/g, "-").replace(/^[\s.]+|[\s.]+$/g, "");
                if (!name || (target && (!valid(target) || /[[\]{}#?%]/.test(target))))
                    throw t("Choose a folder inside the project, such as images or chapters/images.",
                        "Välj en mapp i projektet, till exempel images eller chapters/images.");
                const directory = await makeFolder(folder.root, parts);
                const dot = name.lastIndexOf(".");
                const [stem, suffix] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ""];
                for (let number = 1; number < 1000; number++) {
                    const free = number === 1 ? name : stem + "-" + number + suffix;
                    const path = [...parts, free].join("/");
                    let handle = await taken(directory, free);
                    if (handle && !(handle.kind === "file" && await sameBytes(await handle.getFile(), file))) continue;
                    handle ||= await writeNew(directory, free, file);
                    if (supported(path)) files.set(path, handle);
                    return path;
                }
                throw t("The folder has too many files with this name.", "Mappen har för många filer med det namnet.");
            };
        }
        return project;
    }

    // Finds or makes a folder below the project's own folder.
    async function makeFolder(root, parts) {
        let directory = root;
        for (const part of parts) directory = await directory.getDirectoryHandle(part, {create: true});
        return directory;
    }

    // The file or folder that has this name already, or null.
    async function taken(directory, name) {
        try {
            return await directory.getFileHandle(name);
        } catch (error) {
            if (error?.name === "NotFoundError") return null;
            if (error?.name === "TypeMismatchError") return directory.getDirectoryHandle(name);
            throw error;
        }
    }

    async function writeNew(directory, name, data) {
        const handle = await directory.getFileHandle(name, {create: true});
        const stream = await handle.createWritable();
        try {
            await stream.write(data);
            await stream.close();
        } catch (error) {
            await stream.abort().catch(() => {});
            throw error;
        }
        return handle;
    }

    async function sameBytes(a, b) {
        if (a.size !== b.size) return false;
        const [left, right] = await Promise.all([a.arrayBuffer(), b.arrayBuffer()]);
        const other = new Uint8Array(right);
        return new Uint8Array(left).every((byte, index) => byte === other[index]);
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
            // The folder dialog explains this to the writer; the workspace
            // shows no other message for it (`workspace-tabs.js`).
            throw Object.assign(new Error("The folder for this document must be chosen again."), {folderRequested: true});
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
            : t("Choose the folder that contains your documents and the files they use. Then open a document in a new tab. Your current draft stays here.",
                "Välj mappen med dina dokument och filerna de använder. Öppna sedan ett dokument i en ny flik. Ditt utkast finns kvar här."));
        const requested = target && add("strong", basename(target));
        const results = add("div", "");
        const status = add("p", "");
        status.setAttribute("role", "status");
        const bar = add("footer", "");
        const cancel = add("button", t("Cancel", "Avbryt"), bar);
        const choose = add("button", t("Choose folder…", "Välj mapp…"), bar);
        cancel.onclick = () => dialog.close();
        dialog.onclose = () => dialog.remove();
        (document.querySelector(".asciidoc-editor:not([hidden])") ?? document.body).append(dialog);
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

    // The start screen's projects in this browser: window.adeWorkspace answers
    // with the same JSON as the desktop launcher's /api/workspace routes. The
    // settings live in localStorage["ade_settings"], so preferences can be
    // read before anything else loads. Folder handles live in IndexedDB,
    // keyed by project id, since only IndexedDB can keep them.
    const SETTINGS = "ade_settings";
    const DB = "asciidoc-editor-workspace", STORE = "folders";
    const wasm = () => window.wasmBindings;
    const fill = (message, values) => values.reduce((text, value) => text.replace("{}", value), message);
    // Each message is English with an entry in assets/sv.tsv. The start
    // screen translates the ones it is given; notify() shows the rest.
    const refused = (message, ...values) => ({status: "refused", message: fill(message, values)});
    const fail = message => new Error(message);
    const notify = message => alert(document.documentElement.lang === "sv" ? wasm().adeSwedish(message) : message);
    const cancelled = {status: "cancelled"};
    const opened = {status: "opened", navigate: null};
    const aborted = error => error?.name === "AbortError";
    const hex = bytes => Array.from(crypto.getRandomValues(new Uint8Array(bytes)), b => b.toString(16).padStart(2, "0")).join("");
    const now = () => new Date().toISOString().replace(/\.\d+Z$/, "Z");

    // The settings, as the editor's preferences read them: the first read
    // takes the old language and appearance cookies, and unreadable text is
    // kept in ade_settings.invalid, as the launcher keeps
    // settings.invalid.json, before defaults are used.
    const readSettings = () => JSON.parse(wasm().adeStoredSettings());

    function writeSettings(settings) {
        try {
            localStorage.setItem(SETTINGS, JSON.stringify(settings, null, 2));
        } catch {
            throw fail("The project list could not be saved.");
        }
    }

    function database() {
        return new Promise((ok, error) => {
            const request = indexedDB.open(DB, 1);
            request.onupgradeneeded = () => request.result.createObjectStore(STORE);
            request.onsuccess = () => ok(request.result);
            request.onerror = () => error(request.error);
        });
    }

    // Runs one request against the folder store and closes the database.
    async function store(mode, ask) {
        const db = await database();
        try {
            return await new Promise((ok, error) => {
                const transaction = db.transaction(STORE, mode);
                const request = ask(transaction.objectStore(STORE));
                transaction.oncomplete = () => ok(request.result);
                transaction.onerror = transaction.onabort = () => error(transaction.error);
            });
        } finally {
            db.close();
        }
    }

    const handleFor = id => store("readonly", folders => folders.get(id)).catch(() => undefined);
    const storeHandle = (id, handle) => store("readwrite", folders => folders.put(handle, id));
    const forgetHandle = id => store("readwrite", folders => folders.delete(id)).catch(() => {});

    async function state(settings = readSettings()) {
        const stored = new Set(await store("readonly", folders => folders.getAllKeys()).catch(() => []));
        const available = {};
        for (const entry of settings.projects)
            available[entry.id] = entry.source?.kind === "browser" && stored.has(entry.id);
        return {settings, available};
    }

    // The listed project whose stored handle is this folder.
    async function listedFor(handle, settings) {
        for (const entry of settings.projects) {
            const stored = entry.source?.kind === "browser" && await handleFor(entry.id);
            if (stored && await stored.isSameEntry(handle).catch(() => false)) return entry;
        }
        return null;
    }

    // Folders this page opened as projects, by project id, so opening one
    // again shows its tab instead of adding another.
    const shown = new Map();
    let pending = null;

    async function inspect(handle) {
        const {files, config} = await walk(handle);
        const candidates = [...files.keys()].filter(path => wasm().adeIsDocument(path)).sort();
        return {files, config, candidates};
    }

    // Opens a chosen folder as the launcher does: with its dot file, with a
    // remembered document when `remembered` allows it, or by asking.
    async function openRoot(handle, listing, remembered) {
        const {files, config, candidates} = await inspect(handle);
        if (config) {
            let text;
            try {
                text = new TextDecoder("utf-8", {fatal: true}).decode(await (await config.getFile()).arrayBuffer());
            } catch {
                return refused("Cannot read .asciidoc-editor.json as UTF-8 text");
            }
            const {document, newer, error} = wasm().adeProjectConfig(text);
            if (error) return refused(error);
            if (!files.has(document)) return refused(".asciidoc-editor.json names a main document that is missing: {}", document);
            return launch(handle, files, document, {...listing, document: null}, !newer);
        }
        if (!candidates.length) return refused("This folder has no AsciiDoc documents (.adoc, .asc, .asciidoc, .ad or .txt).");
        const known = candidates.includes(listing.document) ? listing.document : null;
        if (remembered && known) return launch(handle, files, known, listing, true);
        const token = hex(32);
        // One choice is open at a time; a newer one replaces it.
        pending = {token, handle, listing};
        return {status: "configure", token, candidates, suggested: known ?? wasm().adeMainDocument(candidates) ?? null};
    }

    // Lists the project first, then opens its main document in this page.
    async function launch(handle, files, document, listing, writable) {
        const settings = readSettings();
        const id = listing.id ?? hex(8);
        await storeHandle(id, handle).catch(() => { throw fail("The project list could not be saved."); });
        // A folder is listed once: another entry for it goes.
        const others = [];
        for (const entry of settings.projects) {
            if (entry.id === id) continue;
            const stored = entry.source?.kind === "browser" && await handleFor(entry.id);
            if (stored && await stored.isSameEntry(handle).catch(() => false)) {
                await forgetHandle(entry.id);
            } else others.push(entry);
        }
        settings.projects = [{
            id, name: listing.name, source: {kind: "browser", handle: id}, lastOpened: now(),
            document: listing.document ?? null, trusted: true,
        }, ...others];
        writeSettings(settings);

        let grant = shown.get(id);
        const same = grant && folders.get(grant.folder.token) === grant.folder
            && await grant.handle.isSameEntry(handle).catch(() => false);
        if (same) {
            // Keep the folder's token so the open tab is found, with fresh files.
            grant.folder.files.clear();
            for (const [path, file] of files) grant.folder.files.set(path, file);
            grant.folder.writable = writable;
            grant.folder.root = handle;
        } else {
            const folder = {name: handle.name, files, writable, root: handle};
            grant = {handle, folder, urlFor: share(folder)};
            shown.set(id, grant);
        }
        recent = {folder: grant.folder, urlFor: grant.urlFor};
        await window.adeOpenDocument(grant.urlFor(document));
        if (!writable) notify(".asciidoc-editor.json was written by a newer version of the editor, so the project opens read-only.");
        return opened;
    }

    async function chooseFolder() {
        if (!window.showDirectoryPicker) return refused("This browser cannot open project folders. Use Chrome or Edge.");
        try {
            return await window.showDirectoryPicker({mode: "readwrite"});
        } catch (error) {
            if (aborted(error)) return cancelled;
            return refused("The folder couldn’t be read. Check access and choose it again.");
        }
    }
    const isHandle = value => value && typeof value.getDirectoryHandle === "function";

    // True when `path`, relative and using "/", is a folder inside `root`.
    async function hasFolder(root, path) {
        try {
            let folder = root;
            for (const part of path.split("/")) folder = await folder.getDirectoryHandle(part);
            return true;
        } catch {
            return false;
        }
    }

    // Reading a folder that went away or was locked refuses with a message.
    async function attempt(name, open) {
        try {
            return await open();
        } catch (error) {
            if (error instanceof Error && !(error instanceof DOMException)) throw error;
            if (error?.name === "NotFoundError") return refused("The project folder is missing: {}", name);
            return refused("The folder couldn’t be read. Check access and choose it again.");
        }
    }

    async function allowed(handle) {
        try {
            const mode = {mode: "readwrite"};
            if (await handle.queryPermission(mode) === "granted") return true;
            return await handle.requestPermission(mode) === "granted";
        } catch {
            return false;
        }
    }

    // Changes run one at a time, like the launcher's work lock.
    let work = Promise.resolve();
    const serial = task => (...args) => {
        const run = work.then(() => task(...args));
        work = run.catch(() => {});
        return run;
    };

    window.adeWorkspace = {
        load: async () => state(),

        savePreferences: serial(async (language, appearance) => {
            if (!["en", "sv"].includes(language) || !["auto", "light", "dark"].includes(appearance))
                throw fail("The start screen sent a request this page does not understand.");
            const settings = readSettings();
            Object.assign(settings, {language, appearance});
            writeSettings(settings);
            return state(settings);
        }),

        openProject: serial(async id => {
            const entry = readSettings().projects.find(entry => entry.id === id);
            if (!entry) return refused("This project is no longer in the list.");
            if (entry.source?.kind !== "browser") return refused("This project can only be opened in the desktop app.");
            const handle = await handleFor(id);
            if (!handle) return refused("The project folder is missing: {}", entry.name);
            if (!await allowed(handle))
                return refused("Access to the folder “{}” was not allowed. Open the project again and allow access.", handle.name);
            return attempt(entry.name, () => openRoot(handle, entry, true));
        }),

        openFolder: serial(async () => {
            const handle = await chooseFolder();
            if (!isHandle(handle)) return handle;
            const entry = await listedFor(handle, readSettings());
            const listing = entry ?? {id: null, name: handle.name, document: null};
            return attempt(handle.name, () => openRoot(handle, listing, false));
        }),

        configure: serial(async (token, document, save) => {
            if (typeof token !== "string" || typeof document !== "string" || typeof save !== "boolean")
                throw fail("The start screen sent a request this page does not understand.");
            const choice = pending?.token === token ? pending : null;
            if (!choice) return refused("This choice has expired. Open the folder again.");
            pending = null;
            const {handle, listing} = choice;
            return attempt(handle.name, async () => {
                const {files, config, candidates} = await inspect(handle);
                if (config) return refused("The folder now has .asciidoc-editor.json. Open the folder again.");
                if (!candidates.includes(document)) return refused("Choose one of the folder's AsciiDoc documents.");
                if (save) {
                    // A dot file turns theme discovery off, so it lists the theme
                    // folders found now. The rule is Rust's, shared with the
                    // desktop app; this only says which of its folders exist.
                    const found = [];
                    for (const folder of wasm().adeThemeFolders(document))
                        if (await hasFolder(handle, folder)) found.push(folder);
                    try {
                        await writeText(handle, CONFIG, wasm().adeDiscoveredConfig(document, found));
                    } catch {
                        return refused("Cannot save .asciidoc-editor.json");
                    }
                }
                return launch(handle, files, document, {...listing, document: save ? null : document}, true);
            });
        }),

        createProject: serial(async given => {
            if (typeof given !== "string") throw fail("The start screen sent a request this page does not understand.");
            // The shared rule: not empty, one line, not a reserved name. Rust
            // trims the title too; use its title, since trim() here keeps U+0085.
            const {title, stem, error} = wasm().adeProjectStem(given);
            if (error) return refused(error);
            const parent = await chooseFolder();
            if (!isHandle(parent)) return parent;
            const taken = () => refused("“{}” already exists in that folder and isn't an empty folder. Open it as a project, or choose another title.", stem);
            let root;
            try {
                root = await parent.getDirectoryHandle(stem, {create: true});
            } catch (error) {
                return error?.name === "TypeMismatchError" ? taken() : refused("Cannot create the project in the chosen folder.");
            }
            for await (const _ of root.keys()) return taken();
            const document = stem + ".adoc";
            try {
                await writeText(root, document, "= " + title + "\n");
                await writeText(root, CONFIG, wasm().adeNewProjectConfig(document));
            } catch {
                return refused("Cannot create the project in the chosen folder.");
            }
            const {files} = await walk(root);
            return launch(root, files, document, {id: null, name: title, document: null}, true);
        }),

        openFile: serial(async () => {
            const input = document.createElement("input");
            input.type = "file";
            input.accept = ".adoc,.asciidoc,.asc,.ad,.txt";
            input.hidden = true;
            document.body.append(input);
            try {
                const chosen = await new Promise(done => {
                    input.onchange = () => done(input.files[0] ?? null);
                    input.oncancel = () => done(null);
                    input.click();
                });
                if (!chosen) return cancelled;
                if (!wasm().adeIsDocument(chosen.name))
                    return refused("Choose an AsciiDoc file (.adoc, .asc, .asciidoc, .ad or .txt).");
                // A single file is not a project, and it is not listed. Keep
                // a byte order mark, as the editor's own Open does, so saving
                // writes it back.
                const bytes = new Uint8Array(await chosen.arrayBuffer());
                const mark = bytes[0] === 0xEF && bytes[1] === 0xBB && bytes[2] === 0xBF ? "\uFEFF" : "";
                await window.adeOpenFile(chosen.name, mark + new TextDecoder().decode(bytes));
                return opened;
            } finally {
                input.remove();
            }
        }),

        locate: serial(async id => {
            const entry = readSettings().projects.find(entry => entry.id === id);
            if (!entry) return refused("This project is no longer in the list.");
            const handle = await chooseFolder();
            if (!isHandle(handle)) return handle;
            // The entry keeps its id and name; on success it takes this folder.
            return attempt(handle.name, () => openRoot(handle, entry, true));
        }),

        remove: serial(async id => {
            const settings = readSettings();
            settings.projects = settings.projects.filter(entry => entry.id !== id);
            writeSettings(settings);
            await forgetHandle(id);
            shown.delete(id);
            // Removing a project from the list never touches its files.
            return state(settings);
        }),
    };

    async function writeText(folder, name, text) {
        const writer = await (await folder.getFileHandle(name, {create: true})).createWritable();
        try {
            await writer.write(text);
            await writer.close();
        } catch (error) {
            await writer.abort().catch(() => {});
            throw error;
        }
    }
})();
