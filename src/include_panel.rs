//! Visual form for adding or changing an include in the current document.

use crate::i18n::{tr, ui};
use leptos::prelude::*;
use web_sys::KeyboardEvent;

use crate::{
    include_edit::{
        self, IncludePlacement, IncludeProperties, LineSelection, MissingInclude, TagRule,
    },
    project::{ProjectFileChoice, ProjectFileKind, Resources},
};

// Capture the mount's ports when the panel is constructed. Event handlers
// and asynchronous continuations must never depend on the active owner.
pub(crate) type ProjectContext = StoredValue<Option<Resources>, LocalStorage>;

#[component]
pub(crate) fn IncludePanel(
    initial: IncludeProperties,
    editing: bool,
    browse: bool,
    apply: Callback<(IncludeProperties, IncludePlacement), Result<(), String>>,
    cancel: Callback<()>,
    #[prop(optional)] remove: Option<Callback<(), Result<(), String>>>,
    #[prop(optional_no_strip)] resolved_target: Option<String>,
    #[prop(optional_no_strip)] lookup_owner: Option<String>,
) -> impl IntoView {
    let project = expect_context::<ProjectContext>();
    let label = if editing {
        "Edit include"
    } else {
        "Insert include"
    };
    let action = if editing {
        "Apply include changes"
    } else {
        "Insert include"
    };
    let original_target = StoredValue::new(initial.target.clone());
    let settings = RwSignal::new(initial);
    let display = RwSignal::new(String::new());
    let language = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let target_input = NodeRef::<leptos::html::Input>::new();
    let browse_button = NodeRef::<leptos::html::Button>::new();
    let browsing = RwSignal::new(false);
    Effect::new(move |_| {
        if let Some(input) = target_input.get() {
            let _ = input.focus();
        }
    });
    let has_scoped_lookup = browse && lookup_owner.is_some();
    let lookup = StoredValue::new((lookup_owner, resolved_target));
    let tags = RwSignal::new(Vec::<String>::new());
    let target_line_count = RwSignal::new(None::<usize>);
    let tag_status = RwSignal::new(None::<String>);
    let lookup_request = RwSignal::new(0_u64);
    let selected_tag = RwSignal::new(String::new());
    let include_tag = RwSignal::new(true);
    let read_tags = move || {
        let target = settings.with_untracked(|properties| properties.target.clone());
        let resolved = lookup.with_value(|(owner, existing)| {
            let unchanged = original_target.with_value(|original| original == &target);
            let target = existing.as_ref().filter(|_| unchanged).unwrap_or(&target);
            Some((owner.clone()?, target.clone()))
        });
        let Some((owner, target)) = resolved else {
            tag_status.set(Some("Choose a local project file to find its tags.".into()));
            return;
        };
        lookup_request.update(|request| *request += 1);
        let request = lookup_request.get_untracked();
        tags.set(Vec::new());
        target_line_count.set(None);
        selected_tag.set(String::new());
        tag_status.set(Some("Finding tags…".into()));
        let Some(resources) = project.get_value() else {
            return;
        };
        leptos::task::spawn_local(async move {
            let result = resources.read(&owner, &target).await;
            if lookup_request.try_get_untracked() != Some(request) {
                return;
            }
            match result {
                Ok(file) => {
                    let found = include_edit::paired_tags(&file.source);
                    target_line_count.set(Some(file.source.lines().count()));
                    tag_status.set(
                        found
                            .is_empty()
                            .then(|| "This file has no complete tagged regions.".into()),
                    );
                    tags.set(found);
                }
                Err(_) => tag_status.set(Some("Could not read the tags in this file.".into())),
            }
        });
    };
    if editing && has_scoped_lookup {
        Effect::new(move |_| read_tags());
    }
    let cancel_browsing = move |_| {
        browsing.set(false);
        if let Some(button) = browse_button.get_untracked() {
            let _ = button.focus();
        }
    };
    let choose_project_file = move |target: String| {
        let matches_original =
            lookup.with_value(|(_, resolved)| resolved.as_ref() == Some(&target));
        settings.update(|properties| {
            properties.target = if matches_original {
                original_target.get_value()
            } else {
                target
            };
        });
        browsing.set(false);
        read_tags();
        if let Some(input) = target_input.get_untracked() {
            let _ = input.focus();
        }
    };

    view! {
        <form class="panel authoring-panel" aria-label=ui(label)
            on:submit=move |event| {
                event.prevent_default();
                let placement = display.with_untracked(|display| match display.as_str() {
                    "source" => IncludePlacement::SourceCode(language.get_untracked()),
                    "literal" => IncludePlacement::Literal,
                    _ => IncludePlacement::Document,
                });
                match apply.run((settings.get_untracked(), placement)) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    event.stop_propagation();
                    cancel.run(());
                }
            }
        >
            <label>
                {tr("File path or URL")}
                <input type="text" required node_ref=target_input spellcheck="false" autocapitalize="off"
                    placeholder="topics/chapter.adoc"
                    prop:value=move || settings.with(|value| value.target.clone())
                    on:input=move |event| {
                        lookup_request.update(|request| *request += 1);
                        tags.set(Vec::new());
                        target_line_count.set(None);
                        selected_tag.set(String::new());
                        tag_status.set(None);
                        settings.update(|value| value.target = event_target_value(&event));
                    } />
            </label>
            {has_scoped_lookup.then(|| view! {
                <button class="button" type="button" node_ref=browse_button
                    aria-expanded=move || if browsing.get() { "true" } else { "false" }
                    on:click=move |_| if browsing.get_untracked() { cancel_browsing(()) } else { browsing.set(true) }
                >{tr("Choose project file")}</button>
            })}
            {move || browsing.get().then(|| lookup.with_value(|(owner, _)| owner.clone())).flatten()
                .map(|owner| view! {
                    <ProjectFileChooser owner kind=ProjectFileKind::Source
                        choose=Callback::new(choose_project_file) cancel=Callback::new(cancel_browsing) />
                })}
            {(!editing).then(|| view! {
                <label>
                    {tr("Display included content as")}
                    <select on:change=move |event| display.set(event_target_value(&event))>
                        <option value="">{tr("Document content")}</option>
                        <option value="source">{tr("Source code block")}</option>
                        <option value="literal">{tr("Literal text block")}</option>
                    </select>
                </label>
                <Show when=move || display.with(|display| display == "source")>
                    <label>
                        {tr("Code language")}
                        <input type="text" spellcheck="false" autocapitalize="off" placeholder=tr("Optional")
                            prop:value=move || language.get()
                            on:input=move |event| language.set(event_target_value(&event)) />
                    </label>
                </Show>
            })}
            {has_scoped_lookup.then(|| view! {
                <div role="group" aria-label=tr("Tag selection")>
                    <div class="authoring-actions">
                        <button class="button" type="button" on:click=move |_| read_tags()>{tr("Find tags")}</button>
                        <label>
                            {tr("Tag rule action")}
                            <select aria-label=tr("Tag rule action")
                                on:change=move |event| include_tag.set(event_target_value(&event) == "include")>
                                <option value="include">{tr("Include")}</option>
                                <option value="exclude">{tr("Exclude")}</option>
                            </select>
                        </label>
                        <label>
                            {tr("Tag or region")}
                            <select aria-label=tr("Tag or region") prop:value=move || selected_tag.get()
                                on:change=move |event| selected_tag.set(event_target_value(&event))>
                                <option value="">{tr("Choose a region")}</option>
                                <option value="*">{tr("All tagged regions")}</option>
                                <option value="**">{tr("Whole file without tag markers")}</option>
                                {move || tags.get().into_iter().map(|name| {
                                    let label = name.clone();
                                    view! { <option value=name>{label}</option> }
                                }).collect_view()}
                            </select>
                        </label>
                        <button class="button" type="button"
                            disabled=move || {
                                let selector = selected_tag.get();
                                selector.is_empty() || settings.with(|value| include_edit::visual_tag_rules(&value.tags)
                                    .is_none_or(|rules| rules.iter().any(|rule| rule.selector == selector)))
                            }
                            on:click=move |_| {
                                let selector = selected_tag.get_untracked();
                                let include = include_tag.get_untracked();
                                change_rules(settings, |rules| rules.push(TagRule { selector, include }));
                                selected_tag.set(String::new());
                            }>{tr("Add tag rule")}</button>
                    </div>
                    {move || tag_status.get().map(|message| view! { <p role="status">{crate::i18n::ui(message)}</p> })}
                    {move || settings.with(|value| include_edit::visual_tag_rules(&value.tags)).map_or_else(
                        || view! {
                            <div class="authoring-actions">
                                <span>{tr("The existing tag filter is preserved.")}</span>
                                <button class="button" type="button"
                                    on:click=move |_| settings.update(|value| value.tags.clear())
                                >{tr("Replace tag filter")}</button>
                            </div>
                        }.into_any(),
                        |rules| {
                            let count = rules.len();
                            view! {
                                <ul aria-label=tr("Tag selection rules")>
                                    {rules.into_iter().enumerate().map(|(index, rule)| {
                                        let label = rule.label();
                                        view! {
                                            <li class="authoring-actions">
                                                <span>{label.clone()}</span>
                                                <button class="button" type="button" disabled=index == 0
                                                    aria-label=crate::i18n::ui(format!("Move {label} up"))
                                                    on:click=move |_| change_rules(settings, |rules| rules.swap(index, index - 1))
                                                >{tr("Move up")}</button>
                                                <button class="button" type="button" disabled=index + 1 == count
                                                    aria-label=crate::i18n::ui(format!("Move {label} down"))
                                                    on:click=move |_| change_rules(settings, |rules| rules.swap(index, index + 1))
                                                >{tr("Move down")}</button>
                                                <button class="button" type="button" aria-label=crate::i18n::ui(format!("Change action for {label}"))
                                                    on:click=move |_| change_rules(settings, |rules| { rules[index].include = !rules[index].include; })
                                                >{tr("Change action")}</button>
                                                <button class="button" type="button" aria-label=crate::i18n::ui(format!("Remove {label}"))
                                                    on:click=move |_| change_rules(settings, |rules| { rules.remove(index); })
                                                >{tr("Remove")}</button>
                                            </li>
                                        }
                                    }).collect_view()}
                                </ul>
                            }.into_any()
                        }
                    )}
                </div>
            })}
            {if has_scoped_lookup {
                view! { <details><summary>{tr("Advanced tag filter")}</summary>{tag_expression(settings)}</details> }.into_any()
            } else {
                tag_expression(settings).into_any()
            }}
            <IncludeLinePicker settings line_count=target_line_count />
            {if has_scoped_lookup {
                view! { <details><summary>{tr("Advanced line filter")}</summary>{line_expression(settings)}</details> }.into_any()
            } else {
                line_expression(settings).into_any()
            }}
            {heading_nesting(settings)}
            {if has_scoped_lookup {
                view! { <details><summary>{tr("Advanced heading offset")}</summary>{heading_offset_expression(settings)}</details> }.into_any()
            } else {
                heading_offset_expression(settings).into_any()
            }}
            {content_indentation(settings)}
            {if has_scoped_lookup {
                view! { <details><summary>{tr("Advanced indentation")}</summary>{indentation_expression(settings)}</details> }.into_any()
            } else {
                indentation_expression(settings).into_any()
            }}
            <label>
                {tr("Encoding")}
                <input type="text" spellcheck="false" placeholder=tr("UTF-8")
                    prop:value=move || settings.with(|value| value.encoding.clone())
                    on:input=move |event| settings.update(|value| value.encoding = event_target_value(&event)) />
            </label>
            <label class="table-option">
                <input type="checkbox" aria-label=tr("Allow a missing file")
                    prop:checked=move || settings.with(|value| value.missing_file == MissingInclude::Optional)
                    disabled=move || settings.with(|value| value.missing_file == MissingInclude::Preserve)
                    on:change=move |event| settings.update(|value| {
                        value.missing_file = if event_target_checked(&event) { MissingInclude::Optional } else { MissingInclude::Required };
                    }) />
                {tr("Allow a missing file")}
            </label>
            <Show when=move || settings.with(|value| value.missing_file == MissingInclude::Preserve)>
                <p>{tr("The existing optional setting is preserved.")}</p>
            </Show>
            <Show when=move || settings.with(|value| !value.tags.trim().is_empty() && !value.lines.trim().is_empty())>
                <p role="status">{tr("Line ranges take precedence when both filters are set.")}</p>
            </Show>
            <div class="authoring-actions">
                <button class="button" type="submit">{ui(action)}</button>
                {move || {
                    let target = settings.with(|value| value.target.clone());
                    lookup.with_value(|(owner, existing)| {
                        if original_target.with_value(|original| original == &target)
                            && let Some(path) = existing
                        {
                            return project.get_value()?.url(owner.as_deref()?, path);
                        }
                        target_line_count.get()?;
                        project.get_value()?.url(owner.as_deref()?, &target)
                    }).map(|url| view! {
                        <a class="button" href=url target="_blank" rel="noopener">{tr("Open included file")}</a>
                    })
                }}
                {remove.filter(|_| editing).map(|remove| view! {
                    <button class="button danger" type="button" on:click=move |_| {
                        match remove.run(()) {
                            Ok(()) => cancel.run(()),
                            Err(message) => error.set(Some(message)),
                        }
                    }>{tr("Remove include")}</button>
                })}
                <button class="button" type="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            </div>
            {move || error.get().map(|message| view! { <p class="authoring-error" role="alert">{ui(message)}</p> })}
        </form>
    }
}

