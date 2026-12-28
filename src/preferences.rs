//! Desktop UI preferences. They belong to the writer, never to the publication.
//!
//! They are read, in this order, from:
//! 1. the page's `asciidoc-settings` meta, which the desktop app's pages carry;
//! 2. `localStorage["ade_settings"]`, the browser's user settings, which the
//!    start screen's project list shares (`assets/browser-folder.js`);
//! 3. the old `ade_language` and `ade_theme` cookies, once: the first read
//!    builds `ade_settings` from them.
//!
//! A project window saves with `PUT /api/settings`; the browser saves to
//! `ade_settings`. The launcher's start screen saves through its workspace.
//! The desktop pages always carry the meta, so there the launcher's start
//! screen moves the old cookies into the settings file once and expires them
//! ([`launcher_cookie_choice`]).
use std::cell::Cell;

use crate::{
    editor_icon::icon,
    theme::Theme,
    user_settings::{SidePanel, UserSettings},
};
use leptos::prelude::*;
use serde_json::Value;
use wasm_bindgen::{JsCast, prelude::wasm_bindgen};

const SETTINGS_META: &str = "asciidoc-settings";
const LAUNCHER_META: &str = "asciidoc-launcher";
const SETTINGS_ENDPOINT: &str = "/api/settings";
/// The browser's user settings, in the shape of the desktop's `settings.json`.
const STORE: &str = "ade_settings";
/// Unreadable settings are kept here, as the desktop keeps `settings.invalid.json`.
const SET_ASIDE: &str = "ade_settings.invalid";
const OLD_LANGUAGE: &str = "ade_language";
const OLD_APPEARANCE: &str = "ade_theme";
/// Sent to every mounted screen when another window's choice arrives.
const CHANGED: &str = "ade-settings";

/// A language and an appearance code, as the settings write them.
#[derive(Clone, Debug, PartialEq)]
struct Choice {
    language: String,
    appearance: String,
}

impl Choice {
    /// Unknown codes fall back to English and the system appearance.
    fn new(language: Option<&str>, appearance: Option<&str>) -> Choice {
        Choice {
            language: if language == Some("sv") { "sv" } else { "en" }.into(),
            appearance: Theme::parse(Some(appearance.unwrap_or("auto")))
                .unwrap_or(Theme::Auto)
                .attribute()
                .into(),
        }
    }

    fn json(&self) -> String {
        serde_json::json!({"language": self.language, "appearance": self.appearance}).to_string()
    }
}

/// The choice in an `asciidoc-settings` meta's content.
fn meta_choice(content: &str) -> Option<Choice> {
    let value: Value = serde_json::from_str(content).ok()?;
    let field = |name| value.get(name).and_then(Value::as_str);
    Some(Choice::new(field("language"), field("appearance")))
}

/// What reading `ade_settings` found, and what must be written back.
#[derive(Debug, PartialEq)]
struct Stored {
    settings: UserSettings,
    /// Text to keep in [`SET_ASIDE`]: it could not be read.
    set_aside: Option<String>,
    /// Text to write to [`STORE`]: there was none that could be read.
    write: Option<String>,
}

/// Reads the stored settings. Without readable ones, the old cookies'
/// choices become new settings, and any unreadable text is kept aside so
/// that its project list is not lost.
fn stored(text: Option<&str>, old_language: Option<&str>, old_appearance: Option<&str>) -> Stored {
    if let Some(settings) = text.and_then(|text| crate::user_settings::parse(text).ok()) {
        return Stored {
            settings,
            set_aside: None,
            write: None,
        };
    }
    let old = Choice::new(old_language, old_appearance);
    let settings = UserSettings {
        language: old.language,
        appearance: old.appearance,
        ..UserSettings::default()
    };
    Stored {
        write: Some(settings.to_json()),
        set_aside: text.map(str::to_owned),
        settings,
    }
}

fn with_choice(text: &str, choice: &Choice) -> Option<String> {
    with_fields(text, [
        ("language", choice.language.clone().into()),
        ("appearance", choice.appearance.clone().into()),
    ])
}

fn with_side_panel(text: &str, sizes: SidePanel) -> Option<String> {
    with_fields(text, [("sidePanel", serde_json::to_value(sizes).ok()?)])
}

