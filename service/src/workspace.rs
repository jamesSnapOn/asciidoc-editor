//! What the launcher does with folders and the settings file: inspect a folder,
//! create a project, write the dot file, and load and save the user settings.
use crate::{
    config, files,
    project_config::{self, FILE_NAME, ProjectConfig},
    user_settings::{self, UserSettings},
};
use anyhow::{Context, ensure};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// Name the launcher gives an unreadable settings file when it moves it aside.
pub const INVALID_SETTINGS: &str = "settings.invalid.json";
/// How many folder entries `inspect` looks at before it stops, so choosing a
/// very large folder can't stall the launcher.
const MAX_ENTRIES: usize = 50_000;

/// What a chosen folder contains.
pub struct FolderInfo {
    /// The dot file, when the folder has one. `Err` holds a message naming the file.
    pub config: Option<Result<ProjectConfig, String>>,
    /// Relative paths of the folder's AsciiDoc documents, using `/`, sorted.
    pub candidates: Vec<String>,
}

/// Reads the dot file and lists the AsciiDoc documents under `root`. Like the
/// project file browser, it skips names that start with `.` and links.
pub fn inspect(root: &Path) -> FolderInfo {
    let config = config::read_dot_file(root)
        .map_err(|e| format!("{e:#}"))
        .transpose();
    let (mut candidates, _) = walk(root);
    candidates.retain(|path| files::draft(path.rsplit('/').next().unwrap_or_default()));
    candidates.sort();
    FolderInfo { config, candidates }
}

/// The relative paths of the files under `root`, without names that start with
/// `.` and links. False when there can be more: it only looks at so many, and
/// not every folder can be opened.
pub(crate) fn walk(root: &Path) -> (Vec<String>, bool) {
    let mut found = Vec::new();
    let mut pending = vec![String::new()];
    let mut seen = 0;
    let mut complete = true;
    while let Some(folder) = pending.pop() {
        let Ok(entries) = fs::read_dir(root.join(&folder)) else {
            complete = false;
            continue;
        };
        for child in entries.flatten() {
            seen += 1;
            if seen > MAX_ENTRIES {
                return (found, false);
            }
            let Ok(name) = child.file_name().into_string() else {
                continue;
            };
            if !files::valid(&name) || files::linked(&child.path()) {
                continue;
            }
            let path = if folder.is_empty() {
                name.clone()
            } else {
                format!("{folder}/{name}")
            };
            match child.file_type() {
                Ok(t) if t.is_dir() => pending.push(path),
                Ok(t) if t.is_file() => found.push(path),
                _ => {}
            }
        }
    }
    (found, complete)
}

/// Makes `parent/<stem>/<stem>.adoc`, whose level-0 heading is the title, and
/// the dot file that names it. An existing empty folder is used; a folder with
/// files in it is refused, so nothing is ever overwritten.
pub fn create(parent: &Path, title: &str) -> anyhow::Result<(PathBuf, ProjectConfig)> {
    let title = title.trim();
    // Also refuses a title that is not one line: it becomes the heading.
    let stem = stem_for(title)?;
    let root = parent.join(&stem);
    match fs::symlink_metadata(&root) {
        Ok(meta) => ensure!(
            meta.is_dir() && !files::linked(&root) && fs::read_dir(&root)?.next().is_none(),
            "“{stem}” already exists in that folder and isn't an empty folder. \
             Open it as a project, or choose another title."
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&root).with_context(|| format!("Cannot create the folder “{stem}”"))?
        }
        Err(e) => return Err(e).context("Cannot use the chosen folder"),
    }
    let document = format!("{stem}.adoc");
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(&document))
        .and_then(|mut file| file.write_all(format!("= {title}\n").as_bytes()))
        .with_context(|| format!("Cannot create the document {document}"))?;
    let config = ProjectConfig::new(document);
    write_config(&root, &config)?;
    Ok((dunce::canonicalize(&root)?, config))
}

/// A folder and file name for a title: safe on Windows and at most 64
/// characters. The rule lives in `project_config`, shared with the browser.
fn stem_for(title: &str) -> anyhow::Result<String> {
    project_config::project_stem(title).map_err(|e| anyhow::anyhow!(e))
}

/// Replaces the dot file in one step. A dot file from a newer editor is never written.
pub fn write_config(root: &Path, config: &ProjectConfig) -> anyhow::Result<()> {
    ensure!(
        !config.is_newer(),
        "{FILE_NAME} was written by a newer editor, so it is left unchanged"
    );
    replace(&root.join(FILE_NAME), config.to_json().as_bytes())
        .with_context(|| format!("Cannot save {FILE_NAME}"))
}

/// Why a change to the settings is refused: the file can't be read, and it
/// is still in place, so saving would overwrite it.
pub const UNREADABLE_SETTINGS: &str =
    "The settings file cannot be read or moved aside, so it was left unchanged.";

