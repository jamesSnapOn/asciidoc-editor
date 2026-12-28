//! The browser adapter: a thin wrapper over `window.adeWorkspace`, which
//! keeps the project list in the page (`assets/browser-folder.js`). Each of
//! its functions answers with a promise of the same JSON as the launcher.

use js_sys::{Function, Promise, Reflect};
use serde::Serialize;
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use wasm_bindgen_futures::JsFuture;

use super::port::{Outcome, Workspace, WorkspaceState};
use crate::{
    project::Reply,
    project_config::{self, FILE_NAME, ProjectConfig},
    user_settings::Writer,
};

/// Shown when the page has no `window.adeWorkspace`.
pub(crate) const MISSING: &str = "Projects are not available on this page.";

pub(crate) struct BrowserWorkspace;

impl BrowserWorkspace {
    async fn call(&self, name: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let window = web_sys::window().ok_or(MISSING)?;
        let host = Reflect::get(&window, &"adeWorkspace".into()).map_err(|_| MISSING)?;
        if host.is_undefined() || host.is_null() {
            return Err(MISSING.into());
        }
        let function = Reflect::get(&host, &name.into())
            .ok()
            .and_then(|value| value.dyn_into::<Function>().ok())
            .ok_or(MISSING)?;
        let args: js_sys::Array = args.iter().collect();
        let answer = function.apply(&host, &args).map_err(reason)?;
        JsFuture::from(Promise::resolve(&answer))
            .await
            .map_err(reason)
    }

    async fn outcome(&self, name: &str, args: &[JsValue]) -> Result<Outcome, String> {
        Outcome::from_json(&self.call(name, args).await?)
    }
}

/// A rejection's message: an `Error`'s, a plain string, or a general one.
fn reason(error: JsValue) -> String {
    error
        .as_string()
        .or_else(|| Reflect::get(&error, &"message".into()).ok()?.as_string())
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| "The project list could not be reached.".into())
}

impl Workspace for BrowserWorkspace {
    fn load(&self) -> Reply<'_, WorkspaceState> {
        Box::pin(async move { WorkspaceState::from_json(&self.call("load", &[]).await?) })
    }

    fn save_preferences<'a>(&'a self, language: &'a str, appearance: &'a str) -> Reply<'a, ()> {
        Box::pin(async move {
            self.call("savePreferences", &[language.into(), appearance.into()])
                .await
                .map(|_| ())
        })
    }

    fn open_project<'a>(&'a self, id: &'a str) -> Reply<'a, Outcome> {
        Box::pin(async move { self.outcome("openProject", &[id.into()]).await })
    }

    fn open_folder(&self) -> Reply<'_, Outcome> {
        Box::pin(async move { self.outcome("openFolder", &[]).await })
    }

    fn configure<'a>(
        &'a self,
        token: &'a str,
        document: &'a str,
        save: bool,
    ) -> Reply<'a, Outcome> {
        Box::pin(async move {
            self.outcome("configure", &[token.into(), document.into(), save.into()])
                .await
        })
    }

    /// The browser keeps no versions, so nobody has to be named.
    fn create_project<'a>(
        &'a self,
        title: &'a str,
        _writer: Option<&'a Writer>,
    ) -> Reply<'a, Outcome> {
        Box::pin(async move { self.outcome("createProject", &[title.into()]).await })
    }

    fn open_file(&self) -> Reply<'_, Outcome> {
        Box::pin(async move { self.outcome("openFile", &[]).await })
    }

    fn locate<'a>(&'a self, id: &'a str) -> Reply<'a, Outcome> {
        Box::pin(async move { self.outcome("locate", &[id.into()]).await })
    }

    fn remove<'a>(&'a self, id: &'a str) -> Reply<'a, ()> {
        Box::pin(async move { self.call("remove", &[id.into()]).await.map(|_| ()) })
    }
}

// Project rules for `window.adeWorkspace` in `browser-folder.js`. The script
// asks these instead of repeating the rules, so the browser and the
// launcher read dot files, check paths and name new projects alike.

/// What a dot file says: the main document, or a message naming the file.
#[derive(Debug, PartialEq, Serialize)]
struct ConfigAnswer {
    document: Option<String>,
    /// Written by a newer editor: open the project read-only.
    newer: bool,
    error: Option<String>,
}

fn config_answer(text: &str) -> ConfigAnswer {
    let refused = |error: String| ConfigAnswer {
        document: None,
        newer: false,
        error: Some(error),
    };
    match project_config::parse(text) {
        Err(error) => refused(error.to_string()),
        // `parse` leaves a newer file's document unchecked.
        Ok(config) if !is_project_document(&config.document) => refused(format!(
            "{FILE_NAME} does not name an AsciiDoc main document inside the project folder"
        )),
        Ok(config) => ConfigAnswer {
            newer: config.is_newer(),
            document: Some(config.document),
            error: None,
        },
    }
}