/// `text` with new values for some fields and every other field as it was,
/// or nothing when `text` is not settings this editor reads.
fn with_fields<const N: usize>(text: &str, changed: [(&str, Value); N]) -> Option<String> {
    crate::user_settings::parse(text).ok()?;
    let mut value: Value = serde_json::from_str(text).ok()?;
    let fields = value.as_object_mut()?;
    for (name, value) in changed {
        fields.insert(name.into(), value);
    }
    let mut out = serde_json::to_string_pretty(&value).ok()?;
    out.push('\n');
    Some(out)
}

fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

fn html_document() -> Option<web_sys::HtmlDocument> {
    web_sys::window()?.document()?.dyn_into().ok()
}

/// An old preference cookie of earlier versions.
fn old_value(key: &str) -> Option<String> {
    let cookies = html_document()?.cookie().ok()?;
    cookies.split(';').find_map(|pair| {
        let (name, value) = pair.trim().split_once('=')?;
        (name == key).then(|| value.to_owned())
    })
}

/// The choice to save from the old cookies: each one that is set and known
/// replaces that part of `saved`. `None` when neither cookie is set.
fn cookie_choice(
    saved: &Choice,
    language: Option<&str>,
    appearance: Option<&str>,
) -> Option<(&'static str, &'static str)> {
    if language.is_none() && appearance.is_none() {
        return None;
    }
    let language = match language.filter(|code| matches!(*code, "en" | "sv")) {
        Some(code) => code,
        None => &saved.language,
    };
    let appearance = appearance
        .and_then(|code| Theme::parse(Some(code)).ok())
        .unwrap_or_else(|| Theme::parse(Some(&saved.appearance)).unwrap_or(Theme::Auto));
    Some((
        if language == "sv" { "sv" } else { "en" },
        appearance.attribute(),
    ))
}

/// On the launcher's start screen, the choice that earlier desktop versions
/// kept in the `ade_language` and `ade_theme` cookies, to be saved in the
/// settings file once. `None` on other pages or when no cookie is left.
pub(crate) fn launcher_cookie_choice() -> Option<(&'static str, &'static str)> {
    meta(LAUNCHER_META)?;
    cookie_choice(
        &current(),
        old_value(OLD_LANGUAGE).as_deref(),
        old_value(OLD_APPEARANCE).as_deref(),
    )
}

/// Expires the old cookies, once the settings file keeps their choice.
pub(crate) fn forget_old_cookies() {
    let Some(page) = html_document() else {
        return;
    };
    for key in [OLD_LANGUAGE, OLD_APPEARANCE] {
        // The same path as earlier versions wrote them with.
        let _ = page.set_cookie(&format!("{key}=; Max-Age=0; Path=/; SameSite=Strict"));
    }
}

/// The browser's user settings. The first read, or one that finds
/// unreadable text, writes new settings from the old cookies.
pub(crate) fn stored_settings() -> UserSettings {
    let Some(store) = local_storage() else {
        return stored(
            None,
            old_value(OLD_LANGUAGE).as_deref(),
            old_value(OLD_APPEARANCE).as_deref(),
        )
        .settings;
    };
    let text = store.get_item(STORE).ok().flatten();
    let found = match &text {
        Some(text) => stored(Some(text), None, None),
        None => stored(
            None,
            old_value(OLD_LANGUAGE).as_deref(),
            old_value(OLD_APPEARANCE).as_deref(),
        ),
    };
    // Unreadable text keeps its own old choice out: cookies migrate once.
    if let Some(aside) = &found.set_aside {
        let _ = store.set_item(SET_ASIDE, aside);
    }
    if let Some(write) = &found.write {
        let _ = store.set_item(STORE, write);
    }
    found.settings
}

/// The browser's user settings as JSON, for `window.adeWorkspace`, so the
/// script and the editor read, migrate and set aside the same way.
#[wasm_bindgen(js_name = adeStoredSettings)]
pub fn ade_stored_settings() -> String {
    serde_json::to_string(&stored_settings()).unwrap_or_default()
}

