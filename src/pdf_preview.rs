//! Browser client for an optional same-origin Asciidoctor PDF service.

use js_sys::{Array, JSON, Object, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, Headers, RequestInit, RequestMode, Response, Url};

use crate::named_styles::{self, NamedStyle};

pub const ENDPOINT: &str = "/api/pdf-preview";
const PROJECT_FILE_ENDPOINT: &str = "/api/project-file";
const PROJECT_FILES_ENDPOINT: &str = "/api/project-files";
const PROJECT_RESOURCE_ENDPOINT: &str = "/api/project-resource";
const DIAGRAM_ENDPOINT: &str = "/api/diagram-preview";
const MATH_ENDPOINT: &str = "/api/math-preview";
const LEGACY_TITLE_ENDPOINT: &str = "/api/legacy-title";

pub struct Project {
    pub id: String,
    pub document: String,
    pub source: String,
    pub base_url: Option<String>,
    pub theme: Option<String>,
    pub templates: Vec<Template>,
    pub fixed_styles: Vec<NamedStyle>,
    pub fixed_running_fields: Vec<String>,
    pub project_editing: bool,
    pub project_composition: bool,
    pub project_revision: Option<String>,
    pub diagram_preview: bool,
    pub graphviz_preview: bool,
    pub mathematical_preview: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Template {
    pub id: String,
    pub label: String,
    pub doctype: Option<String>,
    pub theme: Option<String>,
    pub themesdir: Option<String>,
    pub(crate) styles: Vec<NamedStyle>,
    pub(crate) running_fields: Vec<String>,
    pub(crate) diagnostic: Option<String>,
    pub(crate) writer: Option<crate::writer_template::Layout>,
}

impl Template {
    pub fn to_options(&self) -> Object {
        let value = Object::new();
        let set = |object: &Object, key: &str, value: &str| {
            let _ = Reflect::set(object, &key.into(), &value.into());
        };
        for (key, field) in [
            ("id", Some(self.id.as_str())),
            ("label", Some(self.label.as_str())),
            ("doctype", self.doctype.as_deref()),
            ("theme", self.theme.as_deref()),
            ("themesdir", self.themesdir.as_deref()),
            ("diagnostic", self.diagnostic.as_deref()),
        ] {
            if let Some(field) = field {
                set(&value, key, field);
            }
        }
        if let Some(writer) = &self.writer
            && let Ok(encoded) = serde_json::to_string(writer)
            && let Ok(options) = JSON::parse(&encoded)
        {
            let _ = Reflect::set(&value, &"writer".into(), &options);
        }
        let _ = Reflect::set(&value, &"styles".into(), &style_options(&self.styles));
        let _ = Reflect::set(
            &value,
            &"running_fields".into(),
            &running_field_options(&self.running_fields),
        );
        value
    }
}

pub fn style_options(styles: &[NamedStyle]) -> Array {
    let entries = Array::new();
    for style in styles {
        let item = Object::new();
        let _ = Reflect::set(&item, &"role".into(), &style.role.as_str().into());
        let formatting = Object::new();
        for (key, value) in &style.formatting {
            let _ = Reflect::set(&formatting, &key.as_str().into(), &value.as_str().into());
        }
        let _ = Reflect::set(&item, &"formatting".into(), &formatting);
        entries.push(&item);
    }
    entries
}

pub async fn project() -> Result<Project, String> {
    read_project(ENDPOINT).await
}

pub async fn included_project(selection: &str) -> Result<Project, String> {
    read_project(&format!("{ENDPOINT}?{selection}")).await
}

pub(crate) struct IncludedResource {
    pub(crate) document: String,
    pub(crate) source: String,
    pub(crate) revision: Option<String>,
}

pub(crate) async fn included_resource(
    owner: &str,
    target: &str,
) -> Result<IncludedResource, String> {
    const UNREADABLE: &str = "Could not read the included project file.";
    let target = target.trim();
    let selection = include_selection(owner, target).ok_or(UNREADABLE)?;
    if is_project_draft(target) {
        let project = included_project(&selection).await?;
        return Ok(IncludedResource {
            document: project.document,
            source: project.source,
            revision: project.project_revision,
        });
    }
    let response = fetch(
        &format!("{PROJECT_RESOURCE_ENDPOINT}?{selection}"),
        &request(),
    )
    .await?;
    let data = json(&response).await.map_err(|_| UNREADABLE)?;
    Ok(IncludedResource {
        document: property(&data, "document").ok_or(UNREADABLE)?,
        source: property(&data, "source").ok_or(UNREADABLE)?,
        revision: None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProjectFileChoice {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) target: Option<String>,
}

#[derive(Clone, Copy, Default)]
pub(crate) enum ProjectFileKind {
    #[default]
    Document,
    Source,
    Image,
    Artwork,
    Audio,
    Video,
}

pub(crate) async fn project_files(
    owner: &str,
    folder: &str,
    kind: ProjectFileKind,
) -> Result<Vec<ProjectFileChoice>, String> {
    const UNREADABLE: &str = "Could not read the project folder.";
    let owner = js_sys::encode_uri_component(owner)
        .as_string()
        .ok_or(UNREADABLE)?;
    let folder = js_sys::encode_uri_component(folder)
        .as_string()
        .ok_or(UNREADABLE)?;
    let mode = match kind {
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
    let entries = Reflect::get(&data, &"entries".into())
        .and_then(JsCast::dyn_into::<Array>)
        .map_err(|_| UNREADABLE)?;
    entries
        .iter()
        .map(|entry| {
            Ok(ProjectFileChoice {
                name: property(&entry, "name").ok_or(UNREADABLE)?,
                path: property(&entry, "path").ok_or(UNREADABLE)?,
                target: property(&entry, "target"),
            })
        })
        .collect()
}

async fn read_project(endpoint: &str) -> Result<Project, String> {
    let response = fetch(endpoint, &request()).await?;
    let data = json(&response)
        .await
        .map_err(|_| "Could not read the PDF project settings.".to_string())?;
    let required = |key| {
        property(&data, key).ok_or_else(|| format!("PDF project settings are missing {key}."))
    };

    Ok(Project {
        id: required("id")?,
        document: required("document")?,
        source: required("source")?,
        base_url: property(&data, "baseUrl"),
        theme: property(&data, "theme"),
        templates: parse_templates(
            &Reflect::get(&data, &"templates".into()).unwrap_or(JsValue::UNDEFINED),
        )?,
        fixed_styles: parse_styles(&data),
        fixed_running_fields: parse_running_fields(&data),
        project_editing: Reflect::get(&data, &"projectEditing".into())
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false),
        project_composition: Reflect::get(&data, &"projectComposition".into())
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false),
        project_revision: property(&data, "revision"),
        diagram_preview: Reflect::get(&data, &"diagramPreview".into())
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false),
        graphviz_preview: Reflect::get(&data, &"graphvizPreview".into())
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false),
        mathematical_preview: Reflect::get(&data, &"mathematicalPreview".into())
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false),
    })
}