#[component]
pub(crate) fn ProjectFileChooser(
    owner: String,
    choose: Callback<String>,
    cancel: Callback<()>,
    #[prop(optional)] filter_target: Option<fn(&str) -> bool>,
    #[prop(optional)] kind: ProjectFileKind,
    #[prop(optional)] folders_only: bool,
) -> impl IntoView {
    let owner = StoredValue::new(owner);
    let project = expect_context::<ProjectContext>();
    let directory = RwSignal::new(String::new());
    let filter = RwSignal::new(String::new());
    let entries = RwSignal::new(Vec::<ProjectFileChoice>::new());
    let matching_files = Memo::new(move |_| {
        let query = filter.get().to_lowercase();
        entries
            .get()
            .into_iter()
            .filter(|entry| {
                entry.name.to_lowercase().contains(&query)
                    && (!folders_only || entry.target.is_none())
                    && filter_target.is_none_or(|filter| entry.target.as_deref().is_none_or(filter))
            })
            .collect::<Vec<_>>()
    });
    let request = RwSignal::new(0_u64);
    let status = RwSignal::new(None::<String>);
    let search = NodeRef::<leptos::html::Input>::new();
    let open = move |folder: String| {
        let owner = owner.get_value();
        request.update(|current| *current += 1);
        let pending = request.get_untracked();
        status.set(Some("Loading project files…".into()));
        let Some(catalog) = project.get_value().and_then(|resources| resources.catalog) else {
            status.set(Some("Project browsing is unavailable.".into()));
            return;
        };
        leptos::task::spawn_local(async move {
            let result = catalog.list(&owner, &folder, kind).await;
            if request.try_get_untracked() != Some(pending) {
                return;
            }
            match result {
                Ok(files) => {
                    filter.set(String::new());
                    directory.set(folder);
                    entries.set(files);
                    status.set(None);
                    if let Some(input) = search.get_untracked() {
                        let _ = input.focus();
                    }
                }
                Err(message) => status.set(Some(message)),
            }
        });
    };
    Effect::new(move |_| open(String::new()));
    let activate = move |entry: &ProjectFileChoice| {
        if let Some(target) = &entry.target {
            choose.run(target.clone());
        } else {
            open(entry.path.clone());
        }
    };

    view! {
        <div role="group" aria-label=tr("Project file chooser")
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    event.stop_propagation();
                    cancel.run(());
                }
            }>
            <p>{move || directory.with(|folder| if folder.is_empty() { crate::i18n::text("Project root") } else { folder.clone() })}</p>
            <div class="authoring-actions">
                <button class="button" type="button" disabled=move || directory.with(String::is_empty)
                    on:click=move |_| {
                        let parent = directory.with_untracked(|folder| folder.rsplit_once('/').map_or("", |(parent, _)| parent).to_owned());
                        open(parent);
                    }>{tr("Up one folder")}</button>
                <label>
                    {tr("Filter files in this folder")}
                    <input type="search" node_ref=search prop:value=move || filter.get()
                        on:input=move |event| filter.set(event_target_value(&event))
                        on:keydown=move |event: KeyboardEvent| {
                            if event.key() == "Enter" && !event.is_composing() {
                                event.prevent_default();
                                event.stop_propagation();
                                if status.with_untracked(Option::is_none) {
                                    matching_files.with_untracked(|files| {
                                        if let [only] = files.as_slice() {
                                            activate(only);
                                        }
                                    });
                                }
                            }
                        } />
                </label>
                <button class="button" type="button" on:click=move |_| cancel.run(())>{tr("Close file chooser")}</button>
                <Show when=move || folders_only>
                    <button class="button" type="button"
                        disabled=move || status.with(Option::is_some)
                        on:click=move |_| choose.run(directory.get_untracked())
                    >{tr("Choose this folder")}</button>
                </Show>
            </div>
            {move || status.get().map_or_else(|| {
                let results = matching_files.get();
                if results.is_empty() {
                    let message = if folders_only { "No folders match." } else { "No files or folders match." };
                    return view! { <p role="status">{crate::i18n::ui(message)}</p> }.into_any();
                }
                view! {
                    <ul class="outline-actions" aria-label=tr("Project files")>
                        {results.into_iter().map(|entry| {
                            let name = entry.name.clone();
                            let label = if entry.target.is_some() { format!("Choose {name}") } else { format!("Open {name}") };
                            view! {
                                <li><button class="button" type="button" aria-label=ui(label)
                                    on:click=move |_| activate(&entry)>{name}</button></li>
                            }
                        }).collect_view()}
                    </ul>
                }.into_any()
            }, |message| view! { <p role="status">{crate::i18n::ui(message)}</p> }.into_any())}
        </div>
    }
}

