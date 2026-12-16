//! Visual settings for media block macros.

use crate::i18n::{tr, ui};
use leptos::{html, prelude::*};
use wasm_bindgen_futures::spawn_local;
use web_sys::KeyboardEvent;

use crate::media_properties::{MediaKind, MediaProperties, SvgMode, SvgProperties};

#[component]
pub(crate) fn MediaPropertiesPanel(
    initial: MediaProperties,
    apply: Callback<MediaProperties, Result<(), String>>,
    cancel: Callback<()>,
    project_media_owner: Signal<Option<String>>,
    select_project_media: Callback<String, Result<String, String>>,
) -> impl IntoView {
    let video = initial.kind == MediaKind::Video;
    let settings = RwSignal::new(initial);
    let error = RwSignal::new(None::<String>);
    let previous_poster = RwSignal::new(String::new());
    let poster_input = NodeRef::<html::Input>::new();
    let choose_poster = NodeRef::<html::Button>::new();
    let poster_name = RwSignal::new(None::<String>);
    let poster_revision = RwSignal::new(0_u64);
    let poster_loading = RwSignal::new(false);
    let cancel_poster_read = move || {
        poster_revision.update(|revision| *revision += 1);
        poster_loading.set(false);
    };
    let provider = Signal::derive(move || {
        if video {
            settings.with(|settings| video_provider(&settings.poster))
        } else {
            ""
        }
    });
    let dialog = if video {
        "Video properties"
    } else {
        "Audio properties"
    };

    view! {
        <form class="panel image-panel" aria-label=ui(dialog) node_ref=crate::authoring_panel::focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                if poster_loading.get_untracked() {
                    return;
                }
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
            <Show when=move || video>
                <label>
                    {tr("Video source")}
                    <select class="button" aria-label=tr("Video source")
                        on:change=move |event| {
                            cancel_poster_read();
                            let value = event_target_value(&event);
                            settings.update(|settings| {
                                if video_provider(&settings.poster).is_empty() {
                                    previous_poster.set(settings.poster.clone());
                                }
                                settings.poster = if value.is_empty() { previous_poster.get_untracked() } else { value };
                            });
                        }>
                        <option value="" selected=move || provider.get().is_empty()>{tr("URL or path")}</option>
                        <option value="youtube" selected=move || provider.get() == "youtube">{tr("YouTube")}</option>
                        <option value="vimeo" selected=move || provider.get() == "vimeo">{tr("Vimeo")}</option>
                    </select>
                </label>
            </Show>
            <label class="image-field">
                {move || match (video, provider.get()) {
                    (false, _) => "Audio URL or path",
                    (true, "youtube") => "YouTube video ID",
                    (true, "vimeo") => "Vimeo video ID",
                    (true, _) => "Video URL or path",
                }}
                <input type="text" required data-panel-focus="" prop:value=move || settings.with(|settings| settings.target.clone())
                    on:input=move |event| settings.update(|settings| settings.target = event_target_value(&event)) />
            </label>
            <Show when=move || provider.get().is_empty()>
                {move || project_media_owner.get().map(|owner| {
                    use crate::project::ProjectFileKind;
                    let (kind, label) = if video {
                        (ProjectFileKind::Video, "Choose project video…")
                    } else {
                        (ProjectFileKind::Audio, "Choose project audio…")
                    };
                    view! {
                        <crate::include_panel::ProjectAssetPicker owner label kind
                            choose=Callback::new(move |path| match select_project_media.run(path) {
                                Ok(target) => {
                                    settings.update(|values| values.target = target);
                                    error.set(None);
                                }
                                Err(message) => error.set(Some(message)),
                            }) />
                    }
                })}
            </Show>
            <MediaInput settings label="Caption" read=|settings| &settings.title write=|settings, value| settings.title = value />
            <Show when=move || video && provider.get().is_empty()>
                <label>
                    {tr("Poster image URL or path")}
                    <input type="text" prop:value=move || settings.with(|settings| {
                        if settings.poster.starts_with("data:image/") { String::new() } else { settings.poster.clone() }
                    }) on:input=move |event| {
                        cancel_poster_read();
                        poster_name.set(None);
                        error.set(None);
                        settings.update(|settings| settings.poster = event_target_value(&event));
                    } />
                </label>
                <input type="file" node_ref=poster_input accept="image/png,image/jpeg,image/svg+xml"
                    aria-label=tr("Upload poster image") hidden
                    on:change=move |event| {
                        let input = event_target::<web_sys::HtmlInputElement>(&event);
                        let Some(file) = input.files().and_then(|files| files.item(0)) else { return };
                        input.set_value("");
                        cancel_poster_read();
                        let revision = poster_revision.get_untracked();
                        poster_loading.set(true);
                        error.set(None);
                        spawn_local(async move {
                            let selected = crate::storage::load_image_file(file).await;
                            if poster_revision.try_get_untracked() != Some(revision) {
                                return;
                            }
                            poster_loading.set(false);
                            if let Some(button) = choose_poster.get()
                                && button.owner_document().and_then(|document| document.active_element())
                                    .is_none_or(|active| active.tag_name() == "BODY")
                            {
                                let _ = button.focus();
                            }
                            match selected {
                                Ok(image) => {
                                    settings.update(|values| values.poster = image.data);
                                    poster_name.set(Some(image.name));
                                }
                                Err(message) => error.set(Some(message)),
                            }
                        });
                    } />
                <button type="button" class="button" node_ref=choose_poster on:click=move |_| {
                    if let Some(input) = poster_input.get() { input.click(); }
                }>{tr("Choose poster image…")}</button>
                {move || project_media_owner.get().map(|owner| view! {
                    <crate::include_panel::ProjectAssetPicker owner label="Choose project poster…"
                        choose=Callback::new(move |path| match select_project_media.run(path) {
                            Ok(target) => {
                                cancel_poster_read();
                                poster_name.set(None);
                                settings.update(|values| values.poster = target);
                                error.set(None);
                            }
                            Err(message) => error.set(Some(message)),
                        }) />
                })}
                <Show when=move || settings.with(|values| values.poster.starts_with("data:image/"))>
                    <small>{move || poster_name.get().unwrap_or_else(|| crate::i18n::text("Embedded poster image"))}</small>
                </Show>
                <Show when=move || settings.with(|values| !values.poster.is_empty())>
                    <button type="button" class="button" on:click=move |_| {
                        cancel_poster_read();
                        poster_name.set(None);
                        error.set(None);
                        settings.update(|values| values.poster.clear());
                    }>{tr("Remove poster image")}</button>
                </Show>
            </Show>
            <div class="authoring-actions">
                <button class="button" type="submit" disabled=poster_loading>{tr("Apply media properties")}</button>
                <button class="button" type="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            </div>
            <details class="document-layout">
                <summary class="button">{tr("Playback")}</summary>
                <div class="document-layout-fields">
                    <MediaInput settings label="Start (seconds)" input_type="number" min="0" step="any"
                        read=|settings| &settings.start write=|settings, value| settings.start = value />
                    <Show when=move || provider.get() != "vimeo">
                        <MediaInput settings label="End (seconds)" input_type="number" min="0" step="any"
                            read=|settings| &settings.end write=|settings, value| settings.end = value />
                        <MediaOption settings label="Show controls" read=|settings| settings.controls write=|settings, value| settings.controls = value />
                    </Show>
                    <MediaOption settings label="Autoplay" read=|settings| settings.autoplay write=|settings, value| settings.autoplay = value />
                    <MediaOption settings label="Loop" read=|settings| settings.loop_playback write=|settings, value| settings.loop_playback = value />
                    <Show when=move || video>
                        <MediaOption settings label="Mute" read=|settings| settings.muted write=|settings, value| settings.muted = value />
                    </Show>
                    <Show when=move || !provider.get().is_empty()>
                        <MediaOption settings label="Allow fullscreen" read=|settings| settings.fullscreen write=|settings, value| settings.fullscreen = value />
                    </Show>
                    <Show when=move || video && provider.get().is_empty()>
                        <MediaSelect settings label="Preload" read=|settings| &settings.preload write=|settings, value| settings.preload = value
                            choices=&[("", "Browser default"), ("none", "Off"), ("metadata", "Metadata only"), ("auto", "Automatic")] />
                    </Show>
                </div>
            </details>
            <Show when=move || video>
                <details class="document-layout">
                    <summary class="button">{tr("Size and alignment")}</summary>
                    <div class="document-layout-fields">
                        <MediaInput settings label="Width (px)" input_type="number" min="1" step="1"
                            read=|settings| &settings.width write=|settings, value| settings.width = value />
                        <MediaInput settings label="Height (px)" input_type="number" min="1" step="1"
                            read=|settings| &settings.height write=|settings, value| settings.height = value />
                        <MediaSelect settings label="Alignment" read=|settings| &settings.align write=|settings, value| settings.align = value
                            choices=&[("", "Template default"), ("left", "Left"), ("center", "Center"), ("right", "Right")] />
                        <MediaSelect settings label="Text wrapping" read=|settings| &settings.float write=|settings, value| settings.float = value
                            choices=&[("", "Template default"), ("left", "Wrap on the right"), ("right", "Wrap on the left")] />
                    </div>
                </details>
            </Show>
            <Show when=move || provider.get() == "youtube">
                <details class="document-layout">
                    <summary class="button">{tr("YouTube settings")}</summary>
                    <div class="document-layout-fields">
                        <MediaSelect settings label="Theme" read=|settings| &settings.theme write=|settings, value| settings.theme = value
                            choices=&[("", "YouTube default"), ("dark", "Dark"), ("light", "Light")] />
                        <MediaInput settings label="Player language" read=|settings| &settings.lang write=|settings, value| settings.lang = value />
                        <MediaInput settings label="Playlist ID" read=|settings| &settings.playlist_id write=|settings, value| settings.playlist_id = value />
                        <MediaInput settings label="Additional video IDs" placeholder="Separate IDs with commas"
                            read=|settings| &settings.playlist write=|settings, value| settings.playlist = value />
                        <MediaOption settings label="Reduce YouTube branding" read=|settings| settings.modest write=|settings, value| settings.modest = value />
                    </div>
                </details>
            </Show>
            {move || error.get().map(|message| view! { <p class="authoring-error" role="alert">{ui(message)}</p> })}
        </form>
    }
}