pub(crate) fn included_editor_url(owner: &str, target: &str) -> Option<String> {
    let target = target.trim();
    if !is_project_draft(target) {
        return None;
    }
    Some(format!(
        "/?pdf-preview&{}",
        include_selection(owner, target)?
    ))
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

pub(crate) async fn save_project_file(
    document: &str,
    revision: &str,
    source: &str,
) -> Result<String, String> {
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
    property(&payload, "revision")
        .ok_or_else(|| "The project service did not confirm the save.".into())
}

pub(crate) async fn render_diagram(
    kind: crate::diagram_edit::Kind,
    source: &str,
) -> Result<String, String> {
    let init = json_request("POST", &[("source", source), ("kind", kind.style())])?;
    let response = fetch(DIAGRAM_ENDPOINT, &init).await?;
    let payload = json(&response)
        .await
        .map_err(|_| "Could not read the diagram preview result.".to_string())?;
    property(&payload, "image")
        .filter(|url| url.starts_with("data:image/svg+xml;base64,"))
        .ok_or_else(|| "The diagram preview returned an invalid image.".into())
}

pub(crate) async fn render_equation(
    source: &str,
    notation: &str,
    layout: &str,
) -> Result<String, String> {
    let init = json_request(
        "POST",
        &[
            ("source", source),
            ("notation", notation),
            ("layout", layout),
        ],
    )?;
    let response = fetch(MATH_ENDPOINT, &init).await?;
    let payload = json(&response)
        .await
        .map_err(|_| "Could not read the equation preview result.".to_string())?;
    property(&payload, "image")
        .filter(|url| url.starts_with("data:image/svg+xml;base64,"))
        .ok_or_else(|| "The equation preview returned an invalid image.".into())
}

#[derive(Clone)]
pub(crate) struct RenderedPdf {
    pub(crate) url: String,
    pub(crate) diagnostic: Option<String>,
}

pub(crate) fn missing_image_warnings(diagnostic: &str) -> impl Iterator<Item = &str> {
    diagnostic.lines().filter_map(|line| {
        let (_, path) = line.split_once("WARNING: image to embed not found or not readable: ")?;
        let path = path.trim();
        (!path.is_empty()).then_some(path)
    })
}

pub(crate) fn unresolved_references(diagnostic: &str) -> impl Iterator<Item = &str> {
    diagnostic.lines().filter_map(|line| {
        let (_, target) = line.split_once("INFO: possible invalid reference: ")?;
        let target = target.trim();
        (!target.is_empty()).then_some(target)
    })
}

/// Returns an object URL that the preview owner must revoke when discarded.
pub(crate) async fn render(
    endpoint: &str,
    source: &str,
    document: Option<&str>,
    file: Option<&str>,
    overrides: &crate::preview_variant::Overrides,
) -> Result<RenderedPdf, String> {
    let mut fields = vec![("source", source)];
    if let Some(filename) = document {
        fields.push(("document", filename));
    }
    if let Some(file) = file {
        fields.push(("file", file));
    }
    let init = json_request_with_variant("POST", &fields, overrides)?;
    let response = fetch(endpoint, &init).await?;
    let blob = read_blob(&response)
        .await
        .map_err(|_| "Could not read the generated PDF.".to_string())?;
    let mime = blob.type_();
    let mime = mime.split(';').next().unwrap_or_default().trim();
    if blob.size() == 0.0 || !mime.eq_ignore_ascii_case("application/pdf") {
        return Err("The preview service did not return a PDF.".into());
    }

    let url = Url::create_object_url_with_blob(&blob)
        .map_err(|_| "Could not open the generated PDF in this browser.".to_string())?;
    let diagnostic = response
        .headers()
        .get("X-AsciiDoc-Publishing-Diagnostics")
        .ok()
        .flatten()
        .and_then(|encoded| js_sys::decode_uri_component(&encoded).ok()?.as_string())
        .filter(|text| !text.trim().is_empty());
    Ok(RenderedPdf { url, diagnostic })
}

pub(crate) async fn legacy_headings(
    source: &str,
    document: Option<&str>,
    file: Option<&str>,
) -> Result<crate::legacy_title::Check, String> {
    let result = heading_proof_payload(source, document, file).await?;
    read_legacy_check(&result)
}

pub(crate) struct PublishedHeading {
    pub(crate) line: usize,
    pub(crate) source: String,
    pub(crate) id: String,
}

pub(crate) async fn included_heading_proof(
    source: &str,
    file: &str,
) -> Result<(crate::legacy_title::Check, Vec<PublishedHeading>), String> {
    let result = heading_proof_payload(source, None, Some(file)).await?;
    let check = read_legacy_check(&result)?;
    let destinations = Reflect::get(&result, &"destinations".into())
        .ok()
        .filter(Array::is_array)
        .map_or_else(Vec::new, |entries| {
            Array::from(&entries)
                .iter()
                .filter_map(|entry| {
                    let line = Reflect::get(&entry, &"line".into()).ok()?.as_f64()?;
                    if !(1.0..=u32::MAX as f64).contains(&line) || line.fract() != 0.0 {
                        return None;
                    }
                    Some(PublishedHeading {
                        line: line as usize,
                        source: property(&entry, "source")?,
                        id: property(&entry, "id")?,
                    })
                })
                .collect()
        });
    Ok((check, destinations))
}

async fn heading_proof_payload(
    source: &str,
    document: Option<&str>,
    file: Option<&str>,
) -> Result<JsValue, String> {
    let mut fields = vec![("source", source), ("scope", "headings")];
    if let Some(filename) = document {
        fields.push(("document", filename));
    }
    if let Some(file) = file {
        fields.push(("file", file));
    }
    let init = json_request("POST", &fields)?;
    let response = fetch(LEGACY_TITLE_ENDPOINT, &init).await?;
    json(&response)
        .await
        .map_err(|_| "The publishing service did not verify the headings.".to_string())
}

fn read_legacy_check(result: &JsValue) -> Result<crate::legacy_title::Check, String> {
    use crate::legacy_title::{Check, Conversion, Heading};
    let unavailable = || "The publishing service did not verify the legacy headings.".to_string();
    match property(result, "status").as_deref() {
        Some("none") => Ok(Check::Regular),
        Some("blocked") => Ok(Check::Blocked(
            "The publishing profile could not verify an equivalent conversion for the legacy headings."
                .to_string(),
        )),
        Some("ready") => {
            let edits = Reflect::get(result, &"edits".into())
                .ok()
                .filter(Array::is_array)
                .ok_or_else(unavailable)?;
            let headings = Array::from(&edits).iter().map(|edit| {
                let number = |name: &str, range: std::ops::RangeInclusive<f64>| {
                    let value = Reflect::get(&edit, &name.into()).ok()?.as_f64()?;
                    (range.contains(&value) && value.fract() == 0.0).then_some(value as usize)
                };
                Some(Heading {
                    line: number("line", 1.0..=u32::MAX as f64)?,
                    level: number("level", 0.0..=4.0)?,
                    text: property(&edit, "title")?,
                    underline: property(&edit, "underline")?,
                    document_title: Reflect::get(&edit, &"document_title".into()).ok()?.as_bool()?,
                    id: property(&edit, "id"),
                })
            }).collect::<Option<Vec<_>>>().filter(|headings| !headings.is_empty()).ok_or_else(unavailable)?;
            Ok(Check::Ready(Conversion { headings }))
        }
        _ => Err(unavailable()),
    }
}

fn json_request(method: &str, fields: &[(&str, &str)]) -> Result<RequestInit, String> {
    json_request_with_variant(method, fields, &Default::default())
}

fn json_request_with_variant(
    method: &str,
    fields: &[(&str, &str)],
    overrides: &crate::preview_variant::Overrides,
) -> Result<RequestInit, String> {
    let body = Object::new();
    let failure = |_| "Could not prepare the project service request.".to_string();
    for (key, value) in fields {
        Reflect::set(&body, &(*key).into(), &(*value).into()).map_err(failure)?;
    }
    if !overrides.is_empty() {
        let variant = Array::new();
        for (name, value) in overrides {
            let value = value.as_deref().map_or(JsValue::NULL, JsValue::from_str);
            let pair = Array::of2(&JsValue::from_str(name), &value);
            variant.push(pair.as_ref());
        }
        Reflect::set(&body, &"variant".into(), &variant).map_err(failure)?;
    }
    let body = JSON::stringify(&body).map_err(failure)?;
    let headers = Headers::new().map_err(failure)?;
    headers
        .set("Content-Type", "application/json")
        .map_err(failure)?;
    let init = request();
    init.set_method(method);
    init.set_headers(headers.as_ref());
    init.set_body(body.as_ref());
    Ok(init)
}

fn request() -> RequestInit {
    let init = RequestInit::new();
    init.set_mode(RequestMode::SameOrigin);
    init
}

async fn fetch(endpoint: &str, init: &RequestInit) -> Result<Response, String> {
    let window =
        web_sys::window().ok_or_else(|| "Could not find the browser window.".to_string())?;
    let response = JsFuture::from(window.fetch_with_str_and_init(endpoint, init))
        .await
        .and_then(JsCast::dyn_into::<Response>)
        .map_err(|_| "Could not reach the PDF preview service.".to_string())?;
    if response.ok() {
        return Ok(response);
    }

    let error = json(&response)
        .await
        .ok()
        .and_then(|value| property(&value, "error"))
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| format!("PDF preview failed (HTTP {}).", response.status()));
    Err(error)
}

