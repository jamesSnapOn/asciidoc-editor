//! Visual paragraph styling controls.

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
        <form class="panel authoring-panel" aria-label="Paragraph properties"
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
                "Paragraph style"
                <select autofocus aria-label="Paragraph style" on:change=move |event| {
                    properties.update(|value| value.style = match event_target_value(&event).as_str() {
                        "lead" => Style::Lead,
                        "literal" => Style::Literal,
                        "part-introduction" => Style::PartIntroduction,
                        _ => Style::Ordinary,
                    });
                    error.set(None);
                }>
                    <option value="ordinary" selected=move || properties.with(|value| value.style == Style::Ordinary)>"Ordinary"</option>
                    <option value="lead" selected=move || properties.with(|value| value.style == Style::Lead)>"Lead"</option>
                    <option value="literal" selected=move || properties.with(|value| value.style == Style::Literal)>"Indented literal"</option>
                    <Show when=move || initial.can_use_part_introduction || initial.style == Style::PartIntroduction>
                        <option value="part-introduction" selected=move || properties.with(|value| value.style == Style::PartIntroduction)>"Part introduction"</option>
                    </Show>
                </select>
            </label>
            <label>
                "Alignment"
                <select aria-label="Alignment" on:change=move |event| {
                    properties.update(|value| value.alignment = match event_target_value(&event).as_str() {
                        "left" => Alignment::Left,
                        "center" => Alignment::Center,
                        "right" => Alignment::Right,
                        "justify" => Alignment::Justify,
                        _ => Alignment::Default,
                    });
                    error.set(None);
                }>
                    <option value="" selected=move || properties.with(|value| value.alignment == Alignment::Default)>"Template default"</option>
                    <option value="left" selected=move || properties.with(|value| value.alignment == Alignment::Left)>"Left"</option>
                    <option value="center" selected=move || properties.with(|value| value.alignment == Alignment::Center)>"Center"</option>
                    <option value="right" selected=move || properties.with(|value| value.alignment == Alignment::Right)>"Right"</option>
                    <option value="justify" selected=move || properties.with(|value| value.alignment == Alignment::Justify)>"Justify"</option>
                </select>
            </label>
            <Show when=move || properties.with(|value| value.style != Style::Literal)>
                <label class="table-option">
                    <input type="checkbox" prop:checked=move || properties.with(|value| value.hard_breaks)
                        on:change=move |event| {
                            properties.update(|value| value.hard_breaks = event_target_checked(&event));
                            error.set(None);
                        } />
                    "Keep every line break"
                </label>
            </Show>
            <div class="authoring-actions">
                <button class="button" type="submit">"Apply paragraph properties"</button>
                <button class="button" type="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            </div>
            {move || error.get().map(|message| view! { <p class="authoring-error" role="alert">{message}</p> })}
        </form>
    }
}
