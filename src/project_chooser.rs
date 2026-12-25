//! The project browser and the smaller pickers inside authoring forms share
//! navigation and search. Each form still sees only its own resource types.
use std::collections::BTreeMap;

use leptos::prelude::*;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{Element, HtmlInputElement, IntersectionObserver, IntersectionObserverEntry, KeyboardEvent};

use crate::{
    editor_icon::icon,
    i18n::{tr, ui},
    include_panel::ProjectContext,
    project::{Catalog, ProjectFileChoice, ProjectFileKind, valid_path},
    project_search::Query,
};

pub(crate) fn dismiss_outside(anchor: NodeRef<leptos::html::Div>, visible: RwSignal<bool>) {
    let dismiss = move |target: Option<web_sys::EventTarget>| {
        if visible.try_get_untracked() == Some(true)
            && let Some(host) = anchor.get_untracked()
            && let Some(node) = target.and_then(|t| t.dyn_into::<web_sys::Node>().ok())
            && !host.contains(Some(&node))
        {
            visible.set(false);
        }
    };
    let mouse = window_event_listener(leptos::ev::mousedown, move |e| dismiss(e.target()));
    let focus = window_event_listener(leptos::ev::focusin, move |e| dismiss(e.target()));
    // Clicking the canvas moves focus into a separate document. The window also
    // loses focus to a file dialog or another app, and then the list stays.
    let blur = window_event_listener(leptos::ev::blur, move |_| {
        set_timeout(
            move || {
                let in_canvas = document()
                    .active_element()
                    .is_some_and(|active| active.tag_name() == "IFRAME");
                if in_canvas && visible.try_get_untracked() == Some(true) {
                    visible.set(false);
                }
            },
            std::time::Duration::ZERO,
        );
    });
    on_cleanup(move || {
        mouse.remove();
        focus.remove();
        blur.remove();
    });
}

#[derive(Clone, PartialEq, Eq)]
struct Row {
    file: ProjectFileChoice,
    preview: bool,
}

impl Row {
    fn is_image(&self, kind: ProjectFileKind) -> bool {
        self.preview
            || (self.file.target.is_some()
                && match kind {
                    ProjectFileKind::Image => true,
                    ProjectFileKind::Artwork => {
                        !self.file.name.to_ascii_lowercase().ends_with(".pdf")
                    }
                    _ => false,
                })
    }
}

// Traverse only folders returned by the adapter. A glob is never sent as
// a filesystem path. Retain the adapter's owner-relative target for insertion.
async fn listing(
    catalog: &dyn Catalog,
    owner: &str,
    directory: &str,
    kind: ProjectFileKind,
    include_images: bool,
    recursive: bool,
    current: impl Fn() -> bool,
) -> Result<Vec<Row>, String> {
    let mut folders = vec![directory.to_owned()];
    let mut rows = BTreeMap::new();
    while let Some(folder) = folders.pop() {
        for (resource, preview) in [(kind, false), (ProjectFileKind::Image, true)] {
            if !current() {
                return Ok(vec![]);
            }
            if preview && !include_images {
                continue;
            }
            let items = match catalog.list(owner, &folder, resource).await {
                Ok(items) => items,
                // A missing image provider or an inaccessible subfolder
                // must not prevent opening a document in the current folder.
                Err(_) if preview || folder != directory => continue,
                Err(message) => return Err(message),
            };
            for file in items {
                if !valid_path(&file.path) || rows.contains_key(&file.path) {
                    continue;
                }
                let is_folder = file.target.is_none();
                if recursive
                    && is_folder
                    && file.path.rsplit_once('/').map_or("", |(parent, _)| parent) == folder
                {
                    folders.push(file.path.clone());
                }
                rows.insert(
                    file.path.clone(),
                    Row {
                        file,
                        preview: preview && !is_folder,
                    },
                );
            }
        }
    }
    let mut rows: Vec<_> = rows.into_values().collect();
    rows.sort_by_cached_key(|row| (row.file.target.is_some(), row.file.name.to_lowercase()));
    Ok(rows)
}

