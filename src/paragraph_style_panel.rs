//! Visual paragraph styling controls.

use crate::i18n::{tr, ui};
use leptos::prelude::*;
use web_sys::KeyboardEvent;

use crate::paragraph_style::{Alignment, Properties, Style};

#[component]
pub(crate) fn ParagraphStylePanel(
    initial: Properties,
    apply: Callback<Properties, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let properties = RwSignal::new(initial);
    let error = RwSignal::new(None::<String>);

    view! {
        <form node_ref=crate::authoring_panel::focus_panel() class="panel authoring-panel" aria-label=tr("Paragraph properties")
            on:submit=move |event| {
                event.prevent_default();
                match apply.run(properties.get_untracked()) {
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
                {tr("Paragraph style")}
                <select autofocus aria-label=tr("Paragraph style") on:change=move |event| {
                    properties.update(|value| value.style = match event_target_value(&event).as_str() {
                        "lead" => Style::Lead,
                        "literal" => Style::Literal,
                        "part-introduction" => Style::PartIntroduction,
                        _ => Style::Ordinary,
                    });
                    error.set(None);
                }>
                    <option value="ordinary" selected=move || properties.with(|value| value.style == Style::Ordinary)>{tr("Ordinary")}</option>
                    <option value="lead" selected=move || properties.with(|value| value.style == Style::Lead)>{tr("Lead")}</option>
                    <option value="literal" selected=move || properties.with(|value| value.style == Style::Literal)>{tr("Indented literal")}</option>
                    <Show when=move || initial.can_use_part_introduction || initial.style == Style::PartIntroduction>
                        <option value="part-introduction" selected=move || properties.with(|value| value.style == Style::PartIntroduction)>{tr("Part introduction")}</option>
                    </Show>
                </select>
            </label>
            <label>
                {tr("Alignment")}
                <select aria-label=tr("Alignment") on:change=move |event| {
                    properties.update(|value| value.alignment = match event_target_value(&event).as_str() {
                        "left" => Alignment::Left,
                        "center" => Alignment::Center,
                        "right" => Alignment::Right,
                        "justify" => Alignment::Justify,
                        _ => Alignment::Default,
                    });
                    error.set(None);
                }>
                    <option value="" selected=move || properties.with(|value| value.alignment == Alignment::Default)>{tr("Template default")}</option>
                    <option value="left" selected=move || properties.with(|value| value.alignment == Alignment::Left)>{tr("Left")}</option>
                    <option value="center" selected=move || properties.with(|value| value.alignment == Alignment::Center)>{tr("Center")}</option>
                    <option value="right" selected=move || properties.with(|value| value.alignment == Alignment::Right)>{tr("Right")}</option>
                    <option value="justify" selected=move || properties.with(|value| value.alignment == Alignment::Justify)>{tr("Justify")}</option>
                </select>
            </label>
            <Show when=move || properties.with(|value| value.style != Style::Literal)>
                <label class="table-option">
                    <input type="checkbox" prop:checked=move || properties.with(|value| value.hard_breaks)
                        on:change=move |event| {
                            properties.update(|value| value.hard_breaks = event_target_checked(&event));
                            error.set(None);
                        } />
                    {tr("Keep every line break")}
                </label>
            </Show>
            <div class="authoring-actions">
                <button class="button" type="submit">{tr("Apply paragraph properties")}</button>
                <button class="button" type="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            </div>
            {move || error.get().map(|message| view! { <p class="authoring-error" role="alert">{ui(message)}</p> })}
        </form>
    }
}