/// A project's dot file text: `{document, newer, error}`. The caller still
/// checks that the document exists.
#[wasm_bindgen(js_name = adeProjectConfig)]
pub fn ade_project_config(text: &str) -> JsValue {
    to_js(&config_answer(text))
}

fn new_project_config(document: &str) -> String {
    ProjectConfig::new(document.to_owned()).to_json()
}

/// The text of a new dot file that names `document`.
#[wasm_bindgen(js_name = adeNewProjectConfig)]
pub fn ade_new_project_config(document: &str) -> String {
    new_project_config(document)
}

fn theme_folders(document: &str) -> Vec<String> {
    project_config::theme_folders(document)
}

/// The folders, relative to the project root, that theme discovery looks in
/// for `document`. The script says which exist ([`ade_discovered_config`]).
#[wasm_bindgen(js_name = adeThemeFolders)]
pub fn ade_theme_folders(document: &str) -> Vec<String> {
    theme_folders(document)
}

fn discovered_config_text(document: &str, found: &[String]) -> String {
    project_config::discovered(document, |folder| found.iter().any(|f| f == folder)).to_json()
}

/// The text of a dot file saved for a folder that had none: it names
/// `document` and keeps the theme folders, from [`ade_theme_folders`], that
/// the script found, as the desktop app does.
#[wasm_bindgen(js_name = adeDiscoveredConfig)]
pub fn ade_discovered_config(document: &str, found: Vec<String>) -> String {
    discovered_config_text(document, &found)
}

/// A new project's title as checked, its folder and document name, or the
/// reason there is none.
#[derive(Debug, PartialEq, Serialize)]
struct StemAnswer {
    /// The title trimmed as `project_stem` trims it: the heading and the
    /// list name. JavaScript's own `trim()` would keep U+0085.
    title: Option<String>,
    stem: Option<String>,
    error: Option<String>,
}

fn stem_answer(title: &str) -> StemAnswer {
    match project_config::project_stem(title) {
        Ok(stem) => StemAnswer {
            title: Some(title.trim().to_owned()),
            stem: Some(stem),
            error: None,
        },
        Err(error) => StemAnswer {
            title: None,
            stem: None,
            error: Some(error.to_string()),
        },
    }
}

/// `{title, stem, error}` for a new project's title. Use the returned
/// title, not the one given.
#[wasm_bindgen(js_name = adeProjectStem)]
pub fn ade_project_stem(title: &str) -> JsValue {
    to_js(&stem_answer(title))
}

fn is_project_document(path: &str) -> bool {
    project_config::safe_relative(path) && project_config::is_document(path)
}

/// True for a path inside the project with an AsciiDoc extension.
#[wasm_bindgen(js_name = adeIsDocument)]
pub fn ade_is_document(path: &str) -> bool {
    is_project_document(path)
}

/// The only candidate, or nothing when there are none or several.
#[wasm_bindgen(js_name = adeMainDocument)]
pub fn ade_main_document(candidates: Vec<String>) -> Option<String> {
    project_config::main_document(&candidates)
}

/// The Swedish text for an English message in `assets/sv.tsv`, or the
/// message itself. For messages the script shows on its own.
#[wasm_bindgen(js_name = adeSwedish)]
pub fn ade_swedish(english: &str) -> String {
    crate::i18n::lookup(english).to_owned()
}