/// The files a picker can show, for the system's file dialog.
fn importable(kind: ProjectFileKind) -> &'static str {
    match kind {
        ProjectFileKind::Image => ".png,.jpg,.jpeg,.svg",
        ProjectFileKind::Artwork => ".png,.jpg,.jpeg,.svg,.pdf",
        ProjectFileKind::Audio => "audio/*,.ogg,.webm",
        ProjectFileKind::Video => "video/*,.ogg,.webm",
        ProjectFileKind::Document => ".adoc,.asciidoc,.asc,.ad,.txt",
        ProjectFileKind::Open | ProjectFileKind::Source => "",
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ProjectMedia {
    pub root: StoredValue<Option<String>>,
    pub bind: StoredValue<Option<js_sys::Function>, LocalStorage>,
}

impl ProjectMedia {
    fn render(self, host: &Element, path: &str, thumbnail: bool) {
        let Some(Some(root)) = self.root.try_get_value() else {
            return;
        };
        let encoded = path
            .split('/')
            .map(|part| String::from(js_sys::encode_uri_component(part)))
            .collect::<Vec<_>>()
            .join("/");
        let src = format!("{root}{encoded}");
        let alt = if thumbnail { "" } else { path };
        let html = format!(
            r#"<img decoding="async" src="{}" alt="{}">"#,
            html_escape::encode_double_quoted_attribute(&src),
            html_escape::encode_double_quoted_attribute(alt)
        );
        crate::media_properties::set_canvas_media(
            host,
            &html,
            vec![],
            vec![],
            Some(&root),
            self.bind.get_value(),
        );
    }

    // Defer both HTTP requests and browser-folder file handles. Remove offscreen
    // images so a long scroll does not retain hundreds of decoded originals.
    fn observer(self) -> Option<IntersectionObserver> {
        let fallback = Closure::<dyn FnMut(web_sys::Event)>::new(|event: web_sys::Event| {
            if let Some(image) = event
                .target()
                .and_then(|node| node.dyn_into::<Element>().ok())
            {
                image.remove();
            }
        })
        .into_js_value();
        let callback = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
            for entry in entries.iter() {
                let entry: IntersectionObserverEntry = entry.unchecked_into();
                let host = entry.target();
                if !entry.is_intersecting() {
                    host.set_text_content(None);
                } else if host.is_connected()
                    && let Some(path) = host.get_attribute("data-thumbnail")
                {
                    self.render(&host, &path, true);
                    if let Some(image) = host.first_element_child() {
                        let _ = image
                            .add_event_listener_with_callback("error", fallback.unchecked_ref());
                    }
                }
            }
        })
        .into_js_value();
        IntersectionObserver::new(callback.unchecked_ref()).ok()
    }
}

// Allow breaks at folder and filename boundaries without inserting any
// additional characters into copied paths or splitting short extensions.
fn tile_label(text: String) -> impl IntoView {
    text.split_inclusive(['_', '/'])
        .map(|part| view! { {part.to_owned()}<wbr/> })
        .collect_view()
}

