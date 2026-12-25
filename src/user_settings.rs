//! The per-user settings file: language, appearance and the list of projects.
//!
//! Pure model: only std, serde and serde_json, so the service crate can share it.

use serde::{Deserialize, Serialize};

/// The format version this build reads and writes.
pub const VERSION: u32 = 1;

/// Where a project's files live.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Source {
    Folder { path: String },
    Browser { handle: String },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectEntry {
    pub id: String,
    pub name: String,
    pub source: Source,
    /// UTC RFC 3339 time of the last open.
    pub last_opened: String,
    #[serde(default)]
    pub document: Option<String>,
    #[serde(default)]
    pub trusted: bool,
}

/// The sizes the writer gave the editor's side panel by dragging its borders.
/// A size that was never changed, or was reset, is left out.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct SidePanel {
    /// In CSS pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// How much of the panel's height **Outline** takes, in percent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<f64>,
}

impl SidePanel {
    /// The styles set the real limits, which depend on the window. This only
    /// keeps nonsense out of the file.
    pub fn is_valid(&self) -> bool {
        self.width.is_none_or(|width| (0.0..=10_000.0).contains(&width))
            && self.outline.is_none_or(|share| (0.0..=100.0).contains(&share))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UserSettings {
    pub version: u32,
    /// `"en"` or `"sv"`. A file without it, edited by hand, gets `"en"`.
    #[serde(default = "default_language")]
    pub language: String,
    /// `"auto"`, `"light"` or `"dark"`. A file without it gets `"auto"`.
    #[serde(default = "default_appearance")]
    pub appearance: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_panel: Option<SidePanel>,
    #[serde(default)]
    pub projects: Vec<ProjectEntry>,
}

fn default_language() -> String {
    "en".into()
}

fn default_appearance() -> String {
    "auto".into()
}

impl Default for UserSettings {
    fn default() -> Self {
        UserSettings {
            version: VERSION,
            language: default_language(),
            appearance: default_appearance(),
            side_panel: None,
            projects: Vec::new(),
        }
    }
}

/// Reads a settings file. An error means the caller should move the file aside.
pub fn parse(text: &str) -> Result<UserSettings, String> {
    let settings: UserSettings =
        serde_json::from_str(text).map_err(|e| format!("settings file is not valid: {e}"))?;
    if settings.version > VERSION {
        return Err(format!(
            "settings file version {} is newer than {VERSION}",
            settings.version
        ));
    }
    Ok(settings)
}

impl UserSettings {
    /// Pretty-printed JSON that ends with a newline.
    pub fn to_json(&self) -> String {
        let mut out = serde_json::to_string_pretty(self).unwrap_or_default();
        out.push('\n');
        out
    }

    /// Records an open. An entry with the same source keeps its `id` and
    /// `trusted`; otherwise `entry` is added. The result goes to the front.
    pub fn touch(&mut self, entry: ProjectEntry, now: &str) {
        let mut entry = match self.projects.iter().position(|p| p.source == entry.source) {
            Some(i) => {
                let mut old = self.projects.remove(i);
                old.name = entry.name;
                old.document = entry.document;
                old
            }
            None => entry,
        };
        entry.last_opened = now.to_string();
        self.projects.insert(0, entry);
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.projects.len();
        self.projects.retain(|p| p.id != id);
        self.projects.len() != before
    }

    pub fn find(&self, id: &str) -> Option<&ProjectEntry> {
        self.projects.iter().find(|p| p.id == id)
    }

    pub fn find_source(&self, source: &Source) -> Option<&ProjectEntry> {
        self.projects.iter().find(|p| &p.source == source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, path: &str) -> ProjectEntry {
        ProjectEntry {
            id: id.into(),
            name: "N".into(),
            source: Source::Folder { path: path.into() },
            last_opened: String::new(),
            document: None,
            trusted: false,
        }
    }

    #[test]
    fn defaults() {
        let s = UserSettings::default();
        assert_eq!((s.language.as_str(), s.appearance.as_str(), s.projects.len()), ("en", "auto", 0));
    }

    #[test]
    fn corrupt_settings_fall_back_to_defaults() {
        assert!(parse("{not json").is_err());
        assert!(parse(r#"{"version":9}"#).is_err());
    }

    #[test]
    fn a_missing_preference_keeps_the_projects() {
        // A hand-edited file without one of the preferences still lists its projects.
        let text = r#"{"version":1,"appearance":"dark","projects":[
            {"id":"a","name":"N","source":{"kind":"folder","path":"/p/a"},"lastOpened":"t"}]}"#;
        let s = parse(text).unwrap();
        assert_eq!(
            (s.language.as_str(), s.appearance.as_str(), s.projects.len()),
            ("en", "dark", 1)
        );
        let s = parse(r#"{"version":1,"language":"sv"}"#).unwrap();
        assert_eq!((s.language.as_str(), s.appearance.as_str()), ("sv", "auto"));
    }

    #[test]
    fn touch_adds_then_moves_to_front() {
        let mut s = UserSettings::default();
        s.touch(entry("a", "/p/a"), "2026-12-01T00:00:00Z");
        s.touch(entry("b", "/p/b"), "2026-12-02T00:00:00Z");
        s.touch(entry("a2", "/p/a"), "2026-12-03T00:00:00Z");
        assert_eq!(s.projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(s.projects[0].last_opened, "2026-12-03T00:00:00Z");
    }

    #[test]
    fn remove_only_drops_the_entry() {
        let mut s = UserSettings::default();
        s.touch(entry("a", "/p/a"), "t");
        assert!(s.remove("a"));
        assert!(!s.remove("a"));
    }

    #[test]
    fn json_uses_the_spec_shape() {
        let mut s = UserSettings::default();
        s.touch(entry("a", "/p/a"), "t");
        let v: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
        assert_eq!(v["projects"][0]["source"], serde_json::json!({"kind": "folder", "path": "/p/a"}));
        assert_eq!(v["projects"][0]["lastOpened"], "t");
    }
}
