//! What the start screen asks of the place projects live. On the desktop that
//! is the launcher's HTTP API; in the browser it is `window.adeWorkspace`.
//! Both answer with the same JSON, which is read here.

use std::collections::BTreeMap;

use serde::Deserialize;
use wasm_bindgen::JsValue;

use crate::{
    project::Reply,
    user_settings::{UserSettings, Writer},
};

/// Shown when an answer is not one this build understands.
pub(crate) const UNREADABLE: &str =
    "The project list gave an answer this editor does not understand.";

/// What an action that may open something came to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Outcome {
    /// The writer closed a dialog. Nothing changed.
    Cancelled,
    /// A project or file opened. Go to `navigate` if there is one; otherwise
    /// the host has already moved the writer on.
    Opened { navigate: Option<String> },
    /// The folder has no project settings: the writer picks the main document.
    Configure {
        token: String,
        candidates: Vec<String>,
        suggested: Option<String>,
    },
    /// Nothing opened, for the reason given.
    Refused(String),
}

impl Outcome {
    /// Reads an answer from the launcher or `window.adeWorkspace`.
    pub(crate) fn from_json(value: &JsValue) -> Result<Outcome, String> {
        Outcome::from_text(&stringify(value)?)
    }

    pub(crate) fn from_text(text: &str) -> Result<Outcome, String> {
        let wire: Wire = serde_json::from_str(text).map_err(|_| UNREADABLE.to_string())?;
        Ok(match wire {
            Wire::Cancelled => Outcome::Cancelled,
            Wire::Opened { navigate } => Outcome::Opened { navigate },
            Wire::Configure {
                token,
                candidates,
                suggested,
            } => Outcome::Configure {
                token,
                candidates,
                suggested,
            },
            Wire::Refused { message } => Outcome::Refused(message),
        })
    }
}

/// The JSON shape of an [`Outcome`], told apart by `status`.
#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
enum Wire {
    Cancelled,
    Opened {
        #[serde(default)]
        navigate: Option<String>,
    },
    Configure {
        token: String,
        candidates: Vec<String>,
        #[serde(default)]
        suggested: Option<String>,
    },
    Refused {
        message: String,
    },
}

/// The settings and which listed projects can be reached now.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub(crate) struct WorkspaceState {
    pub settings: UserSettings,
    #[serde(default)]
    pub available: BTreeMap<String, bool>,
    /// A new project can have versions, so it needs a writer.
    #[serde(default)]
    pub versions: bool,
}

impl WorkspaceState {
    pub(crate) fn from_json(value: &JsValue) -> Result<WorkspaceState, String> {
        WorkspaceState::from_text(&stringify(value)?)
    }

    pub(crate) fn from_text(text: &str) -> Result<WorkspaceState, String> {
        serde_json::from_str(text).map_err(|_| UNREADABLE.to_string())
    }

    /// A project the answer says nothing about counts as unavailable.
    pub(crate) fn is_available(&self, id: &str) -> bool {
        self.available.get(id).copied().unwrap_or(false)
    }
}

fn stringify(value: &JsValue) -> Result<String, String> {
    js_sys::JSON::stringify(value)
        .ok()
        .and_then(|text| text.as_string())
        .ok_or_else(|| UNREADABLE.to_string())
}

