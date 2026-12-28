//! The project dot file `.asciidoc-editor.json`.
//!
//! Pure model: only std, serde and serde_json, so the service crate can share it.

use serde_json::{Map, Value};
use std::fmt;

/// Name of the project dot file, stored in the project folder.
pub const FILE_NAME: &str = ".asciidoc-editor.json";
/// The format version this build reads and writes.
pub const VERSION: u32 = 1;

const EXTENSIONS: [&str; 5] = ["adoc", "asc", "asciidoc", "ad", "txt"];

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectConfig {
    pub version: u32,
    pub document: String,
    pub templates: Vec<String>,
    pub writer_templates: Option<String>,
    /// The project's name, as versions show it.
    pub name: Option<String>,
    /// `versions.branch`: which line of the history the versions are on. The
    /// other fields of `versions` are kept in `extra`.
    pub versions_branch: Option<String>,
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConfigError {
    Syntax(String),
    Missing(&'static str),
    Outside(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Syntax(m) => write!(f, "{FILE_NAME} is not valid: {m}"),
            ConfigError::Missing(field) => {
                write!(f, "{FILE_NAME} is missing the \"{field}\" field")
            }
            ConfigError::Outside(field) => write!(
                f,
                "{FILE_NAME} has a \"{field}\" path that is not inside the project folder"
            ),
        }
    }
}

impl std::error::Error for ConfigError {}

impl ProjectConfig {
    pub fn new(document: String) -> Self {
        ProjectConfig {
            version: VERSION,
            document,
            templates: Vec::new(),
            writer_templates: None,
            name: None,
            versions_branch: None,
            extra: Map::new(),
        }
    }

    /// True when the file was written by a newer editor than this one.
    pub fn is_newer(&self) -> bool {
        self.version > VERSION
    }

    /// Pretty-printed JSON that keeps unknown fields and ends with a newline.
    pub fn to_json(&self) -> String {
        let mut map = self.extra.clone();
        map.insert("version".into(), Value::from(self.version));
        map.insert("document".into(), Value::from(self.document.clone()));
        map.insert(
            "templates".into(),
            Value::Array(self.templates.iter().cloned().map(Value::from).collect()),
        );
        match &self.writer_templates {
            Some(w) => {
                map.insert("writerTemplates".into(), Value::from(w.clone()));
            }
            None => {
                map.remove("writerTemplates");
            }
        }
        if let Some(name) = &self.name {
            map.insert("name".into(), Value::from(name.clone()));
        }
        if let Some(branch) = &self.versions_branch {
            let versions = map.entry("versions").or_insert(Value::Null);
            if !versions.is_object() {
                *versions = Value::Object(Map::new());
            }
            versions["branch"] = Value::from(branch.clone());
        }
        let mut text = serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_default();
        text.push('\n');
        text
    }
}

fn string_field(map: &Map<String, Value>, key: &'static str) -> Result<Option<String>, ConfigError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(ConfigError::Syntax(format!("\"{key}\" must be text"))),
    }
}

/// Removes `key` and returns it when it holds text.
fn take_text(map: &mut Map<String, Value>, key: &str) -> Option<String> {
    let text = map.get(key)?.as_str()?.to_owned();
    map.remove(key);
    Some(text)
}