#[component]
pub(crate) fn ProjectAssetPicker(
    owner: String,
    #[prop(into)] label: String,
    choose: Callback<String>,
    #[prop(default = ProjectFileKind::Image)] kind: ProjectFileKind,
    #[prop(default = false)] folders_only: bool,
) -> impl IntoView {
    let owner = StoredValue::new(owner);
    let open = RwSignal::new(false);
    let browse = NodeRef::<leptos::html::Button>::new();
    let close = move |()| {
        open.set(false);
        if let Some(button) = browse.get_untracked() {
            let _ = button.focus();
        }
    };
    view! {
        <div class="project-image-chooser">
            <button type="button" class="button" node_ref=browse
                aria-expanded=move || if open.get() { "true" } else { "false" }
                on:click=move |_| open.set(true)
            >{ui(label)}</button>
            <Show when=move || open.get()>
                <ProjectFileChooser owner=owner.get_value() kind folders_only
                    choose=Callback::new(move |path| { close(()); choose.run(path); })
                    cancel=Callback::new(close) />
            </Show>
        </div>
    }
}

#[component]
pub(crate) fn ProjectImageFolder(owner: String, directory: RwSignal<String>) -> impl IntoView {
    let owner = StoredValue::new(owner);
    let open = RwSignal::new(false);
    let browse = NodeRef::<leptos::html::Button>::new();
    let close = move |()| {
        open.set(false);
        if let Some(button) = browse.get_untracked() {
            let _ = button.focus();
        }
    };
    view! {
        <div class="project-image-chooser">
            <button type="button" class="button" node_ref=browse
                aria-expanded=move || if open.get() { "true" } else { "false" }
                on:click=move |_| open.set(true)
            >{tr("Browse project folders…")}</button>
            <Show when=move || open.get()>
                <ProjectFileChooser owner=owner.get_value() kind=ProjectFileKind::Image
                    folders_only=true
                    choose=Callback::new(move |path: String| {
                        if let Some(target) = owner.with_value(|owner| crate::project_images::folder_target(owner, &path)) {
                            directory.set(target);
                        }
                        close(());
                    })
                    cancel=Callback::new(close) />
            </Show>
        </div>
    }
}