#[component]
pub(crate) fn SvgPropertiesFields(settings: RwSignal<SvgProperties>) -> impl IntoView {
    view! {
        <details class="image-layout">
            <summary class="button">{tr("SVG display")}</summary>
            <div class="image-layout-fields">
                <label>
                    {tr("Display as")}
                    <select aria-label=tr("SVG display mode") on:change=move |event| {
                        let mode = match event_target_value(&event).as_str() {
                            "inline" => SvgMode::Inline,
                            "interactive" => SvgMode::Interactive,
                            _ => SvgMode::Static,
                        };
                        settings.update(|settings| settings.mode = mode);
                    }>
                        {[("static", "Image", SvgMode::Static), ("inline", "Inline SVG", SvgMode::Inline), ("interactive", "Interactive SVG", SvgMode::Interactive)]
                            .into_iter().map(|(value, label, mode)| view! {
                                <option value=value selected=move || settings.with(|settings| settings.mode == mode)>{ui(label)}</option>
                            }).collect_view()}
                    </select>
                </label>
                <Show when=move || settings.with(|settings| settings.mode == SvgMode::Interactive)>
                    <label>
                        {tr("Fallback image URL or path")}
                        <input type="text" prop:value=move || settings.with(|settings| settings.fallback.clone())
                            on:input=move |event| settings.update(|settings| settings.fallback = event_target_value(&event)) />
                    </label>
                </Show>
            </div>
        </details>
    }
}

