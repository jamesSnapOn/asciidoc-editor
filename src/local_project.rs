//! Desktop project adapter. Only this module knows how a local project
//! advertises itself, routes file operations or bootstraps the desktop app.
use js_sys::{Object, Reflect};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{collections::BTreeMap, rc::Rc};
use wasm_bindgen::{JsCast, JsValue};

use crate::{
    Editor, MountTarget, bool_option,
    http::*,
    pdf_preview,
    project::*,
    project_adapter::{entries, required, resource},
    user_settings,
    versions::{Page, Restored, Status, Uses, Version, Versions},
};

const ENDPOINT: &str = "/api/project";
const PROJECT_FILE_ENDPOINT: &str = "/api/project-file";
const PROJECT_IMPORT_ENDPOINT: &str = "/api/project-import";
const PROJECT_FILES_ENDPOINT: &str = "/api/project-files";
const PROJECT_RESOURCE_ENDPOINT: &str = "/api/project-resource";
const VERSIONS_ENDPOINT: &str = "/api/versions";
/// The files of a version, for the addresses in a page.
const VERSION_FILES: &str = "/_ade-version/";
/// A page or link that names no project, folder document or file.
const NO_DOCUMENT: &str = "This page does not name a document to open.";

struct Local {
    endpoint: &'static str,
}

fn session(
    data: &JsValue,
    endpoint: &'static str,
    initial_anchor: Option<String>,
) -> Result<Project, String> {
    let adapter = Rc::new(Local { endpoint });
    let writable = bool_option(data, "projectEditing") == Some(true);
    let revision = writable
        .then(|| property(data, "revision").or_else(|| property(data, "projectRevision")))
        .flatten()
        .filter(|value| !value.trim().is_empty());
    let browse = bool_option(data, "projectBrowsing") == Some(true);
    let creating = writable && bool_option(data, "projectCreating") == Some(true);
    Ok(Project {
        document: required(data, "document")?,
        revision,
        name: property(data, "projectName").unwrap_or_else(|| "Project".into()),
        browse_documents: browse,
        browse_includes: writable,
        compose_on_open: bool_option(data, "composeOnOpen") == Some(true),
        assets_root: Some(property(data, "assetsRoot").unwrap_or_else(|| "/_ade-project/".into())),
        initial_anchor,
        resources: Resources {
            reader: adapter.clone(),
            catalog: Some(adapter.clone()),
            navigation: Some(adapter.clone()),
            writer: writable.then(|| adapter.clone() as Rc<dyn Writer>),
            creator: creating.then(|| adapter.clone() as Rc<dyn Creator>),
            importer: creating.then(|| adapter.clone() as Rc<dyn Importer>),
            versions: (bool_option(data, "projectVersions") == Some(true))
                .then_some(adapter as Rc<dyn Versions>),
        },
    })
}

// Older embeddings supplied local project flags in pdfPreview.
pub(super) fn legacy_session(options: &JsValue) -> Result<Option<Project>, JsValue> {
    let Ok(data) = Reflect::get(options, &"pdfPreview".into()) else {
        return Ok(None);
    };
    if bool_option(&data, "projectEditing") != Some(true)
        && bool_option(&data, "projectComposition") != Some(true)
    {
        return Ok(None);
    }
    Ok(Some(session(
        &data,
        pdf_preview::ENDPOINT,
        property(&data, "initialAnchor"),
    )?))
}

/// This error appears before the editor can mount its reactive controls.
pub fn startup_error(reason: &str) -> String {
    let message = "Could not open the editor. {}";
    if crate::preferences::saved_swedish() {
        crate::i18n::lookup(message).replace("{}", crate::i18n::lookup(reason))
    } else {
        message.replace("{}", reason)
    }
}

/// A static page never probes for a backend. The local host includes the
/// marker on its index page. Old servers only support the explicit query.
pub async fn mount_page(target: &MountTarget) -> Result<Editor, JsValue> {
    let href = web_sys::window()
        .ok_or("Missing browser window")?
        .location()
        .href()?;
    mount_workspace_tab(target, href, None, None, false).await
}