fn to_js(value: &impl Serialize) -> JsValue {
    serde_json::to_string(value)
        .ok()
        .and_then(|text| js_sys::JSON::parse(&text).ok())
        .unwrap_or(JsValue::NULL)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(text: &str) -> ConfigAnswer {
        config_answer(text)
    }

    #[test]
    fn a_current_dot_file_names_its_document() {
        let found = answer(r#"{"version":1,"document":"docs/guide.adoc","templates":[]}"#);
        assert_eq!(
            found,
            ConfigAnswer {
                document: Some("docs/guide.adoc".into()),
                newer: false,
                error: None
            }
        );
    }

    #[test]
    fn a_bad_dot_file_gives_a_message_naming_it() {
        for text in [
            "{not json",
            r#"{"version":1,"document":"../outside.adoc"}"#,
            r#"{"version":1,"document":"notes.md"}"#,
            r#"{"document":"a.adoc"}"#,
            // A newer file's document is checked here, since parse skips it.
            r#"{"version":2,"document":"C:/elsewhere.adoc"}"#,
            r#"{"version":2,"document":"/abs.adoc"}"#,
            r#"{"version":2,"document":"a\\b.adoc"}"#,
            r#"{"version":2,"document":{"moved":"x.adoc"}}"#,
        ] {
            let found = answer(text);
            assert_eq!(found.document, None, "{text}");
            let error = found.error.unwrap_or_default();
            assert!(error.starts_with(".asciidoc-editor.json "), "{text}: {error}");
            assert!(translated(&error), "Add to assets/sv.tsv: {error}");
        }
    }

    #[test]
    fn a_newer_dot_file_opens_read_only() {
        let found = answer(r#"{"version":3,"document":"book/main.adoc","shape":{}}"#);
        assert_eq!(
            found,
            ConfigAnswer {
                document: Some("book/main.adoc".into()),
                newer: true,
                error: None
            }
        );
    }

    #[test]
    fn a_new_dot_file_is_version_one_with_no_templates() {
        let text = new_project_config("b/two.asc");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"version": 1, "document": "b/two.asc", "templates": []})
        );
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn a_saved_dot_file_keeps_the_theme_folders_found() {
        assert_eq!(
            theme_folders("notes/day.adoc"),
            ["_themes", "themes", "notes/themes"]
        );
        let found = vec![
            "_themes".to_owned(),
            "notes/themes".to_owned(),
            "unasked".to_owned(),
        ];
        let value: serde_json::Value =
            serde_json::from_str(&discovered_config_text("notes/day.adoc", &found)).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"version": 1, "document": "notes/day.adoc",
                "templates": ["_themes", "notes/themes"], "writerTemplates": ".editor-templates"})
        );
        // With no theme folders the file is the same as a new project's.
        assert_eq!(
            discovered_config_text("day.adoc", &[]),
            new_project_config("day.adoc")
        );
    }

    #[test]
    fn stems_come_with_a_message() {
        assert_eq!(
            stem_answer("  Field  guide! "),
            StemAnswer {
                title: Some("Field  guide!".into()),
                stem: Some("field-guide".into()),
                error: None
            }
        );
        for title in ["", "!!!", "NUL", "com3", "Two\nlines", "Next\u{85}line"] {
            let found = stem_answer(title);
            assert_eq!((found.title, found.stem), (None, None), "{title}");
            let error = found.error.unwrap_or_default();
            assert!(translated(&error), "{title}: {error}");
        }
    }

    /// The script writes `title` into the heading and the list, so Rust's
    /// trim is the only one: JavaScript's `trim()` keeps U+0085.
    #[test]
    fn the_title_is_trimmed_where_it_is_checked() {
        let found = stem_answer("\u{85} Field guide\t\u{85}\n");
        assert_eq!(found.title.as_deref(), Some("Field guide"));
        assert_eq!(found.stem.as_deref(), Some("field-guide"));
        let heading = format!("= {}\n", found.title.unwrap());
        assert!(!heading.trim_end_matches('\n').chars().any(char::is_control), "{heading:?}");
    }

    #[test]
    fn documents_are_safe_asciidoc_paths() {
        for ok in ["a.adoc", "b/c.ASC", "d/e/f.asciidoc", "g.ad", "h.txt"] {
            assert!(is_project_document(ok), "{ok}");
        }
        for no in ["a.md", "../a.adoc", "/a.adoc", "a\\b.adoc", "c:/a.adoc", ".adoc", ""] {
            assert!(!is_project_document(no), "{no}");
        }
    }

    const SV: &str = include_str!("../../assets/sv.tsv");

    /// True when `assets/sv.tsv` translates `message`, exactly or through a
    /// key with one `{}` placeholder.
    fn translated(message: &str) -> bool {
        SV.lines().filter_map(|l| l.split_once('\t')).any(|(key, _)| {
            match key.split_once("{}") {
                None => key == message,
                Some((before, after)) => message
                    .strip_prefix(before)
                    .is_some_and(|rest| rest.len() >= after.len() && rest.ends_with(after)),
            }
        })
    }

    /// Every message `browser-folder.js` returns or shows is translated.
    #[test]
    fn script_messages_have_swedish_entries() {
        let script = include_str!("../../assets/browser-folder.js");
        let mut keys = Vec::new();
        for marker in ["refused(\"", "fail(\"", "notify(\""] {
            for part in script.split(marker).skip(1) {
                keys.push(part.split('"').next().unwrap_or_default().to_owned());
            }
        }
        assert!(keys.len() >= 10, "{keys:?}");
        let labels: Vec<_> = SV.lines().filter_map(|l| l.split_once('\t')).map(|(k, _)| k).collect();
        let missing: Vec<_> = keys.iter().filter(|k| !labels.contains(&k.as_str())).collect();
        assert!(missing.is_empty(), "Add to assets/sv.tsv: {missing:#?}");
    }
}
