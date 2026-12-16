//! The visual editor for a named inline icon already in a document.

use crate::i18n::{tr, ui};
use leptos::{html, prelude::*};
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, KeyboardEvent};

use crate::{
    authoring_panel::LinkBehaviorFields,
    font_icons::{self, GlyphChoice},
    include_panel::ProjectAssetPicker,
    inline_icon::{FONT_SETS, Properties, SIZES},
    media_properties::ProjectIconFiles,
};

#[component]
pub(crate) fn InlineIconPanel(
    initial: Properties,
    font_mode: bool,
    image_mode: bool,
    project_files: Option<ProjectIconFiles>,
    effective_name: Option<String>,
    effective_alt: Option<String>,
    effective_font_set: Option<String>,
    apply: Callback<Properties, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let behavior = RwSignal::new(initial.behavior.clone());
    let alt_text = RwSignal::new(if initial.alt.contains('{') {
        effective_alt.unwrap_or_else(|| initial.alt.clone())
    } else {
        initial.alt.clone()
    });
    let draft = RwSignal::new(initial);
    let error = RwSignal::new(None::<String>);
    let name = NodeRef::<html::Input>::new();
    let effective_name = StoredValue::new(effective_name);
    let picker_open = RwSignal::new(false);
    let project_files = StoredValue::new(project_files);
    let saved_font_set = StoredValue::new(
        effective_font_set
            .as_deref()
            .and_then(|set| FONT_SETS.iter().find(|(value, _)| *value == set))
            .map_or_else(
                || "Use saved font icon set".to_owned(),
                |(_, label)| format!("Current font icon set ({label})"),
            ),
    );
    Effect::new(move |_| {
        if let Some(input) = name.get() {
            let _ = input.focus();
        }
    });
    view! {
        <form class="panel image-panel" aria-label=tr("Edit icon")
            on:submit=move |event| {
                event.prevent_default();
                let mut requested = draft.get_untracked();
                requested.behavior = behavior.get_untracked();
                match apply.run(requested) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            <label>{tr("Icon name")}
                <input type="text" node_ref=name placeholder=tr("Use saved icon name") prop:value=move || draft.with(|values| {
                    if values.name.contains('{') {
                        effective_name.get_value().unwrap_or_default()
                    } else {
                        values.name.clone()
                    }
                })
                    on:input=move |event| draft.update(|values| values.name = event_target_value(&event)) />
            </label>
            <Show when=move || font_mode>
            <button type="button" class="button" aria-expanded=move || picker_open.get().to_string()
                on:click=move |_| picker_open.update(|open| *open = !*open)>{tr("Find icon…")}</button>
            <Show when=move || picker_open.get()>
                <IconPicker select=Callback::new(move |choice: GlyphChoice| {
                    draft.update(|values| {
                        values.name = choice.name.into();
                        values.font_set = Some(choice.set.into());
                    });
                    picker_open.set(false);
                    if let Some(input) = name.get_untracked() {
                        let _ = input.focus();
                    }
                }) />
            </Show>
            <label>{tr("Font icon set")}
                <select aria-label=tr("Font icon set") on:change=move |event| {
                    let value = event_target_value(&event);
                    if value != "saved" {
                        draft.update(|state| state.font_set = (!value.is_empty()).then_some(value));
                    }
                }>
                    <option value="" prop:selected=move || draft.with(|state| state.font_set.is_none())>{tr("Use document icon set")}</option>
                    <Show when=move || draft.with(|state| state.font_set.as_deref().is_some_and(|set| !FONT_SETS.iter().any(|(value, _)| *value == set)))>
                        <option value="saved" selected=true>{move || saved_font_set.get_value()}</option>
                    </Show>
                    {FONT_SETS.into_iter().map(|(value, label)| view! {
                        <option value=value prop:selected=move || draft.with(|state| state.font_set.as_deref() == Some(value))>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            <label>{tr("Icon size")}
                <select aria-label=tr("Icon size") on:change=move |event| draft.update(|values| values.size = event_target_value(&event))>
                    <Show when=move || draft.with(|values| !SIZES.iter().any(|(size, _)| *size == values.size))>
                        <option value=move || draft.with(|values| values.size.clone()) selected=true>{tr("Use saved size")}</option>
                    </Show>
                    {SIZES.into_iter().map(|(value, label)| view! {
                        <option value=value prop:selected=move || draft.with(|values| values.size == value)>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            </Show>
            <Show when=move || image_mode>
                {move || project_files.get_value().map(|options| view! {
                    <ProjectAssetPicker owner=options.owner.clone() label="Choose project icon file…"
                        choose=Callback::new(move |path: String| match options.target(&path) {
                            Ok(name) => {
                                draft.update(|values| values.name = name);
                                error.set(None);
                            }
                            Err(message) => error.set(Some(message)),
                        }) />
                })}
            </Show>
            <label>{tr("Alternative text")}
                <input type="text" placeholder=tr("Use the icon name") prop:value=move || alt_text.get()
                    on:input=move |event| {
                        let text = event_target_value(&event);
                        alt_text.set(text.clone());
                        draft.update(|values| values.alt = text);
                    } />
            </label>
            <label>{tr("Icon roles")}
                <input type="text" prop:value=move || draft.with(|values| values.role.clone())
                    on:input=move |event| draft.update(|values| values.role = event_target_value(&event)) />
            </label>
            <label>{tr("Icon link destination")}
                <input type="text" prop:value=move || draft.with(|values| values.link.clone())
                    on:input=move |event| draft.update(|values| values.link = event_target_value(&event)) />
            </label>
            <LinkBehaviorFields behavior />
            <button type="submit" class="button">{tr("Apply icon")}</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            {move || error.get().map(|message| view! {<p class="image-error" role="alert">{ui(message)}</p>})}
        </form>
    }
}

#[component]
fn IconPicker(select: Callback<GlyphChoice>) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let choices = Memo::new(move |_| font_icons::search(&query.get()));
    let search = NodeRef::<html::Input>::new();
    let results = NodeRef::<html::Ul>::new();
    Effect::new(move |_| {
        if let Some(input) = search.get() {
            let _ = input.focus();
        }
    });
    Effect::new(move |_| choices.with(|choices| font_icons::load_choices(&document(), choices)));
    view! {
        <section class="icon-picker" aria-label=tr("Find icon")>
            <style>{font_icons::STYLE}</style>
            <style>{r#"
                .icon-picker {flex-basis:100%}
                .icon-picker ul {display:grid; grid-template-columns:repeat(auto-fit,minmax(12rem,1fr)); gap:.4rem; margin:.5rem 0; padding:0; list-style:none}
                .icon-picker button {display:grid; grid-template-columns:1.75rem 1fr; text-align:left; align-items:center; width:100%; min-height:2.75rem}
                .icon-picker button i {font-size:1.15rem}
                .icon-picker button small {display:block}
            "#}</style>
            <label>{tr("Search icons")}
                <input type="search" node_ref=search on:input=move |event| query.set(event_target_value(&event))
                    on:keydown=move |event: KeyboardEvent| match event.key().as_str() {
                        "Enter" => {
                            event.prevent_default();
                            if let Some(choice) = choices.with_untracked(|matches| matches.first().copied()) {
                                select.run(choice);
                            }
                        }
                        "ArrowDown" => {
                            let next = results.get_untracked().and_then(|list| list.query_selector("button").ok().flatten());
                            if let Some(next) = next {
                                event.prevent_default();
                                let _ = next.unchecked_ref::<HtmlElement>().focus();
                            }
                        }
                        _ => {}
                    } />
            </label>
            <Show when=move || !query.with(|text| text.trim().is_empty()) && choices.with(Vec::is_empty)>
                <p role="status">{tr("No matching icons")}</p>
            </Show>
            <ul aria-label=tr("Matching icons") node_ref=results>
                <For each=move || choices.get() key=|choice| (choice.set, choice.name)
                    children=move |choice| {
                        let name = choice.name.replace('-', " ");
                        let family = FONT_SETS.iter().find(|(set, _)| *set == choice.set).map_or("Font icon", |(_, label)| *label);
                        let label = format!("{name} ({family})");
                        view! {
                            <li>
                                <button type="button" class="button" aria-label=ui(label) on:click=move |_| select.run(choice)>
                                    <i aria-hidden="true" data-ade-icon-face=choice.set>
                                        <span class="ade-icon-glyph">{choice.codepoint.to_string()}</span>
                                    </i>
                                    <span>{name}<small>{family}</small></span>
                                </button>
                            </li>
                        }
                    } />
            </ul>
        </section>
    }
}