/// Each desktop tab owns a normal editor mount in the same WASM runtime.
/// The route is supplied by the workspace, never by rewriting the window URL.
#[wasm_bindgen::prelude::wasm_bindgen(js_name = mountWorkspaceTab)]
pub async fn mount_workspace_tab(
    target: &MountTarget,
    href: String,
    filename: Option<String>,
    source: Option<String>,
    new_document: bool,
) -> Result<Editor, JsValue> {
    let window = web_sys::window().ok_or("Could not find the browser window.")?;
    let page = window.document().ok_or("Could not find the editor page.")?;
    let marked = page
        .query_selector(r#"meta[name="asciidoc-project"][content="/api/project"]"#)?
        .is_some();
    let location = web_sys::Url::new(&href)?;
    let query = location.search();
    let params = query.trim_start_matches('?').split('&');
    let legacy = params
        .clone()
        .any(|p| p.split('=').next() == Some("pdf-preview"));
    let options = Object::new();
    let set = |key: &str, value: &JsValue| Reflect::set(&options, &key.into(), value);
    set("theme", &"auto".into())?;
    if let (Some(name), Some(text)) = (filename, source) {
        set("initialFilename", &name.into())?;
        set("value", &text.into())?;
        set("newDocument", &new_document.into())?;
        if !marked && !legacy {
            return crate::mount_desktop(target, options.unchecked_into()).await;
        }
    }
    // There is no untitled draft: without a project or a folder document,
    // the page shows the start screen instead (`workspace-tabs.js`).
    if !marked && !legacy {
        return match crate::browser_folder::options(&href).await? {
            Some(folder) => crate::mount_desktop(target, folder.unchecked_into()).await,
            None => Err(NO_DOCUMENT.into()),
        };
    }

    let endpoint = if marked {
        ENDPOINT
    } else {
        pdf_preview::ENDPOINT
    };
    let selection = params
        .filter(|p| matches!(p.split('=').next(), Some("from" | "include")))
        .collect::<Vec<_>>()
        .join("&");
    let data = open(endpoint, &selection).await?;
    if bool_option(&data, "nativeMenu") == Some(true)
        && let Some(body) = page.body()
    {
        body.set_attribute("data-ade-native-menu", "")?;
    }
    let anchor = location
        .hash()
        .strip_prefix('#')
        .filter(|hash| !hash.is_empty())
        .and_then(|hash| js_sys::decode_uri_component(hash).ok()?.as_string());
    let project = session(&data, endpoint, anchor)?;
    let loose = crate::raw_string(&options, "initialFilename").is_some();
    if !loose && project.revision.is_none() {
        // Keep existing browser drafts when upgrading the local server.
        let key = format!("asciidoc-editor.pdf-preview.{}", required(&data, "id")?);
        if let Some(id) = property(&data, "draftId") {
            set("autosave", &format!("asciidoc-editor.project.{id}").into())?;
            set("legacyAutosave", &key.into())?;
        } else {
            set("autosave", &key.into())?;
        }
    }
    if !loose {
        set("value", &required(&data, "source")?.into())?;
    }
    if let Some(base) = property(&data, "baseUrl") {
        set("baseUrl", &base.into())?;
    }
    if bool_option(&data, "pdfPreview").unwrap_or(!marked) {
        Reflect::set(&data, &"endpoint".into(), &pdf_preview::ENDPOINT.into())?;
        if marked && !selection.is_empty() && project.revision.is_none() {
            Reflect::set(
                &data,
                &"projectDocument".into(),
                &project.document.as_str().into(),
            )?;
        }
        set("pdfPreview", &data)?;
    }
    crate::mount_desktop_project(target, options.into(), Some(project)).await
}

async fn open(endpoint: &str, selection: &str) -> Result<JsValue, String> {
    let mut url = endpoint.to_string();
    if !selection.is_empty() {
        url.push('?');
        url.push_str(selection);
    }
    let response = fetch(&url, &request()).await?;
    json(&response)
        .await
        .map_err(|_| "Could not read the project document.".into())
}

impl Reader for Local {
    fn read<'a>(&'a self, owner: &'a str, target: &'a str) -> Reply<'a, IncludedResource> {
        Box::pin(async move {
            let target = target.trim();
            let selection = include_selection(owner, target)
                .ok_or("Could not read the included project file.")?;
            let document = is_project_draft(target);
            let endpoint = if document {
                self.endpoint
            } else {
                PROJECT_RESOURCE_ENDPOINT
            };
            let data = open(endpoint, &selection).await?;
            let mut file = resource(&data)?;
            if !document || bool_option(&data, "projectEditing") != Some(true) {
                file.revision = None;
            }
            Ok(file)
        })
    }
}