/// The settings file. A missing file gives defaults. An unreadable, invalid or
/// newer file is renamed to `settings.invalid.json` beside it, and defaults are
/// returned, so the file is never overwritten.
pub fn load_settings(path: &Path) -> UserSettings {
    settings_to_change(path).unwrap_or_default()
}

/// The settings, read as [`load_settings`] reads them, before a change is
/// saved. When an unreadable file can't be moved aside, the answer is
/// [`UNREADABLE_SETTINGS`]: saving would overwrite that file.
pub fn settings_to_change(path: &Path) -> Result<UserSettings, String> {
    let parsed = match fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(UserSettings::default()),
        Err(e) => Err(e.to_string()),
        Ok(text) => user_settings::parse(&text),
    };
    parsed.or_else(|message| {
        let aside = path.with_file_name(INVALID_SETTINGS);
        match fs::rename(path, &aside) {
            Ok(()) => {
                eprintln!(
                    "The settings file was moved to {}: {message}",
                    aside.display()
                );
                Ok(UserSettings::default())
            }
            Err(e) => {
                eprintln!("The settings file cannot be read or moved aside: {message}; {e}");
                Err(UNREADABLE_SETTINGS.to_owned())
            }
        }
    })
}

/// Replaces the settings file in one step: write a temporary file beside it, then rename.
pub fn save_settings(path: &Path, settings: &UserSettings) -> anyhow::Result<()> {
    replace(path, settings.to_json().as_bytes())
}

pub(crate) fn replace(file: &Path, data: &[u8]) -> anyhow::Result<()> {
    let file = std::path::absolute(file)?;
    let dir = file.parent().context("Invalid file path")?;
    fs::create_dir_all(dir)?;
    let mut out = files::temporary(dir)?;
    out.write_all(data)?;
    out.as_file().sync_all()?;
    out.persist(&file)?;
    Ok(())
}