/// Reads a project dot file. Every path must stay inside the project folder.
pub fn parse(text: &str) -> Result<ProjectConfig, ConfigError> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| ConfigError::Syntax(e.to_string()))?;
    let Value::Object(mut map) = value else {
        return Err(ConfigError::Syntax("expected a JSON object".into()));
    };
    let version = match map.remove("version") {
        None | Some(Value::Null) => return Err(ConfigError::Missing("version")),
        Some(Value::Number(n)) => {
            let big = n.as_u64().map(|v| v > u64::from(VERSION)).unwrap_or_else(|| {
                n.as_f64().map(|f| f > f64::from(VERSION)).unwrap_or(false)
            });
            if big {
                // A newer editor wrote this file and its shape may differ.
                // Skip validation so the caller can open it read-only.
                let version = n.as_u64().and_then(|v| u32::try_from(v).ok()).unwrap_or(u32::MAX);
                let document = match map.get("document") {
                    Some(Value::String(s)) => s.clone(),
                    _ => String::new(),
                };
                return Ok(ProjectConfig {
                    version,
                    document,
                    templates: Vec::new(),
                    writer_templates: None,
                    name: None,
                    versions_branch: None,
                    extra: map,
                });
            }
            n.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| ConfigError::Syntax("\"version\" must be a whole number".into()))?
        }
        Some(_) => {
            return Err(ConfigError::Syntax("\"version\" must be a whole number".into()))
        }
    };
    let document = match map.remove("document") {
        None | Some(Value::Null) => return Err(ConfigError::Missing("document")),
        Some(Value::String(s)) => s,
        Some(_) => return Err(ConfigError::Syntax("\"document\" must be text".into())),
    };
    if !safe_relative(&document) {
        return Err(ConfigError::Outside("document".into()));
    }
    if !is_document(&document) {
        return Err(ConfigError::Syntax(
            "\"document\" must be an AsciiDoc file".into(),
        ));
    }
    let mut templates = Vec::new();
    match map.remove("templates") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            for item in items {
                let Value::String(s) = item else {
                    return Err(ConfigError::Syntax(
                        "\"templates\" must be a list of text".into(),
                    ));
                };
                if !safe_relative(&s) {
                    return Err(ConfigError::Outside("templates".into()));
                }
                templates.push(s);
            }
        }
        Some(_) => {
            return Err(ConfigError::Syntax(
                "\"templates\" must be a list of text".into(),
            ))
        }
    }
    let writer_templates = string_field(&map, "writerTemplates")?;
    map.remove("writerTemplates");
    if let Some(w) = &writer_templates
        && !safe_relative(w)
    {
        return Err(ConfigError::Outside("writerTemplates".into()));
    }
    // Files with another kind of value under `name` or `versions.branch`
    // opened before these had a meaning, so such a value is only kept.
    let name = take_text(&mut map, "name");
    let mut versions_branch = None;
    match map.get_mut("versions") {
        None | Some(Value::Null) => {}
        Some(Value::Object(versions)) => {
            versions_branch = take_text(versions, "branch");
            if versions_branch.is_some() && versions.is_empty() {
                map.remove("versions");
            }
        }
        Some(_) => return Err(ConfigError::Syntax("\"versions\" must be an object".into())),
    }
    Ok(ProjectConfig {
        version,
        document,
        templates,
        writer_templates,
        name,
        versions_branch,
        extra: map,
    })
}

/// True for a non-empty path that stays inside the project folder:
/// no leading `/`, no `\`, no `:`, and no `.` or `..` segments.
pub fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && path.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

/// True when the path ends in a supported AsciiDoc extension (any case).
pub fn is_document(path: &str) -> bool {
    match path.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => {
            let ext = ext.to_lowercase();
            EXTENSIONS.contains(&ext.as_str())
        }
        _ => false,
    }
}

/// The only candidate, or `None` when there are none or several.
pub fn main_document(candidates: &[String]) -> Option<String> {
    match candidates {
        [only] => Some(only.clone()),
        _ => None,
    }
}

/// Where saved template copies go when a project has themes.
pub const WRITER_TEMPLATES: &str = ".editor-templates";

/// The folders theme discovery looks in, relative to the project root, for
/// the main document `document`: `_themes` and `themes` at the root, then
/// `themes` beside the document. Each is listed once.
pub fn theme_folders(document: &str) -> Vec<String> {
    let mut folders = vec!["_themes".to_owned(), "themes".to_owned()];
    if let Some((folder, _)) = document.rsplit_once('/') {
        let beside = format!("{folder}/themes");
        if !folders.contains(&beside) {
            folders.push(beside);
        }
    }
    folders
}