/// The operations behind the start screen.
pub(crate) trait Workspace {
    fn load(&self) -> Reply<'_, WorkspaceState>;
    fn save_preferences<'a>(&'a self, language: &'a str, appearance: &'a str) -> Reply<'a, ()>;
    fn open_project<'a>(&'a self, id: &'a str) -> Reply<'a, Outcome>;
    fn open_folder(&self) -> Reply<'_, Outcome>;
    fn configure<'a>(&'a self, token: &'a str, document: &'a str, save: bool)
    -> Reply<'a, Outcome>;
    /// `writer` saves the first version, where the state says `versions`.
    fn create_project<'a>(
        &'a self,
        title: &'a str,
        writer: Option<&'a Writer>,
    ) -> Reply<'a, Outcome>;
    fn open_file(&self) -> Reply<'_, Outcome>;
    fn locate<'a>(&'a self, id: &'a str) -> Reply<'a, Outcome>;
    fn remove<'a>(&'a self, id: &'a str) -> Reply<'a, ()>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user_settings::Source;

    #[test]
    fn reads_cancelled() {
        assert_eq!(
            Outcome::from_text(r#"{"status":"cancelled"}"#),
            Ok(Outcome::Cancelled)
        );
    }

    #[test]
    fn reads_opened_with_and_without_navigation() {
        assert_eq!(
            Outcome::from_text(r#"{"status":"opened","navigate":"/_start/abc"}"#),
            Ok(Outcome::Opened {
                navigate: Some("/_start/abc".into())
            })
        );
        assert_eq!(
            Outcome::from_text(r#"{"status":"opened","navigate":null}"#),
            Ok(Outcome::Opened { navigate: None })
        );
        assert_eq!(
            Outcome::from_text(r#"{"status":"opened"}"#),
            Ok(Outcome::Opened { navigate: None })
        );
    }

    #[test]
    fn reads_configure() {
        let text = r#"{"status":"configure","token":"t1","candidates":["a.adoc","dir/b.asc"],"suggested":"a.adoc"}"#;
        assert_eq!(
            Outcome::from_text(text),
            Ok(Outcome::Configure {
                token: "t1".into(),
                candidates: vec!["a.adoc".into(), "dir/b.asc".into()],
                suggested: Some("a.adoc".into()),
            })
        );
        let text = r#"{"status":"configure","token":"t2","candidates":["x.txt"],"suggested":null}"#;
        assert_eq!(
            Outcome::from_text(text),
            Ok(Outcome::Configure {
                token: "t2".into(),
                candidates: vec!["x.txt".into()],
                suggested: None,
            })
        );
    }

    #[test]
    fn reads_refused() {
        assert_eq!(
            Outcome::from_text(r#"{"status":"refused","message":"No."}"#),
            Ok(Outcome::Refused("No.".into()))
        );
    }

    #[test]
    fn an_unknown_or_incomplete_answer_is_an_error() {
        for text in [
            r#"{"status":"teleported"}"#,
            r#"{"navigate":"/"}"#,
            r#"{"status":"refused"}"#,
            r#"{"status":"configure","candidates":[]}"#,
            "not json",
        ] {
            assert_eq!(Outcome::from_text(text), Err(UNREADABLE.into()), "{text}");
        }
    }

    #[test]
    fn reads_the_state() {
        let text = r#"{
            "settings": {"version":1,"language":"sv","appearance":"dark","projects":[
                {"id":"p1","name":"Guide","source":{"kind":"folder","path":"/w/guide"},
                 "lastOpened":"2026-12-17T10:42:00Z","document":null,"trusted":true},
                {"id":"p2","name":"Notes","source":{"kind":"browser","handle":"h2"},
                 "lastOpened":"2026-12-16T10:42:00Z"}
            ]},
            "available": {"p1": true, "p2": false}
        }"#;
        let state = WorkspaceState::from_text(text).unwrap();
        assert_eq!(state.settings.language, "sv");
        assert_eq!(state.settings.appearance, "dark");
        let ids: Vec<_> = state.settings.projects.iter().map(|p| &p.id).collect();
        assert_eq!(ids, ["p1", "p2"]);
        assert_eq!(
            state.settings.projects[0].source,
            Source::Folder {
                path: "/w/guide".into()
            }
        );
        assert!(state.is_available("p1"));
        assert!(!state.is_available("p2"));
    }

    #[test]
    fn available_defaults_to_false() {
        let text = r#"{"settings":{"version":1,"language":"en","appearance":"auto","projects":[
            {"id":"p1","name":"A","source":{"kind":"folder","path":"/a"},"lastOpened":""}]}}"#;
        let state = WorkspaceState::from_text(text).unwrap();
        assert!(state.available.is_empty());
        assert!(!state.is_available("p1"));

        let text = r#"{"settings":{"version":1,"language":"en","appearance":"auto"},"available":{"other":true}}"#;
        let state = WorkspaceState::from_text(text).unwrap();
        assert!(!state.is_available("p1"));
    }

    #[test]
    fn versions_are_off_unless_the_answer_says_otherwise() {
        let read = |rest: &str| {
            let text = format!(r#"{{"settings":{{"version":1}}{rest}}}"#);
            WorkspaceState::from_text(&text).unwrap().versions
        };
        assert!(!read(""));
        assert!(!read(r#","versions":false"#));
        assert!(read(r#","versions":true"#));
    }

    #[test]
    fn a_state_without_settings_is_an_error() {
        assert_eq!(
            WorkspaceState::from_text(r#"{"available":{}}"#),
            Err(UNREADABLE.into())
        );
    }
}