/// The current UTC time in RFC 3339, to the second.
pub fn now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (year, month, day) = civil(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// The proleptic Gregorian date of a day count since 1970-01-01.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        yoe + era * 400 + i64::from(month <= 2),
        month as u32,
        day as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config,
        project_config::{self, FILE_NAME},
    };
    use std::fs;

    #[test]
    fn inspect_lists_documents_sorted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for folder in ["parts/b", "parts/a", ".hidden", "pictures"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        for file in [
            "zeta.ADOC",
            "parts/b/two.asc",
            "parts/a/one.asciidoc",
            "notes.txt",
            "short.ad",
            ".hidden/secret.adoc",
            ".draft.adoc",
            "pictures/photo.png",
            "readme.md",
        ] {
            fs::write(root.join(file), "= T\n").unwrap();
        }
        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            fs::write(outside.path().join("linked.adoc"), "= L\n").unwrap();
            std::os::unix::fs::symlink(outside.path(), root.join("elsewhere")).unwrap();
            std::os::unix::fs::symlink(outside.path().join("linked.adoc"), root.join("link.adoc"))
                .unwrap();
        }
        let info = inspect(root);
        assert!(info.config.is_none());
        assert_eq!(
            info.candidates,
            [
                "notes.txt",
                "parts/a/one.asciidoc",
                "parts/b/two.asc",
                "short.ad",
                "zeta.ADOC"
            ]
        );
    }

    #[test]
    fn inspect_reads_dot_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("book")).unwrap();
        fs::write(root.join("book/main.adoc"), "= Book\n").unwrap();
        fs::write(
            root.join(FILE_NAME),
            r#"{"version":1,"document":"book/main.adoc"}"#,
        )
        .unwrap();
        let info = inspect(root);
        assert_eq!(info.config.unwrap().unwrap().document, "book/main.adoc");
        assert_eq!(info.candidates, ["book/main.adoc"]);

        fs::write(root.join(FILE_NAME), "{not json").unwrap();
        let message = inspect(root).config.unwrap().unwrap_err();
        assert!(message.contains(FILE_NAME), "{message}");
    }

    #[test]
    fn create_makes_folder_document_and_dot_file() {
        let dir = tempfile::tempdir().unwrap();
        let (root, config) = create(dir.path(), "Field guide").unwrap();
        assert_eq!(root.file_name().unwrap(), "field-guide");
        assert_eq!(config.document, "field-guide.adoc");
        let text = fs::read_to_string(dir.path().join("field-guide/field-guide.adoc")).unwrap();
        assert!(text.starts_with("= Field guide"), "{text}");
        let saved =
            project_config::parse(&fs::read_to_string(root.join(FILE_NAME)).unwrap()).unwrap();
        assert_eq!(saved, config);
        assert_eq!(inspect(&root).candidates, ["field-guide.adoc"]);
    }

    #[test]
    fn create_uses_an_existing_empty_folder() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("notes")).unwrap();
        let (root, _) = create(dir.path(), "Notes").unwrap();
        assert!(root.join("notes.adoc").is_file());
    }

    #[test]
    fn create_refuses_non_empty_folder() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("field-guide")).unwrap();
        fs::write(dir.path().join("field-guide/keep.txt"), "mine").unwrap();
        assert!(create(dir.path(), "Field guide").is_err());
        assert_eq!(
            fs::read_dir(dir.path().join("field-guide"))
                .unwrap()
                .count(),
            1
        );
        fs::write(dir.path().join("plain"), "a file").unwrap();
        assert!(create(dir.path(), "Plain").is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join("plain")).unwrap(),
            "a file"
        );
    }

    #[test]
    fn create_refuses_empty_title() {
        let dir = tempfile::tempdir().unwrap();
        for title in ["", "   ", "!!!", "../.."] {
            assert!(create(dir.path(), title).is_err(), "{title:?}");
        }
        assert!(create(dir.path(), "Two\nlines").is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn create_refuses_reserved_device_names() {
        let dir = tempfile::tempdir().unwrap();
        for title in ["CON", "prn", "Aux", "nul", "com1", "COM9", "lpt1", "Lpt9"] {
            let error = create(dir.path(), title).unwrap_err().to_string();
            assert!(error.contains("reserved"), "{title}: {error}");
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        assert!(create(dir.path(), "Console").is_ok());
        assert!(create(dir.path(), "com10").is_ok());
    }

    #[test]
    fn create_caps_long_stems() {
        let dir = tempfile::tempdir().unwrap();
        // 63 letters, then a space: the 64-character cut ends in "-", which is trimmed.
        let title = format!("{} {}", "a".repeat(63), "b".repeat(20));
        let (root, config) = create(dir.path(), &title).unwrap();
        let stem = "a".repeat(63);
        assert_eq!(root.file_name().unwrap().to_str().unwrap(), stem);
        assert_eq!(config.document, format!("{stem}.adoc"));
        let (root, _) = create(dir.path(), &"å".repeat(100)).unwrap();
        assert_eq!(
            root.file_name().unwrap().to_str().unwrap().chars().count(),
            64
        );
    }

    #[test]
    fn write_config_replaces_the_dot_file() {
        let dir = tempfile::tempdir().unwrap();
        write_config(dir.path(), &ProjectConfig::new("a.adoc".into())).unwrap();
        write_config(dir.path(), &ProjectConfig::new("b/c.asc".into())).unwrap();
        let text = fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert_eq!(project_config::parse(&text).unwrap().document, "b/c.asc");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn corrupt_settings_are_moved_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(load_settings(&path), UserSettings::default());
        assert!(!path.exists());
        fs::write(&path, "{not json").unwrap();
        assert_eq!(load_settings(&path), UserSettings::default());
        assert!(!path.exists());
        assert_eq!(
            fs::read_to_string(dir.path().join("settings.invalid.json")).unwrap(),
            "{not json"
        );
        let settings = UserSettings {
            language: "sv".into(),
            ..UserSettings::default()
        };
        save_settings(&path, &settings).unwrap();
        assert_eq!(load_settings(&path), settings);
        fs::write(
            &path,
            r#"{"version":9,"language":"en","appearance":"auto"}"#,
        )
        .unwrap();
        assert_eq!(load_settings(&path), UserSettings::default());
        assert!(
            fs::read_to_string(dir.path().join("settings.invalid.json"))
                .unwrap()
                .contains("\"version\":9")
        );
    }

    #[test]
    fn unreadable_settings_that_stay_in_place_are_never_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, "{not json").unwrap();
        // A folder in the way: the file can't be moved aside.
        fs::create_dir_all(dir.path().join(INVALID_SETTINGS).join("kept")).unwrap();
        assert_eq!(load_settings(&path), UserSettings::default());
        let error = settings_to_change(&path).unwrap_err();
        assert_eq!(error, UNREADABLE_SETTINGS);
        assert!(translated(&error), "Add to assets/sv.tsv: {error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "{not json");
        // A missing or readable file can be changed.
        fs::remove_file(&path).unwrap();
        assert_eq!(settings_to_change(&path), Ok(UserSettings::default()));
    }

    /// True when `assets/sv.tsv` translates `message`, exactly or through a
    /// key with `{}` placeholders, the way the editor's `i18n.rs` matches.
    fn translated(message: &str) -> bool {
        include_str!("../../assets/sv.tsv").lines().any(|line| {
            let key = line.split_once('\t').map_or(line, |(key, _)| key);
            let parts: Vec<_> = key.split("{}").collect();
            match parts.as_slice() {
                [exact] => *exact == message,
                [before, after] => message
                    .strip_prefix(before)
                    .is_some_and(|rest| rest.ends_with(after)),
                [before, between, after] => message
                    .strip_prefix(before)
                    .and_then(|rest| rest.strip_suffix(after))
                    .is_some_and(|rest| rest.contains(between)),
                _ => false,
            }
        })
    }

    #[test]
    fn messages_have_swedish_entries() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("taken")).unwrap();
        fs::write(root.join("taken/keep.txt"), "mine").unwrap();
        fs::write(root.join("plain.txt"), "a file").unwrap();
        fs::create_dir(root.join("folder.adoc")).unwrap();
        fs::write(root.join("notes.md"), "# Notes\n").unwrap();
        let mut messages = Vec::new();
        for (parent, title) in [
            (root.to_owned(), "Two\nlines"),
            (root.to_owned(), "!!!"),
            (root.to_owned(), "NUL"),
            (root.to_owned(), "Taken"),
            (root.join("missing"), "Guide"),
            #[cfg(unix)]
            (root.join("plain.txt"), "Guide"),
        ] {
            messages.push(format!("{:#}", create(&parent, title).unwrap_err()));
        }
        let newer = project_config::parse(r#"{"version":2,"document":"a.adoc"}"#).unwrap();
        messages.push(format!("{:#}", write_config(root, &newer).unwrap_err()));
        #[cfg(unix)]
        messages.push(format!(
            "{:#}",
            write_config(
                &root.join("plain.txt"),
                &ProjectConfig::new("a.adoc".into())
            )
            .unwrap_err()
        ));
        for document in ["../a.adoc", "gone.adoc"] {
            let dot = ProjectConfig::new(document.into());
            messages.push(format!(
                "{:#}",
                config::main_document(root, &dot).unwrap_err()
            ));
        }
        for file in ["notes.md", "folder.adoc", "missing.adoc"] {
            let error = crate::Config::for_file(root, &root.join(file), None).unwrap_err();
            messages.push(format!("{error:#}"));
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("plain.txt"), root.join("link.adoc")).unwrap();
            let error = crate::Config::for_file(root, &root.join("link.adoc"), None).unwrap_err();
            messages.push(format!("{error:#}"));
        }
        messages.extend(dot_file_messages(root));
        let untranslated: Vec<_> = messages.iter().filter(|m| !translated(m)).collect();
        assert!(
            untranslated.is_empty(),
            "Add to assets/sv.tsv: {untranslated:#?}"
        );
    }

    /// Each refusal a project's dot file can cause, as the writer sees it.
    fn dot_file_messages(root: &Path) -> Vec<String> {
        let mut messages = Vec::new();
        let folder = |name: &str, dot: &[u8]| {
            let folder = root.join(name);
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("guide.adoc"), "= Guide\n").unwrap();
            fs::write(folder.join(FILE_NAME), dot).unwrap();
            dunce::canonicalize(folder).unwrap()
        };
        for (name, dot) in [
            ("broken", &b"{not json"[..]),
            ("unnamed", br#"{"version":1}"#),
            ("escaping", br#"{"version":1,"document":"../guide.adoc"}"#),
            ("latin1", b"{\"version\":1,\"document\":\"caf\xe9.adoc\"}"),
        ] {
            let error = config::read_dot_file(&folder(name, dot)).unwrap_err();
            messages.push(format!("{error:#}"));
        }
        let held = root.join("held");
        fs::create_dir_all(held.join(FILE_NAME)).unwrap();
        let error = config::read_dot_file(&held).unwrap_err();
        messages.push(format!("{error:#}"));
        #[cfg(unix)]
        {
            // A dot file whose folder is a file can't be read at all.
            let error = config::read_dot_file(&root.join("plain.txt")).unwrap_err();
            messages.push(format!("{error:#}"));
        }
        let listed = folder("listed", br#"{"version":1,"document":"guide.adoc"}"#);
        for (templates, writer) in [(vec!["styles"], None), (vec![], Some("../copies"))] {
            let mut dot = ProjectConfig::new("guide.adoc".into());
            dot.templates = templates.into_iter().map(str::to_owned).collect();
            dot.writer_templates = writer.map(str::to_owned);
            let error = config::dot_templates(&listed, &dot).unwrap_err();
            messages.push(format!("{error:#}"));
        }
        messages
    }

    #[test]
    fn now_is_utc_rfc3339() {
        let now = now();
        let pattern = regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$").unwrap();
        assert!(pattern.is_match(&now), "{now}");
        assert!(now.as_str() > "2026-01-01");
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(19_723), (2024, 1, 1));
        assert_eq!(civil(19_782), (2024, 2, 29));
        assert_eq!(civil(20_804), (2026, 12, 17));
    }
}