/// A new dot file for `document` that keeps what discovery finds now.
/// `exists` says which of the [`theme_folders`] are folders. With any, the
/// writer's template copies go to [`WRITER_TEMPLATES`]. A dot file turns
/// discovery off, so saving one must not lose the themes.
pub fn discovered(document: &str, exists: impl Fn(&str) -> bool) -> ProjectConfig {
    let mut config = ProjectConfig::new(document.to_owned());
    config.templates = theme_folders(document)
        .into_iter()
        .filter(|folder| exists(folder))
        .collect();
    if !config.templates.is_empty() {
        config.writer_templates = Some(WRITER_TEMPLATES.into());
    }
    config
}

/// The longest folder and document name stem made from a title, in characters.
pub const MAX_STEM: usize = 64;

/// Why a project title gives no folder and document name.
#[derive(Debug, Clone, PartialEq)]
pub enum StemError {
    /// The title has no letter or digit.
    Empty,
    /// The title has a line break or another control character, which would
    /// break the document's heading.
    Lines,
    /// The name is a Windows device name, such as `nul`.
    Reserved(String),
}

impl fmt::Display for StemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StemError::Empty => {
                write!(f, "Enter a project title with at least one letter or digit.")
            }
            StemError::Lines => write!(f, "Write the project title on one line."),
            StemError::Reserved(stem) => write!(
                f,
                "\u{201c}{stem}\u{201d} is a reserved name on Windows. Choose another title."
            ),
        }
    }
}

impl std::error::Error for StemError {}

/// A folder and document name for a project title: lowercase letters and
/// digits joined by `-`, at most [`MAX_STEM`] characters, and never a
/// Windows device name, so it can be created on every platform. The title,
/// trimmed, must also be one line with no control characters, since it
/// becomes the document's heading. The checks run in that order: empty,
/// one line, reserved.
pub fn project_stem(title: &str) -> Result<String, StemError> {
    let title = title.trim();
    let mut stem = String::new();
    let mut pending_dash = false;
    for c in title.to_lowercase().chars() {
        if c.is_alphanumeric() {
            if pending_dash && !stem.is_empty() {
                stem.push('-');
            }
            pending_dash = false;
            stem.push(c);
        } else {
            pending_dash = true;
        }
    }
    let stem: String = stem.chars().take(MAX_STEM).collect();
    let stem = stem.trim_end_matches('-').to_owned();
    if stem.is_empty() {
        Err(StemError::Empty)
    } else if title.chars().any(char::is_control) {
        Err(StemError::Lines)
    } else if reserved(&stem) {
        Err(StemError::Reserved(stem))
    } else {
        Ok(stem)
    }
}