async fn json(response: &Response) -> Result<JsValue, JsValue> {
    JsFuture::from(response.json()?).await
}

async fn read_blob(response: &Response) -> Result<Blob, JsValue> {
    JsFuture::from(response.blob()?).await?.dyn_into()
}

fn property(value: &JsValue, key: &str) -> Option<String> {
    Reflect::get(value, &key.into()).ok()?.as_string()
}

pub(crate) async fn create_template(
    base: &str,
    label: &str,
    values: &std::collections::BTreeMap<String, String>,
) -> Result<Template, String> {
    let payload = serde_json::json!({"base":base, "label":label, "values":values});
    let init = json_request("POST", &[])?;
    init.set_body(&JsValue::from_str(&payload.to_string()));
    let response = fetch("/api/writer-template", &init).await?;
    let template = json(&response)
        .await
        .map_err(|_| "Could not read the new template.")?;
    parse_templates(&Array::of1(&template))?
        .pop()
        .ok_or_else(|| "No template was returned.".into())
}

pub(crate) fn parse_templates(value: &JsValue) -> Result<Vec<Template>, String> {
    if value.is_null() || value.is_undefined() {
        return Ok(Vec::new());
    }
    if !Array::is_array(value) {
        return Err("The PDF template catalog is not an array.".into());
    }
    value
        .unchecked_ref::<Array>()
        .iter()
        .map(|entry| {
            let required = |key| {
                property(&entry, key)
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| format!("A PDF template is missing {key}."))
            };
            Ok(Template {
                id: required("id")?,
                label: required("label")?,
                doctype: property(&entry, "doctype"),
                theme: property(&entry, "theme"),
                themesdir: property(&entry, "themesdir"),
                styles: parse_styles(&entry),
                running_fields: parse_running_fields(&entry),
                diagnostic: property(&entry, "diagnostic"),
                writer: Reflect::get(&entry, &"writer".into())
                    .ok()
                    .and_then(|options| JSON::stringify(&options).ok()?.as_string())
                    .and_then(|text| serde_json::from_str(&text).ok()),
            })
        })
        .collect()
}

