//! Browser client for an optional same-origin Asciidoctor PDF service.

use crate::http::*;
use crate::legacy_title::PublishedHeading;
use js_sys::{Array, JSON, Object, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, Response, Url};

use crate::named_styles::{self, NamedStyle};

pub const ENDPOINT: &str = "/api/pdf-preview";
const DIAGRAM_ENDPOINT: &str = "/api/diagram-preview";
const MATH_ENDPOINT: &str = "/api/math-preview";
const LEGACY_TITLE_ENDPOINT: &str = "/api/legacy-title";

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
/// Only the local desktop publisher shares file identities with a project.
/// A renderer supplied by an embedding page gets the draft alone.
#[derive(Clone)]
pub(crate) enum ProofFile {
    Editable(String),
    ReadOnly(String),
}

impl ProofFile {
    fn field(&self) -> (&'static str, &str) {
        match self {
            Self::Editable(path) => ("file", path),
            Self::ReadOnly(path) => ("projectDocument", path),
        }
    }
}

pub(crate) async fn render(
    endpoint: &str,
    source: &str,
    document: Option<&str>,
    file: Option<&ProofFile>,
    overrides: &crate::preview_variant::Overrides,
) -> Result<RenderedPdf, String> {
    let mut fields = vec![("source", source)];
    if let Some(filename) = document {
        fields.push(("document", filename));
    }
    if let Some(file) = file {
        fields.push(file.field());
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
    file: Option<&ProofFile>,
) -> Result<crate::legacy_title::Check, String> {
    let result = heading_proof_payload(source, document, file).await?;
    read_legacy_check(&result)
}

pub(crate) fn check_topic<'a>(
    source: &'a str,
    owner: &'a str,
) -> crate::project::Reply<'a, crate::legacy_title::TopicCheck> {
    Box::pin(included_heading_proof(source, owner))
}

async fn included_heading_proof(
    source: &str,
    file: &str,
) -> Result<(crate::legacy_title::Check, Vec<PublishedHeading>), String> {
    let result =
        heading_proof_payload(source, None, Some(&ProofFile::Editable(file.to_string()))).await?;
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
    file: Option<&ProofFile>,
) -> Result<JsValue, String> {
    let mut fields = vec![("source", source), ("scope", "headings")];
    if let Some(filename) = document {
        fields.push(("document", filename));
    }
    if let Some(file) = file {
        fields.push(file.field());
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

async fn read_blob(response: &Response) -> Result<Blob, JsValue> {
    JsFuture::from(response.blob()?).await?.dyn_into()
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