#[component]
fn IncludeLinePicker(
    settings: RwSignal<IncludeProperties>,
    line_count: RwSignal<Option<usize>>,
) -> impl IntoView {
    let format_hint = StoredValue::new(settings.with_untracked(|value| value.lines.clone()));
    let kind = RwSignal::new("single".to_owned());
    let first = RwSignal::new(String::new());
    let last = RwSignal::new(String::new());
    let editing = RwSignal::new(None::<usize>);
    let first_input = NodeRef::<leptos::html::Input>::new();
    let reset = move || {
        editing.set(None);
        first.set(String::new());
        last.set(String::new());
    };
    let chosen = move || {
        let LineSelection::Single(start) = LineSelection::parse(&first.get())? else {
            return None;
        };
        match kind.get().as_str() {
            "single" => Some(LineSelection::Single(start)),
            "end" => Some(LineSelection::ThroughEnd(start)),
            "range" => {
                let LineSelection::Single(end) = LineSelection::parse(&last.get())? else {
                    return None;
                };
                (end >= start).then_some(LineSelection::Range(start, end))
            }
            _ => None,
        }
    };
    let edit = move |index, selection| {
        let (mode, start, end) = match selection {
            LineSelection::Single(start) => ("single", start, None),
            LineSelection::Range(start, last) => ("range", start, Some(last)),
            LineSelection::ThroughEnd(start) => ("end", start, None),
        };
        kind.set(mode.to_owned());
        first.set(start.to_string());
        last.set(end.map_or_else(String::new, |line| line.to_string()));
        editing.set(Some(index));
        if let Some(input) = first_input.get_untracked() {
            let _ = input.focus();
        }
    };
    view! {
        <div role="group" aria-label=tr("Line selection")>
            {move || line_count.get().map(|count| view! { <p>{crate::i18n::ui(format!("This file has {count} lines."))}</p> })}
            {move || settings.with(|value| include_edit::visual_line_selections(&value.lines)).map_or_else(
                || view! {
                    <div class="authoring-actions">
                        <span>{tr("The existing line filter is preserved.")}</span>
                        <button class="button" type="button" on:click=move |_| {
                            settings.update(|value| value.lines.clear());
                            reset();
                        }>{tr("Replace line filter")}</button>
                    </div>
                }.into_any(),
                |selections| view! {
                    <ul aria-label=tr("Selected lines")>
                        {selections.into_iter().enumerate().map(|(index, (_, selection))| {
                            let label = selection.label();
                            let edit_label = format!("Edit {label}");
                            let remove_label = format!("Remove {label}");
                            view! {
                                <li class="authoring-actions">
                                    <span>{label}</span>
                                    <button class="button" type="button" aria-label=edit_label
                                        on:click=move |_| edit(index, selection)>{tr("Edit")}</button>
                                    <button class="button" type="button" aria-label=remove_label
                                        on:click=move |_| {
                                            change_line_selections(settings, format_hint, |rows| { rows.remove(index); });
                                            reset();
                                        }>{tr("Remove")}</button>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                }.into_any()
            )}
            <div class="authoring-actions">
                <label>
                    {tr("Line selection type")}
                    <select aria-label=tr("Line selection type") prop:value=move || kind.get()
                        on:change=move |event| kind.set(event_target_value(&event))>
                        <option value="single">{tr("Single line")}</option>
                        <option value="range">{tr("Range")}</option>
                        <option value="end">{tr("Through the end of the file")}</option>
                    </select>
                </label>
                <label>
                    {tr("First line")}
                    <input type="text" inputmode="numeric" node_ref=first_input
                        prop:value=move || first.get()
                        on:input=move |event| first.set(event_target_value(&event)) />
                </label>
                <Show when=move || kind.with(|mode| mode == "range")>
                    <label>
                        {tr("Through line")}
                        <input type="text" inputmode="numeric" prop:value=move || last.get()
                            on:input=move |event| last.set(event_target_value(&event)) />
                    </label>
                </Show>
                <button class="button" type="button" disabled=move || chosen().is_none()
                    || settings.with(|value| include_edit::visual_line_selections(&value.lines).is_none())
                    on:click=move |_| {
                        let Some(selection) = chosen() else { return; };
                        let index = editing.get_untracked();
                        change_line_selections(settings, format_hint, |rows| {
                            let entry = (selection.value(), selection);
                            if let Some(row) = index.and_then(|index| rows.get_mut(index)) {
                                if row.1 != selection {
                                    *row = entry;
                                }
                            } else {
                                rows.push(entry);
                            }
                        });
                        reset();
                    }>{move || crate::i18n::text(if editing.get().is_some() { "Update selection" } else { "Add selection" })}</button>
                <Show when=move || editing.get().is_some()>
                    <button class="button" type="button" on:click=move |_| reset()>{tr("Cancel selection")}</button>
                </Show>
            </div>
        </div>
    }
}

fn line_expression(settings: RwSignal<IncludeProperties>) -> impl IntoView {
    view! {
        <label>
            {tr("Line ranges")}
            <input type="text" spellcheck="false" placeholder="1;5..12"
                prop:value=move || settings.with(|value| value.lines.clone())
                on:input=move |event| settings.update(|value| value.lines = event_target_value(&event)) />
        </label>
    }
}

fn heading_nesting(settings: RwSignal<IncludeProperties>) -> impl IntoView {
    let current = move || settings.with(|value| visual_heading_offset(&value.level_offset));
    view! {
        <label>
            {tr("Heading nesting")}
            <select aria-label=tr("Heading nesting") prop:value=current
                on:change=move |event| {
                    let selection = event_target_value(&event);
                    if selection != "preserve" {
                        settings.update(|value| value.level_offset = selection);
                    }
                }>
                <option value="">{tr("Keep current nesting")}</option>
                <option value="preserve" hidden=move || current() != "preserve">{tr("Keep the existing offset")}</option>
                <optgroup label=tr("Relative to the current nesting")>
                    {[-1, 1].into_iter().flat_map(|direction| (1..=5).map(move |count| (direction, count)))
                        .map(|(direction, count)| {
                            let value = format!("{:+}", count * direction);
                            let unit = if count == 1 { "level" } else { "levels" };
                            let adjustment = if direction < 0 { "higher" } else { "deeper" };
                            let label = format!("Move headings {count} {unit} {adjustment}");
                            view! { <option value=value>{ui(label)}</option> }
                        }).collect_view()}
                </optgroup>
                <optgroup label=tr("Fixed offset")>
                    {(0..=5).map(|count| {
                        let value = count.to_string();
                        let unit = if count == 1 { "level" } else { "levels" };
                        let label = format!("Use a fixed offset of {count} {unit}");
                        view! { <option value=value>{ui(label)}</option> }
                    }).collect_view()}
                </optgroup>
            </select>
        </label>
    }
}

fn visual_heading_offset(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return String::new();
    }
    let Ok(value @ -5..=5) = raw.parse::<i8>() else {
        return "preserve".into();
    };
    if raw.starts_with(['+', '-']) {
        if value == 0 {
            "preserve".into()
        } else {
            format!("{value:+}")
        }
    } else {
        value.to_string()
    }
}

fn heading_offset_expression(settings: RwSignal<IncludeProperties>) -> impl IntoView {
    view! {
        <label>
            {tr("Heading offset")}
            <input type="text" spellcheck="false" placeholder="+1"
                prop:value=move || settings.with(|value| value.level_offset.clone())
                on:input=move |event| settings.update(|value| value.level_offset = event_target_value(&event)) />
        </label>
    }
}

fn content_indentation(settings: RwSignal<IncludeProperties>) -> impl IntoView {
    let editing_spaces = RwSignal::new(false);
    let current = move || {
        settings.with(|value| {
            let indent = value.indent.trim();
            if indent.is_empty() {
                return if editing_spaces.get() {
                    "fixed"
                } else {
                    "source"
                };
            }
            if indent.bytes().all(|byte| byte.is_ascii_digit()) {
                match indent.parse::<u32>() {
                    Ok(0) => return "strip",
                    Ok(_) => return "fixed",
                    Err(_) => {}
                }
            }
            "preserve"
        })
    };
    view! {
        <div class="authoring-actions">
            <label>
                {tr("Content indentation")}
                <select aria-label=tr("Content indentation") prop:value=current
                    on:change=move |event| {
                        let option = event_target_value(&event);
                        let next = match option.as_str() {
                            "source" => "",
                            "strip" => "0",
                            "fixed" => "2",
                            _ => return,
                        };
                        editing_spaces.set(option == "fixed");
                        settings.update(|value| value.indent = next.into());
                    }>
                    <option value="source">{tr("Keep source indentation")}</option>
                    <option value="strip">{tr("Remove common leading spaces")}</option>
                    <option value="fixed">{tr("Set a number of spaces")}</option>
                    <option value="preserve" hidden=move || current() != "preserve">{tr("Keep the existing indentation")}</option>
                </select>
            </label>
            <Show when=move || current() == "fixed">
                <label>
                    {tr("Indentation spaces")}
                    <input type="number" min="1" required prop:value=move || settings.with(|value| value.indent.clone())
                        on:input=move |event| {
                            editing_spaces.set(true);
                            settings.update(|value| value.indent = event_target_value(&event));
                        } />
                </label>
            </Show>
        </div>
    }
}

fn indentation_expression(settings: RwSignal<IncludeProperties>) -> impl IntoView {
    view! {
        <label>
            {tr("Indentation")}
            <input type="text" inputmode="numeric" placeholder=tr("Use source indentation")
                prop:value=move || settings.with(|value| value.indent.clone())
                on:input=move |event| settings.update(|value| value.indent = event_target_value(&event)) />
        </label>
    }
}

fn change_line_selections(
    settings: RwSignal<IncludeProperties>,
    format_hint: StoredValue<String>,
    change: impl FnOnce(&mut Vec<(String, LineSelection)>),
) {
    settings.update(|value| {
        if let Some(mut rows) = include_edit::visual_line_selections(&value.lines) {
            change(&mut rows);
            value.lines = if value.lines.contains([',', ';']) {
                include_edit::line_selections_value(&rows, &value.lines)
            } else {
                format_hint.with_value(|hint| include_edit::line_selections_value(&rows, hint))
            };
        }
    });
}

fn tag_expression(settings: RwSignal<IncludeProperties>) -> impl IntoView {
    view! {
        <label>
            {tr("Tags")}
            <input type="text" spellcheck="false" placeholder="chapter;!draft"
                prop:value=move || settings.with(|value| value.tags.clone())
                on:input=move |event| settings.update(|value| value.tags = event_target_value(&event)) />
        </label>
    }
}

fn change_rules(settings: RwSignal<IncludeProperties>, change: impl FnOnce(&mut Vec<TagRule>)) {
    settings.update(|value| {
        if let Some(mut rules) = include_edit::visual_tag_rules(&value.tags) {
            change(&mut rules);
            value.tags = include_edit::tag_rule_value(&rules, &value.tags);
        }
    });
}