fn meta(name: &str) -> Option<web_sys::Element> {
    document()
        .query_selector(&format!(r#"meta[name="{name}"]"#))
        .ok()?
}

/// A desktop project window: its service keeps the settings.
fn project_window() -> bool {
    meta(SETTINGS_META).is_some() && meta(LAUNCHER_META).is_none()
}

fn current() -> Choice {
    if let Some(choice) = meta(SETTINGS_META)
        .and_then(|meta| meta.get_attribute("content"))
        .and_then(|content| meta_choice(&content))
    {
        return choice;
    }
    let settings = stored_settings();
    Choice::new(Some(&settings.language), Some(&settings.appearance))
}

/// Keeps the page's meta in step with a choice made in this page, so that
/// a window focus reads it back rather than the choice the page loaded with.
fn record(choice: &Choice) {
    if let Some(meta) = meta(SETTINGS_META) {
        let _ = meta.set_attribute("content", &choice.json());
    }
}

thread_local! {
    /// Saves sent to the project service and not yet answered, and how many
    /// were ever sent: a settings read must not undo a newer choice.
    static SAVING: Cell<u32> = const { Cell::new(0) };
    static SAVES: Cell<u32> = const { Cell::new(0) };
    static READING: Cell<bool> = const { Cell::new(false) };
}

fn save(language: &str, appearance: &str) {
    let choice = Choice::new(Some(language), Some(appearance));
    if meta(SETTINGS_META).is_some() {
        record(&choice);
        // The launcher's start screen saves through its workspace.
        if !project_window() {
            return;
        }
        SAVING.with(|n| n.set(n.get() + 1));
        SAVES.with(|n| n.set(n.get() + 1));
        wasm_bindgen_futures::spawn_local(async move {
            let request = crate::http::json_request(
                "PUT",
                &[
                    ("language", &choice.language),
                    ("appearance", &choice.appearance),
                ],
            );
            if let Ok(init) = request
                && let Err(error) = crate::http::fetch(SETTINGS_ENDPOINT, &init).await
            {
                web_sys::console::warn_1(&error.into());
            }
            SAVING.with(|n| n.set(n.get() - 1));
        });
        return;
    }
    let Some(store) = local_storage() else {
        return;
    };
    let text = store.get_item(STORE).ok().flatten();
    let next = text
        .and_then(|text| with_choice(&text, &choice))
        .unwrap_or_else(|| {
            let mut settings = stored_settings();
            settings.language = choice.language.clone();
            settings.appearance = choice.appearance.clone();
            settings.to_json()
        });
    let _ = store.set_item(STORE, &next);
}

/// Asks the project service for the settings, which another window may have
/// changed, and tells each mounted screen when they arrive.
fn read_service() {
    if READING.with(Cell::get) || SAVING.with(Cell::get) > 0 {
        return;
    }
    READING.with(|reading| reading.set(true));
    let saves = SAVES.with(Cell::get);
    wasm_bindgen_futures::spawn_local(async move {
        let answer = match crate::http::fetch(SETTINGS_ENDPOINT, &crate::http::request()).await {
            Ok(response) => crate::http::json(&response).await.ok(),
            Err(_) => None,
        };
        READING.with(|reading| reading.set(false));
        if SAVES.with(Cell::get) != saves || SAVING.with(Cell::get) > 0 {
            return;
        }
        let Some(choice) = answer.and_then(|value| {
            let field = |name| crate::http::property(&value, name);
            Some(Choice::new(
                Some(&field("language")?),
                Some(&field("appearance")?),
            ))
        }) else {
            return;
        };
        if choice != current() {
            record(&choice);
            if let Ok(event) = web_sys::Event::new(CHANGED) {
                let _ = window().dispatch_event(&event);
            }
        }
    });
}

/// The side panel's saved sizes. Each window reads them once, when it opens.
pub(crate) fn saved_side_panel() -> SidePanel {
    let sizes = match meta(SETTINGS_META).and_then(|meta| meta.get_attribute("content")) {
        Some(content) => serde_json::from_str::<Value>(&content)
            .ok()
            .and_then(|mut value| serde_json::from_value(value.get_mut("sidePanel")?.take()).ok()),
        None => stored_settings().side_panel,
    };
    sizes.filter(SidePanel::is_valid).unwrap_or_default()
}

pub(crate) fn save_side_panel(sizes: SidePanel) {
    if project_window() {
        wasm_bindgen_futures::spawn_local(async move {
            let body = serde_json::json!({ "sidePanel": sizes }).to_string();
            if let Ok(init) = crate::http::json_text_request("PUT", &body)
                && let Err(error) = crate::http::fetch(SETTINGS_ENDPOINT, &init).await
            {
                web_sys::console::warn_1(&error.into());
            }
        });
    } else if let Some(store) = local_storage() {
        let text = store.get_item(STORE).ok().flatten();
        if let Some(next) = text.and_then(|text| with_side_panel(&text, sizes)) {
            let _ = store.set_item(STORE, &next);
        }
    }
}

fn theme() -> Theme {
    Theme::parse(Some(&current().appearance)).unwrap_or(Theme::Auto)
}

pub(crate) fn saved_swedish() -> bool {
    current().language == "sv"
}

#[derive(Clone, Copy)]
pub(crate) struct Preferences {
    pub swedish: RwSignal<bool>,
    pub theme: RwSignal<Theme>,
}

impl Preferences {
    /// Takes on a choice saved elsewhere, such as the start screen's user
    /// settings. Only the controls change; the caller has saved it. On a
    /// desktop page the page's meta follows, so a window focus does not undo
    /// it. An unknown appearance is ignored.
    pub(crate) fn apply(&self, language: &str, appearance: &str) {
        let swedish = language == "sv";
        if swedish != self.swedish.get_untracked() {
            self.swedish.set(swedish);
        }
        if let Ok(choice) = Theme::parse(Some(appearance))
            && choice != self.theme.get_untracked()
        {
            self.theme.set(choice);
        }
        let (language, appearance) = self.codes();
        record(&Choice::new(Some(language), Some(appearance)));
    }

    fn codes(&self) -> (&'static str, &'static str) {
        let language = if self.swedish.get_untracked() {
            "sv"
        } else {
            "en"
        };
        (language, self.theme.get_untracked().attribute())
    }

    /// Takes on the saved choice again.
    fn sync(&self) {
        let saved = current();
        let swedish = saved.language == "sv";
        if swedish != self.swedish.get_untracked() {
            self.swedish.set(swedish);
        }
        let choice = Theme::parse(Some(&saved.appearance)).unwrap_or(Theme::Auto);
        if choice != self.theme.get_untracked() {
            self.theme.set(choice);
        }
    }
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
    // Another tab or window may have changed the choice.
    let focus = window_event_listener(leptos::ev::focus, move |_| {
        prefs.sync();
        if project_window() {
            read_service();
        }
    });
    let changed = window_event_listener_untyped(CHANGED, move |_| prefs.sync());
    on_cleanup(move || {
        focus.remove();
        changed.remove();
    });
}

/// `choose`, when given, is handed each choice as `(language, appearance)`
/// codes instead of the menu applying and saving it, so the caller can save
/// it first and then call [`Preferences::apply`].
#[component]
pub(crate) fn PreferencesMenu(
    #[prop(optional)] choose: Option<UnsyncCallback<(&'static str, &'static str)>>,
) -> impl IntoView {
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
                                on:click=move |_| match choose {
                                    Some(choose) => choose.run((code, prefs.theme.get_untracked().attribute())),
                                    None => {
                                        prefs.swedish.set(swedish);
                                        save(code, prefs.theme.get_untracked().attribute());
                                    }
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
                                    on:click=move |_| match choose {
                                        Some(choose) => {
                                            let language = if prefs.swedish.get_untracked() { "sv" } else { "en" };
                                            choose.run((language, choice.attribute()));
                                        }
                                        None => {
                                            prefs.theme.set(choice);
                                            save(prefs.codes().0, choice.attribute());
                                        }
                                    }>{move || if sv() { svenska } else { english }}</button>
                            }).collect_view()}
                    </div>
                </fieldset>
            </div>
        </details>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTED: &str = r#"{"version":1,"language":"en","appearance":"auto","projects":[
        {"id":"p1","name":"Atlas","source":{"kind":"browser","handle":"p1"},"lastOpened":"2026-12-01T00:00:00Z"}],
        "later":{"kept":true}}"#;

    fn choice(language: &str, appearance: &str) -> Choice {
        Choice::new(Some(language), Some(appearance))
    }

    #[test]
    fn unknown_codes_fall_back() {
        assert_eq!(Choice::new(None, None), choice("en", "auto"));
        assert_eq!(
            Choice::new(Some("invalid"), Some("invalid")),
            choice("en", "auto")
        );
        assert_eq!(Choice::new(Some("sv"), Some("dark")), choice("sv", "dark"));
    }

    #[test]
    fn the_meta_names_language_and_appearance() {
        assert_eq!(
            meta_choice(r#"{"language":"sv","appearance":"light"}"#),
            Some(choice("sv", "light"))
        );
        assert_eq!(
            meta_choice(r#"{"language":"sv"}"#),
            Some(choice("sv", "auto"))
        );
        assert_eq!(meta_choice("{not json"), None);
        let written = choice("sv", "dark").json();
        assert_eq!(meta_choice(&written), Some(choice("sv", "dark")));
    }

    #[test]
    fn the_launcher_moves_set_cookies_once() {
        let saved = choice("sv", "dark");
        assert_eq!(cookie_choice(&saved, None, None), None);
        assert_eq!(
            cookie_choice(&choice("en", "auto"), Some("sv"), Some("light")),
            Some(("sv", "light"))
        );
        // A cookie that is not set, or not known, leaves the saved choice.
        assert_eq!(
            cookie_choice(&saved, None, Some("light")),
            Some(("sv", "light"))
        );
        assert_eq!(
            cookie_choice(&saved, Some("en"), None),
            Some(("en", "dark"))
        );
        assert_eq!(
            cookie_choice(&saved, Some("xx"), Some("blue")),
            Some(("sv", "dark"))
        );
    }

    #[test]
    fn readable_settings_are_left_as_they_are() {
        let found = stored(Some(LISTED), Some("sv"), Some("dark"));
        assert_eq!((found.write, found.set_aside), (None, None));
        assert_eq!(found.settings.language, "en");
        assert_eq!(found.settings.projects[0].name, "Atlas");
    }

    #[test]
    fn the_first_read_takes_the_old_cookies() {
        let found = stored(None, Some("sv"), Some("light"));
        assert_eq!(found.set_aside, None);
        let written = crate::user_settings::parse(&found.write.unwrap()).unwrap();
        assert_eq!(written, found.settings);
        assert_eq!(
            (
                written.version,
                written.language.as_str(),
                written.appearance.as_str(),
                written.projects.len()
            ),
            (1, "sv", "light", 0)
        );
        let invalid = stored(None, Some("xx"), Some("blue"));
        assert_eq!(
            (
                invalid.settings.language.as_str(),
                invalid.settings.appearance.as_str()
            ),
            ("en", "auto")
        );
    }

    #[test]
    fn unreadable_or_newer_settings_are_kept_aside() {
        for text in [
            "{not json",
            r#"{"version":2,"language":"sv","appearance":"dark","projects":[]}"#,
        ] {
            let found = stored(Some(text), None, None);
            assert_eq!(found.set_aside.as_deref(), Some(text));
            assert_eq!(found.settings, UserSettings::default());
            assert!(found.write.is_some());
        }
    }

    #[test]
    fn a_choice_keeps_the_projects_and_other_fields() {
        let next = with_choice(LISTED, &choice("sv", "dark")).unwrap();
        let value: Value = serde_json::from_str(&next).unwrap();
        assert_eq!(
            (value["language"].as_str(), value["appearance"].as_str()),
            (Some("sv"), Some("dark"))
        );
        assert_eq!(value["projects"][0]["id"], "p1");
        assert_eq!(value["later"]["kept"], true);
        assert!(next.ends_with('\n'));
    }

    #[test]
    fn side_panel_sizes_keep_every_other_setting() {
        let sizes = SidePanel { width: Some(420.0), outline: None };
        let next = with_side_panel(LISTED, sizes).unwrap();
        let settings = crate::user_settings::parse(&next).unwrap();
        assert_eq!(settings.side_panel, Some(sizes));
        assert_eq!(settings.projects[0].id, "p1");
        let value: Value = serde_json::from_str(&next).unwrap();
        assert_eq!(value["later"]["kept"], true);
        assert_eq!(value["sidePanel"], serde_json::json!({"width": 420.0}));
        assert_eq!(with_side_panel("{not json", sizes), None);
    }

    #[test]
    fn a_choice_is_not_written_over_unreadable_settings() {
        for text in [
            "{not json",
            r#"{"version":2,"language":"en","appearance":"auto"}"#,
            "[]",
        ] {
            assert_eq!(with_choice(text, &choice("sv", "dark")), None, "{text}");
        }
    }
}