impl Catalog for Local {
    fn list<'a>(
        &'a self,
        owner: &'a str,
        folder: &'a str,
        kind: ProjectFileKind,
    ) -> Reply<'a, Vec<ProjectFileChoice>> {
        Box::pin(async move {
            const UNREADABLE: &str = "Could not read the project folder.";
            let owner = js_sys::encode_uri_component(owner)
                .as_string()
                .ok_or(UNREADABLE)?;
            let folder = js_sys::encode_uri_component(folder)
                .as_string()
                .ok_or(UNREADABLE)?;
            let mode = match kind {
                ProjectFileKind::Open => "&documents=true",
                ProjectFileKind::Document => "",
                ProjectFileKind::Source => "&resources=true",
                ProjectFileKind::Image => "&images=true",
                ProjectFileKind::Artwork => "&artwork=true",
                ProjectFileKind::Audio => "&media=audio",
                ProjectFileKind::Video => "&media=video",
            };
            let endpoint = format!("{PROJECT_FILES_ENDPOINT}?from={owner}&folder={folder}{mode}");
            let response = fetch(&endpoint, &request()).await?;
            let data = json(&response).await.map_err(|_| UNREADABLE)?;

            entries(Reflect::get(&data, &"entries".into()).map_err(|_| UNREADABLE)?)
        })
    }
}

impl Navigation for Local {
    fn url(&self, owner: &str, target: &str) -> Option<String> {
        let target = target.trim();
        if !is_project_draft(target) {
            return None;
        }
        let prefix = if self.endpoint == ENDPOINT {
            "/?"
        } else {
            "/?pdf-preview&"
        };
        Some(format!("{prefix}{}", include_selection(owner, target)?))
    }
}

fn is_project_draft(target: &str) -> bool {
    target.rsplit_once('.').is_some_and(|(_, suffix)| {
        ["adoc", "asciidoc", "asc", "ad", "txt"]
            .iter()
            .any(|supported| suffix.eq_ignore_ascii_case(supported))
    })
}

fn include_selection(owner: &str, target: &str) -> Option<String> {
    if target.is_empty() || target.starts_with("//") || target.contains([':', '\\', '{', '}']) {
        return None;
    }
    let owner = js_sys::encode_uri_component(owner).as_string()?;
    let target = js_sys::encode_uri_component(target).as_string()?;
    Some(format!("from={owner}&include={target}"))
}

impl Writer for Local {
    fn save<'a>(
        &'a self,
        document: &'a str,
        revision: &'a str,
        source: &'a str,
    ) -> Reply<'a, String> {
        Box::pin(async move {
            let init = json_request(
                "PUT",
                &[
                    ("document", document),
                    ("revision", revision),
                    ("source", source),
                ],
            )?;
            let response = fetch(PROJECT_FILE_ENDPOINT, &init).await?;
            let payload = json(&response)
                .await
                .map_err(|_| "Could not read the project save result.".to_string())?;

            required(&payload, "revision")
        })
    }
}

impl Creator for Local {
    fn create<'a>(&'a self, document: &'a str, source: &'a str) -> Reply<'a, String> {
        Box::pin(async move {
            let init = json_request("POST", &[("document", document), ("source", source)])?;
            let response = fetch(PROJECT_FILE_ENDPOINT, &init).await?;
            let payload = json(&response)
                .await
                .map_err(|_| "Could not read the project save result.".to_string())?;
            required(&payload, "document")
        })
    }
}

impl Importer for Local {
    fn import<'a>(&'a self, folder: &'a str, file: &'a web_sys::File) -> Reply<'a, String> {
        Box::pin(async move {
            let encode = |text: &str| String::from(js_sys::encode_uri_component(text));
            let endpoint = format!(
                "{PROJECT_IMPORT_ENDPOINT}?folder={}&name={}",
                encode(folder),
                encode(&file.name())
            );
            let init = request();
            init.set_method("POST");
            init.set_body(file.as_ref());
            let response = fetch(&endpoint, &init).await?;
            let payload = json(&response)
                .await
                .map_err(|_| "Could not read the project save result.".to_string())?;
            required(&payload, "path")
        })
    }
}

