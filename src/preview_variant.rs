//! Document-specific attribute overrides shared by the canvas and PDF preview.

use crate::i18n::{tr, ui};
use std::collections::BTreeMap;

use asciidoc_html5::Options;
use leptos::prelude::*;

pub(crate) type Overrides = BTreeMap<String, Option<String>>;

pub(crate) fn for_document(overrides: &Overrides, source: &str) -> Overrides {
    if overrides.is_empty() {
        return Overrides::new();
    }
    crate::conditional_edit::variant_attributes(source)
        .into_iter()
        .filter_map(|name| Some((name.clone(), overrides.get(&name)?.clone())))
        .collect()
}

pub(crate) fn configure(options: Options, overrides: &Overrides) -> Options {
    overrides
        .iter()
        .fold(options, |options, (name, value)| match value {
            Some(value) => options.attribute(name, value),
            None => options.unset(name),
        })
}

#[component]
pub(crate) fn PreviewVariantPanel(
    names: Vec<String>,
    initial: Overrides,
    apply: Callback<Overrides>,
    cancel: Callback<()>,
) -> impl IntoView {
    let overrides = RwSignal::new(initial);
    let error = RwSignal::new(None::<String>);
    let fields = names.into_iter().map(|name| {
        let name = StoredValue::new(name);
        let attribute = name.get_value();
        let mode = move || overrides.with(|entries| name.with_value(|name| match entries.get(name) {
            Some(Some(_)) => "set",
            Some(None) => "unset",
            None => "default",
        }));
        view! {
            <label>{attribute.clone()}
                <select aria-label=crate::i18n::ui(format!("{attribute} preview setting"))
                    on:change=move |event| {
                        name.with_value(|name| overrides.update(|entries| match event_target_value(&event).as_str() {
                            "set" => { entries.insert(name.clone(), Some(String::new())); }
                            "unset" => { entries.insert(name.clone(), None); }
                            _ => { entries.remove(name); }
                        }));
                    }>
                    <option value="default" selected=move || mode() == "default">{tr("Use document value")}</option>
                    <option value="set" selected=move || mode() == "set">{tr("Set")}</option>
                    <option value="unset" selected=move || mode() == "unset">{tr("Unset")}</option>
                </select>
            </label>
            <Show when=move || mode() == "set">
                <label>{tr("Value")}
                    <input type="text" aria-label=crate::i18n::ui(format!("{} preview value", name.get_value()))
                        prop:value=move || overrides.with(|entries| name.with_value(|name| entries.get(name).and_then(|value| value.clone()).unwrap_or_default()))
                        on:input=move |event| name.with_value(|name| {
                            overrides.update(|entries| {
                                entries.insert(name.clone(), Some(event_target_value(&event)));
                            });
                        }) />
                </label>
            </Show>
        }
    }).collect_view();
    view! {
        <form node_ref=crate::authoring_panel::focus_panel() class="panel image-panel" aria-label=tr("Preview variant")
            on:submit=move |event| {
                event.prevent_default();
                let values = overrides.get_untracked();
                if values.values().flatten().any(|value| value.ends_with('@') || value.chars().any(char::is_control)) {
                    error.set(Some("Use a single-line value that does not end with @.".into()));
                } else {
                    apply.run(values);
                }
            }
            on:keydown=move |event: web_sys::KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            <p>{tr("These settings apply to the canvas and PDF preview. The saved document keeps its own values.")}</p>
            {fields}
            <button type="submit" class="button">{tr("Apply preview settings")}</button>
            <button type="button" class="button" on:click=move |_| apply.run(Overrides::new())>{tr("Use document values")}</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{ui(message)}</p> })}
        </form>
    }
}
