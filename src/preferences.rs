//! Desktop UI preferences. They belong to the writer, never to the publication.
use crate::{editor_icon::icon, theme::Theme};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

const LANGUAGE: &str = "ade_language";
const APPEARANCE: &str = "ade_theme";

fn read(key: &str) -> Option<String> {
    let win = web_sys::window()?;
    // The single-file build has no HTTP cookie jar.
    if win.location().protocol().ok()? == "file:" {
        return win.local_storage().ok()??.get_item(key).ok()?;
    }
    let cookies = win
        .document()?
        .dyn_into::<web_sys::HtmlDocument>()
        .ok()?
        .cookie()
        .ok()?;
    cookies.split(';').find_map(|pair| {
        let (name, value) = pair.trim().split_once('=')?;
        (name == key).then(|| value.to_owned())
    })
}

fn save(key: &str, value: &str) {
    if window().location().protocol().as_deref() == Ok("file:") {
        if let Ok(Some(store)) = window().local_storage() {
            let _ = store.set_item(key, value);
        }
    } else if let Some(page) = window()
        .document()
        .and_then(|d| d.dyn_into::<web_sys::HtmlDocument>().ok())
    {
        // Host-only cookies survive the desktop service changing its port.
        let _ = page.set_cookie(&format!(
            "{key}={value}; Max-Age=31536000; Path=/; SameSite=Strict"
        ));
    }
}

fn theme() -> Theme {
    Theme::parse(Some(read(APPEARANCE).as_deref().unwrap_or("auto"))).unwrap_or(Theme::Auto)
}

pub(crate) fn saved_swedish() -> bool {
    read(LANGUAGE).as_deref() == Some("sv")
}

#[derive(Clone, Copy)]
pub(crate) struct Preferences {
    pub swedish: RwSignal<bool>,
    theme: RwSignal<Theme>,
}

pub(crate) fn install(host: web_sys::HtmlElement) {
    let prefs = Preferences {
        swedish: RwSignal::new(saved_swedish()),
        theme: RwSignal::new(theme()),
    };
    provide_context(prefs);
    Effect::new(move |_| {
        let language = if prefs.swedish.get() { "sv" } else { "en" };
        if let Some(root) = document().document_element() {
            let _ = root.set_attribute("lang", language);
        }
        if document()
            .body()
            .is_some_and(|body| body.has_attribute("data-ade-native-menu"))
        {
            wasm_bindgen_futures::spawn_local(async move {
                let init = crate::http::request();
                init.set_method("POST");
                let _ = crate::http::fetch(&format!("/api/ui-language/{language}"), &init).await;
            });
        }
    });
    Effect::new(move |_| {
        let _ = host.set_attribute(crate::THEME_ATTRIBUTE, prefs.theme.get().attribute());
        if let Some(body) = document().body() {
            let _ = body.set_attribute(crate::THEME_ATTRIBUTE, prefs.theme.get().attribute());
        }
    });
    let focus = window_event_listener(leptos::ev::focus, move |_| {
        if let Some(code) = read(LANGUAGE) {
            let sv = code == "sv";
            if sv != prefs.swedish.get_untracked() {
                prefs.swedish.set(sv);
            }
        }
        let choice = theme();
        if choice != prefs.theme.get_untracked() {
            prefs.theme.set(choice);
        }
    });
    on_cleanup(move || focus.remove());
}

#[component]
pub(crate) fn PreferencesMenu() -> impl IntoView {
    let prefs = expect_context::<Preferences>();
    let sv = move || prefs.swedish.get();
    let label = move || {
        if sv() {
            "Språk och utseende"
        } else {
            "Language and appearance"
        }
    };
    view! {
        <details class="command-menu preferences" data-command-menu="preferences">
            <summary class="button" aria-label=label title=label>
                {icon("globe")} {move || if sv() { "SV" } else { "EN" }}
            </summary>
            <div class="command-list">
                <fieldset>
                    <legend>{move || if sv() { "Språk" } else { "Language" }}</legend>
                    <div class="preference-options">
                        {[(false, "en", "English"), (true, "sv", "Svenska")].into_iter().map(|(swedish, code, name)| view! {
                            <button class="button" type="button" lang=code
                                aria-pressed=move || (sv() == swedish).to_string()
                                on:click=move |_| {
                                    prefs.swedish.set(swedish);
                                    save(LANGUAGE, code);
                                }>{name}</button>
                        }).collect_view()}
                    </div>
                </fieldset>
                <fieldset>
                    <legend>{move || if sv() { "Utseende" } else { "Appearance" }}</legend>
                    <div class="preference-options">
                        {[(Theme::Auto, "System", "System"), (Theme::Light, "Light", "Ljust"), (Theme::Dark, "Dark", "Mörkt")]
                            .into_iter().map(|(choice, english, svenska)| view! {
                                <button class="button" type="button"
                                    aria-pressed=move || (prefs.theme.get() == choice).to_string()
                                    on:click=move |_| {
                                        prefs.theme.set(choice);
                                        save(APPEARANCE, choice.attribute());
                                    }>{move || if sv() { svenska } else { english }}</button>
                            }).collect_view()}
                    </div>
                </fieldset>
            </div>
        </details>
    }
}