pub(crate) fn parse_running_fields(profile: &JsValue) -> Vec<String> {
    let Ok(value) = Reflect::get(profile, &"running_fields".into()) else {
        return Vec::new();
    };
    if !Array::is_array(&value) {
        return Vec::new();
    }
    let mut names: Vec<_> = value
        .unchecked_ref::<Array>()
        .iter()
        .filter_map(|value| value.as_string())
        .filter(|value| crate::publishing_layout::valid_running_field(value))
        .collect();
    names.sort();
    names.dedup();
    names
}

pub fn running_field_options(names: &[String]) -> Array {
    names.iter().map(|name| JsValue::from_str(name)).collect()
}

pub(crate) fn parse_styles(template: &JsValue) -> Vec<NamedStyle> {
    let Ok(value) = Reflect::get(template, &"styles".into()) else {
        return Vec::new();
    };
    let Ok(roles) = value.dyn_into::<Array>() else {
        return Vec::new();
    };
    roles
        .iter()
        .filter_map(|entry| {
            let role = property(&entry, "role").filter(|role| named_styles::valid_role(role))?;
            let formatting = Reflect::get(&entry, &"formatting".into())
                .ok()?
                .dyn_into::<Object>()
                .ok()?;
            let formatting = Object::entries(&formatting)
                .iter()
                .filter_map(|pair| {
                    let pair = pair.dyn_into::<Array>().ok()?;
                    Some((pair.get(0).as_string()?, pair.get(1).as_string()?))
                })
                .collect();
            Some(NamedStyle { role, formatting })
        })
        .collect()
}
