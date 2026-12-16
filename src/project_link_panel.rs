//! Pick a named AsciiDoc destination in another document in the shared link form.

use crate::i18n::tr;
use leptos::{html, prelude::*, task::spawn_local};
use wasm_bindgen::JsCast;
use web_sys::HtmlTemplateElement;

use crate::{
    include_panel::ProjectContext,
    project_chooser::ProjectFileChooser,
    reference_targets::{Destination, Kind},
    render, wysiwyg,
};

struct DocumentDestinations {
    path: String,
    title: String,
    targets: Vec<Destination>,
    editor_url: Option<String>,
}

fn document_file(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, extension)| ["adoc", "asciidoc", "asc", "ad"].contains(&extension))
}

pub(crate) fn reference_url(
    resources: &crate::project::Resources,
    owner: &str,
    target: &str,
) -> Option<String> {
    let (path, heading) = target.split_once('#').unwrap_or((target, ""));
    if !document_file(path) || path.starts_with('/') {
        return None;
    }
    let path = js_sys::decode_uri_component(path).ok()?.as_string()?;
    let url = resources.url(owner, &path)?;
    if heading.is_empty() {
        return Some(url);
    }
    let fragment = js_sys::encode_uri_component(heading).as_string()?;
    Some(format!("{url}#{fragment}"))
}

fn encode_path(path: &str) -> Option<String> {
    let segments: Option<Vec<_>> = path
        .split('/')
        .map(|part| {
            js_sys::encode_uri_component(part)
                .as_string()
                .map(|part| part.replace('\'', "%27"))
        })
        .collect();
    segments.map(|segments| segments.join("/"))
}

fn destinations(
    path: String,
    source: &str,
    editor_url: Option<String>,
    preview: render::Preview,
) -> Option<DocumentDestinations> {
    // Keep the other document inert while preparing its source-backed targets.
    let template: HtmlTemplateElement = document()
        .create_element("template")
        .ok()?
        .dyn_into()
        .ok()?;
    template.set_inner_html(&format!(
        "<div data-editor-reference-scan>{}</div>",
        preview.html
    ));
    let body = template
        .content()
        .query_selector("[data-editor-reference-scan]")
        .ok()??;
    wysiwyg::mark_editable(
        &body,
        source,
        &preview.paragraphs,
        &preview.headings,
        &preview.lists,
        &preview.verbatim,
    );
    let title = body
        .query_selector("#header h1")
        .ok()
        .flatten()
        .and_then(|title| title.text_content())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(&path).replace("%20", " "));
    Some(DocumentDestinations {
        path,
        title,
        targets: preview.reference_targets.shown_in(&body),
        editor_url,
    })
}