impl Versions for Local {
    fn status(&self) -> Reply<'_, Status> {
        Box::pin(async move { versions_answer(fetch(VERSIONS_ENDPOINT, &request()).await?).await })
    }

    fn start<'a>(
        &'a self,
        project_name: &'a str,
        writer: &'a user_settings::Writer,
    ) -> Reply<'a, Status> {
        let body = json!({
            "projectName": project_name, "name": writer.name, "email": writer.email
        });
        ask("start", body)
    }

    fn adopt<'a>(&'a self, writer: &'a user_settings::Writer) -> Reply<'a, Status> {
        ask("use", json!({"name": writer.name, "email": writer.email}))
    }

    fn go_back(&self) -> Reply<'_, Status> {
        ask("return", json!({}))
    }

    fn save<'a>(
        &'a self,
        note: &'a str,
        files: &'a [String],
        mark: &'a str,
    ) -> Reply<'a, Version> {
        ask("save", json!({"note": note, "files": files, "mark": mark}))
    }

    fn made<'a>(&'a self, mark: &'a str) -> Reply<'a, Option<Version>> {
        ask("made", json!({"mark": mark}))
    }

    fn list<'a>(&'a self, files: Option<&'a [String]>, before: Option<&'a str>) -> Reply<'a, Page> {
        ask("list", json!({"files": files, "before": before}))
    }

    fn pictures<'a>(
        &'a self,
        version: Option<&'a str>,
        files: &'a [String],
    ) -> Reply<'a, BTreeMap<String, Option<String>>> {
        ask("pictures", json!({"version": version, "files": files}))
    }

    fn names<'a>(
        &'a self,
        version: &'a str,
        files: &'a [String],
    ) -> Reply<'a, BTreeMap<String, String>> {
        ask("names", json!({"version": version, "files": files}))
    }

    fn uses<'a>(&'a self, files: &'a [String]) -> Reply<'a, BTreeMap<String, Uses>> {
        ask("uses", json!({"files": files}))
    }

    fn titles<'a>(&'a self, files: &'a [String]) -> Reply<'a, BTreeMap<String, Option<String>>> {
        ask("titles", json!({"files": files}))
    }

    fn restore<'a>(
        &'a self,
        version: &'a str,
        files: &'a [String],
        mark: &'a str,
    ) -> Reply<'a, Restored> {
        ask(
            "restore",
            json!({"version": version, "files": files, "mark": mark}),
        )
    }

    fn reader(&self, version: &str) -> Rc<dyn Reader> {
        Rc::new(Earlier {
            version: version.to_owned(),
        })
    }

    fn assets_root(&self, version: &str) -> String {
        format!("{VERSION_FILES}{version}/")
    }
}

/// Every question about versions but the first has a body. The service wants
/// all of its fields, so one without a value is `null`.
fn ask<'a, T: DeserializeOwned>(action: &'static str, body: Value) -> Reply<'a, T> {
    Box::pin(async move {
        let init = json_text_request("POST", &body.to_string())?;
        versions_answer(fetch(&format!("{VERSIONS_ENDPOINT}/{action}"), &init).await?).await
    })
}

async fn versions_answer<T: DeserializeOwned>(response: web_sys::Response) -> Result<T, String> {
    let answer = read_json(&response).await;
    answer.ok_or_else(|| {
        "The project's versions gave an answer this editor does not understand.".into()
    })
}

/// The project's texts as they were in a version.
struct Earlier {
    version: String,
}

impl Reader for Earlier {
    fn read<'a>(&'a self, owner: &'a str, target: &'a str) -> Reply<'a, IncludedResource> {
        Box::pin(async move {
            let encode = |text: &str| String::from(js_sys::encode_uri_component(text));
            // Without an owner, the target is a name in the project and not
            // something that a writer typed in an include.
            let selection = if owner.is_empty() {
                format!("include={}", encode(target))
            } else {
                include_selection(owner, target.trim())
                    .ok_or("Could not read the included project file.")?
            };
            let version = encode(&self.version);
            let address = format!("{VERSIONS_ENDPOINT}/file?version={version}&{selection}");
            let mut file = resource(&open(&address, "").await?)?;
            // What was isn't something to save over.
            file.revision = None;
            Ok(file)
        })
    }
}