/// Windows device names, which can't be used as file or folder names.
fn reserved(stem: &str) -> bool {
    let lower = stem.to_lowercase();
    matches!(lower.as_str(), "con" | "prn" | "aux" | "nul")
        || ["com", "lpt"].iter().any(|prefix| {
            lower
                .strip_prefix(prefix)
                .is_some_and(|n| n.chars().count() == 1 && "123456789\u{b9}\u{b2}\u{b3}".contains(n))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test] fn reads_a_full_config() {
        let c = parse(r#"{"version":1,"document":"docs/guide.adoc","templates":["pdf-themes"],"writerTemplates":".editor-templates","owner":"x"}"#).unwrap();
        assert_eq!((c.document.as_str(), c.templates.clone(), c.writer_templates.as_deref()), ("docs/guide.adoc", vec!["pdf-themes".to_string()], Some(".editor-templates")));
        assert!(c.to_json().contains(r#""owner": "x""#)); // unknown fields survive
    }
    #[test] fn templates_default_to_empty() { assert!(parse(r#"{"version":1,"document":"a.adoc"}"#).unwrap().templates.is_empty()); }
    #[test] fn version_and_document_are_required() {
        assert!(matches!(parse(r#"{"document":"a.adoc"}"#), Err(ConfigError::Missing("version"))));
        assert!(matches!(parse(r#"{"version":1}"#), Err(ConfigError::Missing("document"))));
    }
    #[test] fn newer_version_with_changed_shape_still_parses() {
        let c = parse(r#"{"version":2,"document":{"x":1}}"#).unwrap();
        assert!(c.is_newer());
    }
    #[test] fn huge_version_is_newer_not_an_error() {
        assert!(parse(r#"{"version":99999999999,"document":"a.adoc"}"#).unwrap().is_newer());
        assert!(parse(r#"{"version":1e30,"document":7}"#).unwrap().is_newer());
    }
    #[test] fn newer_versions_are_flagged() { assert!(parse(r#"{"version":2,"document":"a.adoc"}"#).unwrap().is_newer()); }
    #[test] fn rejects_paths_outside_the_root() {
        for bad in ["../a.adoc", "/a.adoc", "C:/a.adoc", "a\\b.adoc", "", "a/../../b.adoc"] {
            assert!(!safe_relative(bad), "{bad}");
            assert!(matches!(parse(&format!(r#"{{"version":1,"document":{bad:?}}}"#)), Err(ConfigError::Outside(_))), "{bad}");
        }
        assert!(matches!(parse(r#"{"version":1,"document":"a.adoc","templates":["../t"]}"#), Err(ConfigError::Outside(_))));
    }
    #[test] fn document_must_be_asciidoc() { assert!(parse(r#"{"version":1,"document":"a.pdf"}"#).is_err()); }
    #[test] fn round_trips() { let c = ProjectConfig::new("guides/x.asc".into()); assert_eq!(parse(&c.to_json()).unwrap(), c); }
    #[test] fn main_document_needs_exactly_one() {
        assert_eq!(main_document(&["a.adoc".into()]), Some("a.adoc".into()));
        assert_eq!(main_document(&[]), None);
        assert_eq!(main_document(&["a.adoc".into(), "b.asc".into()]), None);
    }
    #[test] fn recognizes_document_extensions() {
        for ok in ["a.adoc", "b.ASC", "c.asciidoc", "d.ad", "e.txt"] { assert!(is_document(ok)); }
        for no in ["a.md", "adoc", "a.adoc.bak"] { assert!(!is_document(no)); }
    }
    #[test] fn names_and_versions_are_kept() {
        let text = r#"{"version":1,"document":"b/main.asc","name":"Field guide","versions":{"branch":"main","sharedText":"ask"}}"#;
        let config = parse(text).unwrap();
        assert_eq!(config.name.as_deref(), Some("Field guide"));
        assert_eq!(config.versions_branch.as_deref(), Some("main"));
        assert!(config.to_json().contains(r#""sharedText": "ask""#));
        assert_eq!(parse(&config.to_json()).unwrap(), config);
        assert!(!ProjectConfig::new("a.adoc".into()).to_json().contains("versions"));
        assert!(parse(r#"{"version":1,"document":"a.adoc","versions":"main"}"#).is_err());
    }
    #[test] fn other_names_and_version_settings_stay_as_written() {
        // Files that opened before these fields had a meaning still open.
        for field in [r#""name":7"#, r#""name":null"#, r#""versions":null"#, r#""versions":{}"#, r#""versions":{"branch":["a"]}"#] {
            let config = parse(&format!(r#"{{"version":1,"document":"a.ad",{field}}}"#)).unwrap();
            assert_eq!((config.name.as_deref(), config.versions_branch.as_deref()), (None, None), "{field}");
            let written: Value = serde_json::from_str(&config.to_json()).unwrap();
            let original: Value = serde_json::from_str(&format!("{{{field}}}")).unwrap();
            for (key, value) in original.as_object().unwrap() {
                assert_eq!(written.get(key), Some(value), "{field}");
            }
        }
        let newer = parse(r#"{"version":2,"document":"a.adoc","name":"N","versions":"other"}"#).unwrap();
        assert!(newer.to_json().contains(r#""versions": "other""#) && newer.to_json().contains(r#""name": "N""#));
    }
    #[test] fn a_new_line_of_versions_is_written() {
        let mut config = ProjectConfig::new("notes/a.txt".into());
        config.name = Some("Notes".into());
        config.versions_branch = Some("main".into());
        assert_eq!(parse(&config.to_json()).unwrap(), config);
        config.versions_branch = None;
        assert!(!config.to_json().contains("versions"));
    }
    fn file_stem_for(title: &str) -> Option<String> { project_stem(title).ok() }
    #[test] fn file_stem_is_safe_for_any_title() {
        assert_eq!(file_stem_for("Field guide").as_deref(), Some("field-guide"));
        assert_eq!(file_stem_for("  Field  guide! ").as_deref(), Some("field-guide"));
        assert_eq!(file_stem_for("Å guide").as_deref(), Some("å-guide"));
        assert_eq!(file_stem_for("../evil").as_deref(), Some("evil"));
        assert_eq!(file_stem_for("   "), None);
        assert_eq!(file_stem_for("!!!"), None);
    }
    #[test] fn file_stem_refuses_windows_device_names() {
        for title in ["CON", "prn", "Aux", "nul", "com1", "COM9", "lpt1", "Lpt9", " nul! "] {
            assert_eq!(file_stem_for(title), None, "{title}");
            let stem = title.trim().trim_end_matches('!').to_lowercase();
            assert_eq!(project_stem(title), Err(StemError::Reserved(stem)), "{title}");
        }
        for title in ["console", "com10", "com0", "lpt", "nul file"] {
            assert!(file_stem_for(title).is_some(), "{title}");
        }
    }
    #[test] fn file_stem_is_at_most_64_characters() {
        let stem = file_stem_for(&format!("{} {}", "a".repeat(63), "b".repeat(20))).unwrap();
        assert_eq!(stem, "a".repeat(63)); // the trailing '-' is trimmed
        let stem = file_stem_for(&"å".repeat(80)).unwrap();
        assert_eq!(stem.chars().count(), 64);
    }
    #[test] fn titles_must_be_on_one_line() {
        // Every Unicode control character, as `char::is_control` sees them.
        for title in ["Two\nlines", "Next\u{85}line", "Tab\there", "Bell\u{7}", "C1\u{9f}end"] {
            assert_eq!(project_stem(title), Err(StemError::Lines), "{title:?}");
            assert_eq!(file_stem_for(title), None, "{title:?}");
        }
        // Surrounding white space is trimmed first, as `create` trims the title.
        assert_eq!(project_stem("\n Field guide \u{85}").as_deref(), Ok("field-guide"));
        // A title with nothing usable is empty before it is badly formed.
        assert_eq!(project_stem("\u{1}"), Err(StemError::Empty));
        // A reserved name with a control character is asked to be one line first.
        assert_eq!(project_stem("nul\u{1}"), Err(StemError::Lines));
        assert_eq!(StemError::Lines.to_string(), "Write the project title on one line.");
    }
    #[test] fn themes_are_looked_for_at_the_root_and_beside_the_document() {
        assert_eq!(theme_folders("guide.adoc"), ["_themes", "themes"]);
        assert_eq!(theme_folders("docs/manual/guide.asc"), ["_themes", "themes", "docs/manual/themes"]);
        assert_eq!(theme_folders("themes/guide.adoc"), ["_themes", "themes", "themes/themes"]);
    }
    #[test] fn a_discovered_config_keeps_the_theme_folders_found() {
        let found = ["themes", "docs/themes", "other"];
        let c = discovered("docs/guide.adoc", |folder| found.contains(&folder));
        assert_eq!((c.version, c.document.as_str()), (VERSION, "docs/guide.adoc"));
        assert_eq!(c.templates, ["themes", "docs/themes"]);
        assert_eq!(c.writer_templates.as_deref(), Some(".editor-templates"));
        // Without theme folders, nothing is added.
        let c = discovered("docs/guide.adoc", |_| false);
        assert_eq!(c, ProjectConfig::new("docs/guide.adoc".into()));
    }
    #[test] fn stem_errors_explain_themselves() {
        assert_eq!(project_stem("  "), Err(StemError::Empty));
        assert_eq!(StemError::Empty.to_string(), "Enter a project title with at least one letter or digit.");
        assert_eq!(StemError::Reserved("nul".into()).to_string(), "\u{201c}nul\u{201d} is a reserved name on Windows. Choose another title.");
    }
}
