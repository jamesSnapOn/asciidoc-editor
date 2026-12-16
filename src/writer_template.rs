//! Create a separate PDF theme from a publisher's catalog. The service
//! supplies display labels and valid choices, including the inherited base.
use crate::i18n::{tr, ui};
use crate::pdf_preview;
use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use wasm_bindgen_futures::spawn_local;
use web_sys::KeyboardEvent;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(crate) struct Layout {
    pub base: String,
    pub values: BTreeMap<String, String>,
    options: Vec<Field>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
struct Field {
    section: String,
    key: String,
    label: String,
    choices: Vec<Choice>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
struct Choice {
    label: String,
    value: String,
}

#[component]
pub(crate) fn TemplateCopy(
    initial: Layout,
    editing: RwSignal<bool>,
    book: Signal<bool>,
    saved: Callback<pdf_preview::Template>,
) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let inherited = StoredValue::new(initial.values);
    let values = RwSignal::new(inherited.get_value());
    let base = StoredValue::new(initial.base);
    let sections = StoredValue::new(initial.options);
    let cancel = move || {
        if busy.get_untracked() {
            return;
        }
        name.set(String::new());
        values.set(inherited.get_value());
        error.set(None);
        editing.set(false);
    };
    let save = move || {
        if busy.get_untracked() {
            return;
        }
        let label = name.get_untracked().trim().to_owned();
        if label.is_empty() {
            error.set(Some("Enter a name for the new template.".into()));
            return;
        }
        let changes = values.get_untracked();
        if changes.is_empty() {
            error.set(Some("Choose at least one setting to customize.".into()));
            return;
        }
        let base = base.get_value();
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let result = pdf_preview::create_template(&base, &label, &changes).await;
            if busy.is_disposed() {
                return;
            }
            busy.set(false);
            match result {
                Ok(template) => {
                    editing.set(false);
                    saved.run(template);
                }
                Err(message) => error.set(Some(message)),
            }
        });
    };
    view! {
        <Show when=move || !editing.get()>
            <button type="button" class="button" on:click=move |_| {
                name.set(String::new());
                values.set(inherited.get_value());
                error.set(None);
                editing.set(true);
            }>
                {tr("Customize template…")}
            </button>
        </Show>
        <Show when=move || editing.get()>
            <fieldset class="template-copy" disabled=busy
                on:keydown=move |event: KeyboardEvent| {
                    if event.key() == "Escape" && !event.is_composing() {
                        event.prevent_default();
                        event.stop_propagation();
                        cancel();
                    }
                }>
                <legend>{tr("Save a template copy")}</legend>
                <p class="document-panel-note">{tr("Unchanged settings use the original template. The copy stays in your template library even if you cancel this document.")}</p>
                <label>{tr("New template name")}
                    <input type="text" prop:value=name
                        on:input=move |event| name.set(event_target_value(&event)) />
                </label>
                {sections.with_value(|fields| fields.chunk_by(|a,b| a.section == b.section).map(|section| {
                    let page = section[0].section == "Page layout";
                    view! {
                        <details open=page>
                            <summary>{ui(&section[0].section)}</summary>
                            {matches!(section[0].section.as_str(), "Header" | "Footer").then(|| view! {
                                <p class="document-panel-note">{tr("Choose a height if the original template leaves no space for this area.")}</p>
                            })}
                            <div class="document-layout-fields">
                                {section.iter().cloned().map(|field| {
                                    let key = field.key;
                                    let columns = key.starts_with("page-column");
                                    let selected = values.with_untracked(|all| all.get(&key).cloned().unwrap_or_default());
                                    view! {
                                        <label>{ui(field.label)}
                                            <select disabled=move || columns && book.get()
                                                on:change=move |event| {
                                                    let choice = event_target_value(&event);
                                                    values.update(|all| {
                                                        if choice.is_empty() {
                                                            all.remove(&key);
                                                        } else {
                                                            all.insert(key.clone(), choice);
                                                        }
                                                    });
                                                }>
                                                <option value="" selected=selected.is_empty()>{tr("Use original")}</option>
                                                {field.choices.into_iter().map(|choice| view! {
                                                    <option selected=choice.value == selected value=choice.value>{ui(choice.label)}</option>
                                                }).collect_view()}
                                            </select>
                                        </label>
                                    }
                                }).collect_view()}
                            </div>
                            <Show when=move || page && book.get()>
                                <span class="document-panel-note">{tr("The PDF publisher uses one column for books.")}</span>
                            </Show>
                        </details>
                    }
                }).collect_view())}
                {move || error.get().map(|message| view! {<p class="authoring-error" role="alert">{ui(message)}</p>})}
                <button class="button" type="button" on:click=move |_| save()>
                    {move || crate::i18n::text(if busy.get() { "Saving…" } else { "Save template copy" })}
                </button>
                <button class="button" type="button" on:click=move |_| cancel()>{tr("Discard template changes")}</button>
            </fieldset>
        </Show>
    }
}

/// Mirror visual choices that have a direct HTML equivalent. The PDF
/// converter owns pagination, running content and page-specific positioning.
impl Layout {
    pub(crate) fn canvas_styles(&self) -> String {
        use std::fmt::Write;
        let mut css = String::new();
        let value = |key: &str| self.values.get(key).map(String::as_str);
        let figure = "#content .imageblock:not(.left,.right,.text-left,.text-center,.text-right)";
        if let Some(alignment @ ("left" | "center" | "right")) = value("image-align") {
            let _ = writeln!(css, "{figure} {{text-align:{alignment}}}");
        }
        let picture = "#content .imageblock:not(.noborder,.thumb) > .content img";
        let table = "#content table.tableblock:not(.frame-none)";
        let grid = "#content table.tableblock.grid-all > :is(thead,tbody,tfoot) > tr > :is(td,th)";
        for (prefix, selector) in [
            ("image-border", picture),
            ("table-border", table),
            ("table-grid", grid),
        ] {
            if let Some(width @ ("0" | "0.5" | "1" | "2")) = value(&format!("{prefix}-width")) {
                let _ = writeln!(
                    css,
                    "{selector} {{border-width:{width}pt;border-style:solid}}"
                );
            }
        }
        for (key, selector, property) in [
            ("image-border-color", picture, "border-color"),
            ("table-border-color", table, "border-color"),
            ("table-grid-color", grid, "border-color"),
            (
                "table-head-background-color",
                "#content table.tableblock > thead > tr > th",
                "background-color",
            ),
            (
                "table-head-font-color",
                "#content table.tableblock > thead > tr > th",
                "color",
            ),
            ("page-background-color", "html body", "background-color"),
        ] {
            if let Some(color) = value(key)
                && color.len() == 6
                && color.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                let _ = writeln!(css, "{selector} {{{property}:#{color}}}");
            }
        }
        if value("image-caption-end") == Some("top") {
            css.push_str("#content .imageblock:has(> .title) { display:flex;flex-direction:column }\n#content .imageblock > .title {order:-1}\n");
        }
        css
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canvas_only_accepts_known_properties_and_literal_values() {
        let layout = Layout {
            base: "test".into(),
            values: [
                ("page-background-color", "123ABC"),
                ("image-border-width", "1"),
                ("image-border-color", "red;background:red"),
                ("table-grid-width", "1} body{color:red"),
                ("image-align", "expression()"),
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .into(),
            options: vec![],
        };
        let css = layout.canvas_styles();
        assert!(css.contains("background-color:#123ABC"));
        assert!(css.contains("border-width:1pt"));
        assert!(!css.contains("red") && !css.contains("expression"));
    }
}
