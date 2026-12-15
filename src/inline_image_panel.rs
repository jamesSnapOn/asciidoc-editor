//! Image-specific controls embedded in the inline element form.

use leptos::prelude::*;

use crate::inline_image::{InlineImageField, InlineImageProperties};
use crate::named_styles::NamedStyle;
use crate::source::{FrameChange, TemplateFrame};

#[component]
pub(crate) fn TemplateImageFrame(
    styles: RwSignal<Vec<NamedStyle>>,
    frame: Signal<TemplateFrame>,
    change: Callback<Option<FrameChange>>,
) -> impl IntoView {
    let choices: Vec<_> = styles.with_untracked(|styles| {
        styles
            .iter()
            .filter(|style| style.frame_css().is_some())
            .map(|style| (style.role.clone(), style.label()))
            .collect()
    });
    if choices.is_empty() {
        return None;
    }
    let original = frame.get_untracked();
    let previous: Vec<String> = choices
        .iter()
        .filter(|(role, _)| original.roles.contains_key(role))
        .map(|(role, _)| role.clone())
        .collect();
    let inherited = previous.iter().any(|key| original.roles[key].inherited);
    let current = match previous.as_slice() {
        [] => String::new(),
        [role] => role.clone(),
        _ => "#multiple".to_owned(),
    };
    let initial = current.clone();
    let selected = move || {
        frame.with(|frame| frame.change.as_ref().map_or_else(
            || initial.clone(), |change| change.selected.clone(),
        ))
    };
    Some(view! {
        <label>
            "Template frame in Rich text"
            <select aria-label="Template frame in Rich text"
                on:change=move |event| {
                    let selected = event_target_value(&event);
                    change.run((selected != current).then(|| FrameChange {
                        previous: previous.clone(),
                        selected,
                    }));
                }>
                <option value="" selected=move || frame.with(|frame| {
                    frame.change.as_ref().is_some_and(|change| change.selected.is_empty())
                })>"None"</option>
                {(selected() == "#multiple").then(|| view! {
                    <option value="#multiple" selected=true disabled=true>"Multiple frames"</option>
                })}
                {choices.into_iter().map(|(role, label)| {
                    let key = role.clone();
                    let selected = selected.clone();
                    view! { <option value=role selected=move || selected() == key>{label}</option> }
                }).collect_view()}
            </select>
            <Show when=move || inherited && frame.with(|frame| frame.change.is_none())>
                <small>"From a document attribute"</small>
            </Show>
            <small>"PDF uses the template’s print border."</small>
        </label>
    })
}

#[component]
pub(crate) fn InlineImageFields(
    properties: RwSignal<InlineImageProperties>,
    styles: RwSignal<Vec<NamedStyle>>,
) -> impl IntoView {
    view! {
        <details class="image-layout">
            <summary class="button">"Image layout"</summary>
            <div class="image-layout-fields">
                <InheritedImageInput properties field=InlineImageField::Width label="Width (px)" inputmode="numeric" />
                <InheritedImageInput properties field=InlineImageField::Height label="Height (px)" inputmode="numeric" />
                <ImageInput properties label="Image tooltip"
                    read=|image| &image.title write=|image, value| image.title = value />
                <InheritedImageInput properties field=InlineImageField::Link label="Image link" placeholder="Page URL or #section" />
                <InheritedImageInput properties field=InlineImageField::PdfWidth label="PDF width" placeholder="For example 48pt" />
                <ImageInput properties label="Intrinsic scale (%)" inputmode="decimal"
                    read=|image| &image.scale write=|image, value| image.scale = value />
                <InheritedImageInput properties field=InlineImageField::ScaledWidth label="Scaled width" placeholder="For example 25%" />
                <label class="table-option">
                    <input type="checkbox" aria-label="Thumbnail frame in HTML"
                        prop:checked=move || properties.with(|image| image.thumbnail)
                        on:change=move |event| properties.update(|image| image.thumbnail = event_target_checked(&event)) />
                    "Thumbnail frame in HTML"
                    <Show when=move || properties.with(|image| image.thumbnail_inherited && image.thumbnail)>
                        <small>"From a document attribute"</small>
                    </Show>
                </label>
                <TemplateImageFrame styles=styles
                    frame=Signal::derive(move || properties.with(|image| image.template_frame.clone()))
                    change=Callback::new(move |change| properties.update(|image| image.template_frame.change = change)) />
                <Show when=move || properties.with(|image| {
                    image.shared_frame && !image.thumbnail || image.template_frame.copies_shared_role()
                })>
                    <label class="table-option">
                        <input type="checkbox" aria-label="Use current styles on this image"
                            prop:checked=move || properties.with(|image| image.use_current_placement_roles)
                            on:change=move |event| properties.update(|image| image.use_current_placement_roles = event_target_checked(&event)) />
                        "Use current styles on this image"
                        <small>"Keep the other styles here when changing the shared frame."</small>
                    </label>
                </Show>
                <label>
                    "Fit in PDF"
                    <select aria-label="Fit in PDF"
                        on:change=move |event| properties.update(|image| image.fit = event_target_value(&event))>
                        <option value="" selected=move || properties.with(|image| image.fit.is_empty())>"Automatic"</option>
                        <option value="line" selected=move || properties.with(|image| image.fit == "line")>"Fit to text line"</option>
                        <option value="none" selected=move || properties.with(|image| image.fit == "none")>"Keep height"</option>
                        {move || {
                            let value = properties.with(|image| image.fit.clone());
                            (!matches!(value.as_str(), "" | "line" | "none")).then(|| {
                                let label = value.clone();
                                view! { <option value selected=true>{label}</option> }
                            })
                        }}
                    </select>
                </label>
            </div>
            <button type="button" class="button"
                disabled=move || properties.with(|image| *image == InlineImageProperties::default())
                on:click=move |_| properties.update(InlineImageProperties::reset)>
                "Reset image properties"
            </button>
        </details>
    }
}

#[component]
fn InheritedImageInput(
    properties: RwSignal<InlineImageProperties>,
    field: InlineImageField,
    label: &'static str,
    #[prop(default = "text")] inputmode: &'static str,
    #[prop(optional)] placeholder: &'static str,
) -> impl IntoView {
    view! {
        <label>
            {label}
            <input type="text" inputmode=inputmode placeholder=placeholder aria-label=label
                prop:value=move || properties.with(|image| field.displayed(image).to_owned())
                on:input=move |event| properties.update(|image| field.set(image, event_target_value(&event))) />
            <Show when=move || properties.with(|image| field.inherited(image).is_some())>
                <small>"From a document attribute"</small>
            </Show>
        </label>
    }
}

#[component]
fn ImageInput(
    properties: RwSignal<InlineImageProperties>,
    label: &'static str,
    read: fn(&InlineImageProperties) -> &String,
    write: fn(&mut InlineImageProperties, String),
    #[prop(default = "text")] inputmode: &'static str,
    #[prop(optional)] placeholder: &'static str,
) -> impl IntoView {
    view! {
        <label>
            {label}
            <input type="text" inputmode=inputmode placeholder=placeholder
                prop:value=move || properties.with(|image| read(image).clone())
                on:input=move |event| properties.update(|image| write(image, event_target_value(&event))) />
        </label>
    }
}