#[component]
fn MediaInput(
    settings: RwSignal<MediaProperties>,
    label: &'static str,
    read: fn(&MediaProperties) -> &String,
    write: fn(&mut MediaProperties, String),
    #[prop(default = "text")] input_type: &'static str,
    #[prop(optional)] min: &'static str,
    #[prop(optional)] step: &'static str,
    #[prop(optional)] placeholder: &'static str,
) -> impl IntoView {
    view! {
        <label class=if input_type == "text" { "image-field" } else { "" }>
            {tr(label)}
            <input type=input_type min=min step=step placeholder=tr(placeholder) prop:value=move || settings.with(|settings| read(settings).clone())
                on:input=move |event| settings.update(|settings| write(settings, event_target_value(&event))) />
        </label>
    }
}

#[component]
fn MediaOption(
    settings: RwSignal<MediaProperties>,
    label: &'static str,
    read: fn(&MediaProperties) -> bool,
    write: fn(&mut MediaProperties, bool),
) -> impl IntoView {
    view! {
        <label class="table-option">
            <input type="checkbox" prop:checked=move || settings.with(read)
                on:change=move |event| settings.update(|settings| write(settings, event_target_checked(&event))) />
            {tr(label)}
        </label>
    }
}

#[component]
fn MediaSelect(
    settings: RwSignal<MediaProperties>,
    label: &'static str,
    choices: &'static [(&'static str, &'static str)],
    read: fn(&MediaProperties) -> &String,
    write: fn(&mut MediaProperties, String),
) -> impl IntoView {
    view! {
        <label>
            {tr(label)}
            <select aria-label=ui(label) on:change=move |event| settings.update(|settings| write(settings, event_target_value(&event)))>
                {choices.iter().map(|&(value, title)| view! {
                    <option value=value selected=move || settings.with(|settings| read(settings) == value)>{ui(title)}</option>
                }).collect_view()}
                {move || {
                    let value = settings.with(|settings| read(settings).clone());
                    (!choices.iter().any(|&(choice, _)| choice == value)).then(|| {
                        let label = value.clone();
                        view! { <option value=value selected=true>{ui(label)}</option> }
                    })
                }}
            </select>
        </label>
    }
}

fn video_provider(poster: &str) -> &'static str {
    match poster {
        "youtube" => "youtube",
        "vimeo" => "vimeo",
        _ => "",
    }
}
