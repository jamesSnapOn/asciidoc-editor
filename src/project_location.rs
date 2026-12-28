//! Where a new document goes in the project: a file name and a folder. The
//! folder can be typed, so that a new one can be made, or chosen from the
//! project.
use leptos::prelude::*;

use crate::{
    i18n::tr, include_panel::ProjectAssetPicker, project::ProjectFileKind, project_config,
};

/// The folder part of a project path, or an empty string for the root.
pub(crate) fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// A project path for an address, with its separators left as they are.
pub(crate) fn encoded(path: &str) -> String {
    let parts = path.split('/').map(js_sys::encode_uri_component);
    parts.map(String::from).collect::<Vec<_>>().join("/")
}

/// A typed folder without the separators around it. The project service
/// checks the rest, because it knows which names it can show.
pub(crate) fn folder(typed: &str) -> String {
    typed
        .replace('\\', "/")
        .split('/')
        .map(str::trim)
        .filter(|part| !matches!(*part, "" | "."))
        .collect::<Vec<_>>()
        .join("/")
}

/// The project path for these fields. A name without a document extension
/// gets `.adoc`.
pub(crate) fn document_path(folder: &str, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']) {
        return Err("Enter a file name, such as guide.adoc. Put the folder in Folder in project.".into());
    }
    let extension = if project_config::is_document(name) {
        ""
    } else {
        ".adoc"
    };
    let folder = self::folder(folder);
    let separator = if folder.is_empty() { "" } else { "/" };
    Ok(format!("{folder}{separator}{name}{extension}"))
}

/// A folder of the project, typed or browsed for. Empty means the root.
#[component]
pub(crate) fn ProjectFolderField(
    owner: String,
    label: &'static str,
    folder: RwSignal<String>,
    #[prop(default = ProjectFileKind::Document)] kind: ProjectFileKind,
    /// Runs when the writer types or chooses another folder.
    #[prop(default = Callback::new(|()| ()))]
    changed: Callback<()>,
) -> impl IntoView {
    view! {
        <label class="project-folder">{tr(label)}
            <input type="text" prop:value=folder placeholder=tr("Project root") spellcheck="false"
                on:input=move |event| {
                    folder.set(event_target_value(&event));
                    changed.run(());
                } />
            <small>{tr("A folder that doesn’t exist yet is created.")}</small>
        </label>
        <ProjectAssetPicker owner label="Browse project folders…" kind folders_only=true
            choose=Callback::new(move |path| {
                folder.set(path);
                changed.run(());
            }) />
    }
}

#[component]
pub(crate) fn ProjectLocationFields(
    owner: String,
    name: RwSignal<String>,
    folder: RwSignal<String>,
    /// Set once the writer types a name, so that a title no longer replaces it.
    named: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <label>{tr("File name")}
            <input type="text" prop:value=name spellcheck="false" on:input=move |event| {
                name.set(event_target_value(&event));
                named.set(true);
            } />
        </label>
        <ProjectFolderField owner label="Folder in project" folder />
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_a_name_and_a_folder_into_a_project_path() {
        for (folder, name, path) in [
            ("", "guide.adoc", "guide.adoc"),
            ("", " guide ", "guide.adoc"),
            ("/parts//one/", "Version 2.1", "parts/one/Version 2.1.adoc"),
            ("parts\\one", "notes.TXT", "parts/one/notes.TXT"),
            (" . ", "a.asc", "a.asc"),
        ] {
            assert_eq!(document_path(folder, name).as_deref(), Ok(path));
        }
        for name in ["", "  ", "../a.adoc", "a/b.adoc", ".hidden.adoc"] {
            assert!(document_path("parts", name).is_err(), "{name}");
        }
        assert_eq!(folder_of("parts/one.adoc"), "parts");
        assert_eq!(folder_of("one.adoc"), "");
    }
}