#[component]
pub(crate) fn ProjectFileChooser(
    owner: String,
    choose: Callback<String>,
    cancel: Callback<()>,
    #[prop(optional)] filter_target: Option<fn(&str) -> bool>,
    #[prop(optional)] kind: ProjectFileKind,
    #[prop(optional)] folders_only: bool,
    #[prop(optional)] insert_image: Option<Callback<String>>,
) -> impl IntoView {
    let owner = StoredValue::new(owner);
    let project = expect_context::<ProjectContext>();
    let directory = RwSignal::new(String::new());
    let filter = RwSignal::new(String::new());
    let media = expect_context::<ProjectMedia>();
    let include_images = insert_image.is_some() && media.root.with_value(Option::is_some);
    let can_browse_images = !folders_only
        && (include_images || matches!(kind, ProjectFileKind::Image | ProjectFileKind::Artwork));
    let observer = (can_browse_images && media.root.with_value(Option::is_some))
        .then(|| media.observer())
        .flatten()
        .map(StoredValue::new_local);
    if let Some(observer) = observer {
        on_cleanup(move || {
            observer.try_with_value(IntersectionObserver::disconnect);
        });
    }
    let images_only = RwSignal::new(false);
    let thumbnails = RwSignal::new(observer.is_some());
    let recursive =
        Memo::new(move |_| images_only.get() || filter.with(|s| Query::new(s).recursive()));
    let entries = RwSignal::new(Vec::<Row>::new());
    let matching_files = Memo::new(move |_| {
        let query = filter.with(|s| Query::new(s));
        let folder = directory.get();
        let only_images = images_only.get();
        entries.with(|items| {
            items
                .iter()
                .filter(|row| {
                    if only_images && !row.is_image(kind) {
                        return false;
                    }
                    let entry = &row.file;
                    let name = if query.recursive() && !folder.is_empty() {
                        entry
                            .path
                            .strip_prefix(&folder)
                            .and_then(|path| path.strip_prefix('/'))
                            .unwrap_or(&entry.name)
                    } else if query.recursive() {
                        &entry.path
                    } else {
                        &entry.name
                    };
                    query.matches(name)
                        && (!folders_only || entry.target.is_none())
                        && filter_target
                            .is_none_or(|filter| entry.target.as_deref().is_none_or(filter))
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let refresh = RwSignal::new(0_u32);
    let import_input = NodeRef::<leptos::html::Input>::new();
    let importing = RwSignal::new(false);
    let imported = RwSignal::new(None::<(String, bool)>);
    let can_import = !folders_only
        && project.with_value(|ports| ports.as_ref().is_some_and(|ports| ports.importer.is_some()));
    // Copies the chosen files into the folder on show, one after another.
    let import = move |files: Vec<web_sys::File>| {
        let Some(importer) = project.get_value().and_then(|ports| ports.importer) else {
            return;
        };
        let folder = directory.get_untracked();
        importing.set(true);
        imported.set(None);
        leptos::task::spawn_local(async move {
            let mut paths = Vec::new();
            let mut failed = None;
            for file in files {
                match importer.import(&folder, &file).await {
                    Ok(path) => paths.push(path),
                    Err(why) => {
                        failed = Some(format!("{} was not added: {why}", file.name()));
                        break;
                    }
                }
            }
            if importing.try_set(false).is_some() {
                return;
            }
            let failure = failed.is_some();
            let message = failed.unwrap_or_else(|| match paths.as_slice() {
                [path] => format!("Added {path}"),
                _ => format!("Added {} files", paths.len()),
            });
            imported.set(Some((message, failure)));
            // Show the new files even when a search would hide them.
            if !paths.is_empty() {
                filter.set(String::new());
                refresh.update(|count| *count += 1);
            }
        });
    };
    let request = RwSignal::new(0_u64);
    let status = RwSignal::new(None::<String>);
    let search = NodeRef::<leptos::html::Input>::new();
    let results_pane = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        filter.track();
        directory.track();
        images_only.track();
        if let Some(pane) = results_pane.get() {
            pane.set_scroll_top(0);
        }
    });
    let preview = RwSignal::new(None::<ProjectFileChoice>);
    let focus_search = move || {
        request_animation_frame(move || {
            if let Some(input) = search.try_get_untracked().flatten() {
                let _ = input.focus();
            }
        })
    };
    let open = move |folder: String| {
        filter.set(String::new());
        imported.set(None);
        directory.set(folder);
        focus_search();
    };
    search.on_load(|input| {
        let _ = input.focus();
    });
    Effect::new(move |_| {
        let folder = directory.get();
        let tree = recursive.get();
        refresh.track();
        request.update(|current| *current += 1);
        let pending = request.get_untracked();
        status.set(Some("Loading project files…".into()));
        let Some(catalog) = project.get_value().and_then(|resources| resources.catalog) else {
            status.set(Some("Project browsing is unavailable.".into()));
            return;
        };
        let owner = owner.get_value();
        leptos::task::spawn_local(async move {
            let current = move || request.try_get_untracked() == Some(pending);
            let result = listing(
                &*catalog,
                &owner,
                &folder,
                kind,
                include_images,
                tree,
                current,
            )
            .await;
            if !current() {
                return;
            }
            match result {
                Ok(files) => {
                    entries.set(files);
                    status.set(None);
                }
                Err(message) => status.set(Some(message)),
            }
        });
    });
    let activate = move |row: &Row| {
        if row.preview {
            preview.set(Some(row.file.clone()));
        } else if let Some(target) = &row.file.target {
            choose.run(target.clone());
        } else {
            open(row.file.path.clone());
        }
    };
    let back = move || {
        preview.set(None);
        focus_search();
    };
    let hint = if folders_only {
        "Filter folders"
    } else if include_images || matches!(kind, ProjectFileKind::Image) {
        "Filter files or search subfolders with *.png"
    } else if matches!(kind, ProjectFileKind::Document | ProjectFileKind::Open) {
        "Filter files or search subfolders with *.adoc"
    } else {
        "Filter files or use * to search subfolders"
    };

    view! {
        <div class="file-chooser" role="group" aria-label=tr("Project file chooser")
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    event.stop_propagation();
                    if preview.with_untracked(Option::is_some) { back(); } else { cancel.run(()); }
                }
            }>
            <div class="file-location">
                <button class="button icon" type="button" aria-label=tr("Up one folder") title=tr("Up one folder")
                    disabled=move || directory.with(String::is_empty)
                    on:click=move |_| {
                        let parent = directory.with_untracked(|folder| folder.rsplit_once('/').map_or("", |(parent, _)| parent).to_owned());
                        preview.set(None);
                        open(parent);
                    }>{icon("up")}</button>
                <strong>{move || directory.with(|folder| if folder.is_empty() { crate::i18n::text("Project root") } else { folder.clone() })}</strong>
                <small aria-live="polite">{move || {
                    if status.with(Option::is_some) || preview.with(Option::is_some) || (!images_only.get() && filter.with(|s| s.trim().is_empty())) {
                        return String::new();
                    }
                    let count = matching_files.with(Vec::len);
                    crate::i18n::text(if count == 1 { "1 match".into() } else { format!("{count} matches") })
                }}</small>
                <button class="button icon" type="button" aria-label=tr("Close file chooser") title=tr("Close file chooser")
                    on:click=move |_| cancel.run(())>{icon("x")}</button>
            </div>
            <div class="file-controls" hidden=move || preview.with(Option::is_some)>
            <div class="file-search">
                {icon("search")}
                <input type="search" node_ref=search prop:value=move || filter.get()
                    aria-label=tr("Filter files in this folder") placeholder=move || crate::i18n::text(if images_only.get() { "Filter images" } else { hint })
                    on:input=move |event| filter.set(event_target_value(&event))
                    on:keydown=move |event: KeyboardEvent| {
                        if event.key() == "Enter" && !event.is_composing() {
                            event.prevent_default();
                            event.stop_propagation();
                            if status.with_untracked(Option::is_none) {
                                matching_files.with_untracked(|files| {
                                    if let [only] = files.as_slice() { activate(only); }
                                });
                            }
                        }
                    } />
            </div>
            {can_browse_images.then(|| view! {
                <button class="button image-filter" type="button" aria-pressed=move || images_only.get().to_string()
                    title=tr("Show images in this folder and its subfolders")
                    on:click=move |_| {
                        images_only.update(|active| *active = !*active);
                        if images_only.get_untracked() { thumbnails.set(observer.is_some()); }
                    }>{icon("image")}{tr("Images")}</button>
            })}
            {observer.map(|_| view! {
                <div class="file-views" role="group" aria-label=tr("Image view")>
                    {[(true, "grid", "Thumbnails"), (false, "list", "List view")].into_iter().map(|(grid, symbol, label)| view! {
                        <button class="button icon" type="button" aria-pressed=move || (thumbnails.get() == grid).to_string()
                            title=tr(label) aria-label=tr(label) on:click=move |_| thumbnails.set(grid)>{icon(symbol)}</button>
                    }).collect_view()}
                </div>
            })}
            </div>
            {can_import.then(|| view! {
                <div class="file-import" hidden=move || preview.with(Option::is_some)>
                    <button class="button" type="button" disabled=importing
                        title=tr("Copy files from this computer into the folder shown here")
                        on:click=move |_| { if let Some(input) = import_input.get() { input.click(); } }
                    >{icon("file-plus")}{move || crate::i18n::text(if importing.get() { "Importing…" } else { "Import files…" })}</button>
                    <input type="file" multiple=true hidden=true node_ref=import_input accept=importable(kind)
                        aria-label=tr("Import files…")
                        on:change=move |event| {
                            let input: HtmlInputElement = event_target(&event);
                            let files: Vec<_> = input.files()
                                .map(|files| (0..files.length()).filter_map(|i| files.get(i)).collect())
                                .unwrap_or_default();
                            input.set_value("");
                            if !files.is_empty() { import(files); }
                        } />
                    {move || imported.get().map(|(message, failure)| view! {
                        <small role=if failure { "alert" } else { "status" }>{ui(message)}</small>
                    })}
                </div>
            })}
            <Show when=move || folders_only>
                <button class="button" type="button"
                    disabled=move || status.with(Option::is_some)
                    on:click=move |_| choose.run(directory.get_untracked())
                >{tr("Choose this folder")}</button>
            </Show>
            <div class="file-results" node_ref=results_pane hidden=move || preview.with(Option::is_some)>
                {move || status.get().map_or_else(|| {
                    let mut results = matching_files.get();
                    if let Some(observer) = observer { observer.with_value(IntersectionObserver::disconnect); }
                    if results.is_empty() {
                        let message = if images_only.get() { "No images match." } else if folders_only { "No folders match." } else { "No files or folders match." };
                        return view! { <p role="status">{ui(message)}</p> }.into_any();
                    }
                    let paths = recursive.get();
                    let grid = thumbnails.get() && results.iter().any(|row| row.is_image(kind));
                    let list = NodeRef::<leptos::html::Ul>::new();
                    if grid && let Some(observer) = observer {
                        results.sort_by_key(|row| row.is_image(kind));
                        list.on_load(move |ul| {
                            if let Ok(tiles) = ul.query_selector_all("[data-thumbnail]") {
                                observer.with_value(|observer| {
                                    for i in 0..tiles.length() {
                                        if let Some(tile) = tiles.item(i) { observer.observe(tile.unchecked_ref()); }
                                    }
                                });
                            }
                        });
                    }
                    view! {
                        <ul node_ref=list class:thumbnail-grid=grid aria-label=tr("Project files")>
                            {results.into_iter().map(|row| {
                                let entry = &row.file;
                                let name = entry.name.clone();
                                let folder = entry.target.is_none();
                                let tile = grid && row.is_image(kind);
                                let label = if folder { format!("Open {name}") }
                                    else if row.preview { format!("Preview {name}") }
                                    else { format!("Choose {name}") };
                                let parent = paths.then(|| entry.path.rsplit_once('/').map(|(p,_)| p.to_string())).flatten();
                                let path = entry.path.clone();
                                let graphic = if tile {
                                    view! {
                                        <span class="thumbnail" aria-hidden="true">
                                            {icon("image")}<span data-thumbnail=path.clone()></span>
                                        </span>
                                    }.into_any()
                                } else {
                                    let symbol = if folder { "folder" } else if row.is_image(kind) { "image" } else { "document" };
                                    icon(symbol).into_any()
                                };
                                let title = if tile {
                                    view! {
                                        <span class="file-label">{tile_label(name)}
                                            {parent.map(|path| view! { <small>{tile_label(path)}</small> })}
                                        </span>
                                    }.into_any()
                                } else {
                                    view! { <span>{name}{parent.map(|path| view! { <small>{path}</small> })}</span> }.into_any()
                                };
                                view! {
                                    <li class:image-tile=tile><button class="button file-entry" type="button" aria-label=ui(label) title=path
                                        on:click=move |_| activate(&row)>
                                        {graphic}
                                        {title}
                                        {folder.then(|| icon("chevron"))}
                                    </button></li>
                                }
                            }).collect_view()}
                        </ul>
                    }.into_any()
                }, |message| view! { <p role="status">{ui(message)}</p> }.into_any())}
            </div>
            {move || preview.get().zip(insert_image).map(|(file, insert)| {
                let area = NodeRef::<leptos::html::Div>::new();
                let focus = NodeRef::<leptos::html::Button>::new();
                focus.on_load(|button| { let _ = button.focus(); });
                let path = file.path.clone();
                area.on_load(move |host| media.render(&host, &path, false));
                view! {
                    <div class="file-preview">
                        <div node_ref=area></div>
                        <small>{file.path}</small>
                        <button class="button" type="button" node_ref=focus on:click=move |_| back()>{tr("Back to files")}</button>
                        <button class="button" type="button" on:click=move |_| insert.run(file.target.clone().unwrap_or_default())>{icon("image")}{tr("Insert image")}</button>
                    </div>
                }
            })}
        </div>
    }
}
