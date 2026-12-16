//! Shared form fields for adding and editing a displayed equation.

use crate::i18n::{tr, ui};
use leptos::prelude::*;
use web_sys::KeyboardEvent;

use crate::equation_edit::{EquationAlignment, EquationNotation, EquationProperties};

#[component]
pub(crate) fn EquationFields(settings: RwSignal<EquationProperties>) -> impl IntoView {
    view! {
        <label>
            {tr("Title")}
            <input type="text" prop:value=move || settings.with(|value| value.title.clone())
                on:input=move |event| settings.update(|value| value.title = event_target_value(&event)) />
        </label>
        <label>
            {tr("Notation")}
            <select aria-label=tr("Notation") on:change=move |event| settings.update(|value| {
                value.notation = if event_target_value(&event) == "latexmath" {
                    EquationNotation::LaTeX
                } else {
                    EquationNotation::AsciiMath
                };
            })>
                <option value="asciimath" selected=move || settings.with(|value| value.notation == EquationNotation::AsciiMath)>{tr("AsciiMath")}</option>
                <option value="latexmath" selected=move || settings.with(|value| value.notation == EquationNotation::LaTeX)>{tr("LaTeX")}</option>
            </select>
        </label>
        <label>
            {tr("Alignment")}
            <select aria-label=tr("Alignment") on:change=move |event| settings.update(|value| {
                value.alignment = match event_target_value(&event).as_str() {
                    "left" => EquationAlignment::Left,
                    "center" => EquationAlignment::Center,
                    "right" => EquationAlignment::Right,
                    _ => EquationAlignment::Default,
                };
            })>
                <option value="" selected=move || settings.with(|value| value.alignment == EquationAlignment::Default)>{tr("Template default")}</option>
                <option value="left" selected=move || settings.with(|value| value.alignment == EquationAlignment::Left)>{tr("Left")}</option>
                <option value="center" selected=move || settings.with(|value| value.alignment == EquationAlignment::Center)>{tr("Center")}</option>
                <option value="right" selected=move || settings.with(|value| value.alignment == EquationAlignment::Right)>{tr("Right")}</option>
            </select>
        </label>
        <crate::equation_builder::EquationBuilder
            notation=Memo::new(move |_| settings.with(|v| v.notation))
            expression=Signal::derive(move || settings.with(|v| v.expression.clone()))
            update=Callback::new(move |text| settings.update(|v| v.expression = text)) />
        <label class="authoring-body equation-notation">
            {tr("Expression")}
            <textarea rows="4" autofocus spellcheck="false" autocapitalize="off"
                prop:value=move || settings.with(|value| value.expression.clone())
                on:input=move |event| settings.update(|value| value.expression = event_target_value(&event))></textarea>
        </label>
    }
}

#[component]
pub(crate) fn EquationPanel(
    initial: EquationProperties,
    editing: bool,
    apply: Callback<EquationProperties, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let label = if editing {
        "Edit equation"
    } else {
        "Insert equation"
    };
    let action = if editing {
        "Apply equation changes"
    } else {
        "Insert equation"
    };
    let settings = RwSignal::new(initial);
    let error = RwSignal::new(None::<String>);

    view! {
        <form node_ref=crate::authoring_panel::focus_panel() class="panel authoring-panel" aria-label=ui(label)
            on:submit=move |event| {
                event.prevent_default();
                match apply.run(settings.get_untracked()) {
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
            <EquationFields settings />
            <div class="authoring-actions">
                <button class="button" type="submit">{ui(action)}</button>
                <button class="button" type="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            </div>
            {move || error.get().map(|message| view! { <p class="authoring-error" role="alert">{ui(message)}</p> })}
        </form>
    }
}