#[component]
pub(crate) fn ProjectLinkFields(
    owner: String,
    #[prop(optional_no_strip)] initial: Option<String>,
    target: RwSignal<String>,
    label: RwSignal<String>,
    document_link: RwSignal<bool>,
) -> impl IntoView {
    let project = expect_context::<ProjectContext>();
    let owner = StoredValue::new(owner);
    let browse_button = NodeRef::<html::Button>::new();
    let browsing = RwSignal::new(false);
    let loaded = RwSignal::new(None::<DocumentDestinations>);
    let status = RwSignal::new(None::<String>);
    let request = RwSignal::new(0_u64);
    let suggested_label = StoredValue::new(None::<String>);
    let suggest_label = move |title: &str| {
        let current = label.get_untracked();
        if current.trim().is_empty()
            || suggested_label.with_value(|previous| previous.as_ref() == Some(&current))
        {
            suggested_label.set_value(Some(title.to_owned()));
            label.set(title.to_owned());
        }
    };
    let close_chooser = move |_| {
        browsing.set(false);
        if let Some(button) = browse_button.get_untracked() {
            let _ = button.focus();
        }
    };

    let load_file = move |path: String, authored_path: String, choose: bool| {
        request.update(|counter| *counter += 1);
        let pending = request.get_untracked();
        let Some(resources) = project.get_value() else {
            return;
        };
        let owner = owner.get_value();
        let url = resources.url(&owner, &path);
        let target_at_choice = target.get_untracked();
        loaded.set(None);
        status.set(Some("Finding destinations…".into()));
        spawn_local(async move {
            let result = resources.read(&owner, &path).await;
            if request.try_get_untracked() != Some(pending) {
                return;
            }
            let Ok(file) = result else {
                status.set(Some("Could not read the selected project document.".into()));
                return;
            };
            let current = || request.try_get_untracked() == Some(pending);
            let project = crate::include_edit::compose::Composition::new(file.document);
            let Some((preview, incomplete)) = project
                .linked_preview(&resources, &file.source, current)
                .await
            else {
                return;
            };
            let Some(destinations) = destinations(authored_path, &file.source, url, preview) else {
                status.set(Some(
                    "Could not identify destinations in this document.".into(),
                ));
                return;
            };
            if choose && target.get_untracked() == target_at_choice {
                // Preserve an existing spelling and anchor when browsing back to the same file.
                if target
                    .with_untracked(|current| current.split('#').next() != Some(&destinations.path))
                {
                    target.set(destinations.path.clone());
                }
                suggest_label(&destinations.title);
                document_link.set(true);
            }
            status.set(incomplete.then(|| {
                "Some included files could not be opened. Only visible destinations are listed."
                    .into()
            }));
            loaded.set(Some(destinations));
        });
    };
    Effect::new(move |_| {
        if let Some(initial) = &initial {
            let path = initial.split('#').next().unwrap_or_default();
            if document_file(path)
                && let Ok(decoded) = js_sys::decode_uri_component(path)
                && let Some(decoded) = decoded.as_string()
            {
                load_file(decoded, path.to_owned(), false);
            }
        }
    });

    let choose_file = move |path: String| {
        close_chooser(());
        if let Some(authored) = encode_path(&path) {
            load_file(path, authored, true);
        }
    };

    view! {
        <div class="project-link-fields">
            <button type="button" class="button" node_ref=browse_button
                aria-expanded=move || if browsing.get() { "true" } else { "false" }
                on:click=move |_| browsing.set(true)>
                {tr("Choose project document")}
            </button>
            <Show when=move || browsing.get()>
                <ProjectFileChooser owner=owner.get_value() filter_target=document_file
                    choose=Callback::new(choose_file) cancel=Callback::new(close_chooser) />
            </Show>
            {move || status.get().map(|message| view! { <span role="status">{crate::i18n::ui(message)}</span> })}
            {move || loaded.with(|file| {
                let file = file.as_ref()?;
                let entire_document = format!("Entire document ({})", file.title);
                let path = file.path.clone();
                let expected_path = path.clone();
                let editor_url = file.editor_url.clone();
                let destination_url = move || target.with(|current| {
                    let editor_url = editor_url.as_ref()?;
                    let (path, heading) = current.split_once('#').unwrap_or((current, ""));
                    if path != expected_path {
                        return None;
                    }
                    if heading.is_empty() {
                        return Some(editor_url.clone());
                    }
                    let fragment = js_sys::encode_uri_component(heading).as_string()?;
                    Some(format!("{editor_url}#{fragment}"))
                });
                let selected = move || target.with(|current| {
                    current.split_once('#')
                        .filter(|(current_path, _)| *current_path == path)
                        .map_or_else(String::new, |(_, fragment)| fragment.to_owned())
                });
                let imported = untrack(&selected);
                let unknown = !imported.is_empty()
                    && !file.targets.iter().any(|destination| destination.address[1..] == imported);
                let entire_document_selected = selected.clone();
                Some(view! {
                    <label>
                        {tr("Destination in project document")}
                        <select on:change=move |event| {
                            let selected = event_target_value(&event);
                            loaded.with_untracked(|loaded| {
                                let Some(file) = loaded else { return };
                                let destination = file.targets.iter().find(|destination| &destination.address[1..] == selected);
                                target.set(destination.map_or_else(|| file.path.clone(), |destination| format!("{}{}", file.path, destination.address)));
                                document_link.set(true);
                                suggest_label(destination.map_or(file.title.as_str(), |destination| destination.label.as_str()));
                            });
                        }>
                            <option value="" selected=move || entire_document_selected().is_empty()>{entire_document}</option>
                            {unknown.then(|| {
                                let current = imported.clone();
                                let selected = selected.clone();
                                view! { <option value=imported.clone() selected=move || selected() == current>{tr("Current destination")}</option> }
                            })}
                            {Kind::ALL.into_iter().filter_map(|kind| {
                                let mut choices = file.targets.iter().filter(|destination| destination.kind == kind).peekable();
                                choices.peek()?;
                                let options = choices.map(|destination| {
                                    let value = destination.address[1..].to_owned();
                                    let current = value.clone();
                                    let selected = selected.clone();
                                    view! { <option value=value selected=move || selected() == current>{destination.label.clone()}</option> }
                                }).collect_view();
                                Some(view! { <optgroup label=crate::i18n::ui(kind.group())>{options}</optgroup> })
                            }).collect_view()}
                        </select>
                    </label>
                    {unknown.then(|| {
                        let selected = selected.clone();
                        view! {
                            <Show when=move || selected() == imported>
                                <span role="status">{tr("The current destination is not visible in this document's preview.")}</span>
                            </Show>
                        }
                    })}
                    {move || destination_url().map(|url| view! {
                        <a class="button" data-open-document="" href=url target="_blank" rel="noopener">{tr("Open linked document")}</a>
                    })}
                })
            })}
        </div>
    }
}
