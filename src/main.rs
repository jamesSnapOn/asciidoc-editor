//! The editor on a page of its own, for working on a document directly.
//!
//! The same editor a page can embed — see `lib.rs` — mounted on the body and
//! told to keep its draft in the browser.

use asciidoc_editor::{mount_desktop, pdf_preview};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::spawn_local;

fn main() {
    let query = web_sys::window()
        .and_then(|window| window.location().search().ok())
        .unwrap_or_default();
    let parameters = query.trim_start_matches('?').split('&');
    let project_preview = parameters
        .clone()
        .any(|parameter| parameter.split('=').next() == Some("pdf-preview"));
    let included = parameters
        .filter(|parameter| matches!(parameter.split('=').next(), Some("from" | "include")))
        .collect::<Vec<_>>()
        .join("&");
    spawn_local(async move {
        if project_preview {
            let project = if included.is_empty() {
                pdf_preview::project().await
            } else {
                pdf_preview::included_project(&included).await
            };
            match project {
                Ok(project) => start_project(project).await,
                Err(error) => {
                    if let Some(body) = web_sys::window()
                        .and_then(|window| window.document())
                        .and_then(|document| document.body())
                    {
                        body.set_text_content(Some(&format!(
                            "Could not open the preview document. {error}"
                        )));
                    }
                }
            }
        } else {
            let options = js_sys::Object::new();
            set(&options, "autosave", "asciidoc-editor.source");
            start(options).await;
        }
    });
}

async fn start_project(project: pdf_preview::Project) {
    let options = js_sys::Object::new();
    if project.project_revision.is_none() {
        let autosave = format!("asciidoc-editor.pdf-preview.{}", project.id);
        set(&options, "autosave", &autosave);
    }
    set(&options, "value", &project.source);
    if let Some(base) = project.base_url {
        set(&options, "baseUrl", &base);
    }

    let preview = js_sys::Object::new();
    set(&preview, "endpoint", pdf_preview::ENDPOINT);
    set(&preview, "document", &project.document);
    if let Some(anchor) = web_sys::window()
        .and_then(|window| window.location().hash().ok())
        .and_then(|hash| {
            hash.strip_prefix('#')
                .filter(|anchor| !anchor.is_empty())
                .and_then(|anchor| js_sys::decode_uri_component(anchor).ok())
                .and_then(|anchor| anchor.as_string())
        })
    {
        set(&preview, "initialAnchor", &anchor);
    }
    let _ = js_sys::Reflect::set(
        &preview,
        &"projectEditing".into(),
        &project.project_editing.into(),
    );
    let _ = js_sys::Reflect::set(
        &preview,
        &"projectComposition".into(),
        &project.project_composition.into(),
    );
    let _ = js_sys::Reflect::set(
        &preview,
        &"diagramPreview".into(),
        &project.diagram_preview.into(),
    );
    let _ = js_sys::Reflect::set(
        &preview,
        &"graphvizPreview".into(),
        &project.graphviz_preview.into(),
    );
    let _ = js_sys::Reflect::set(
        &preview,
        &"mathematicalPreview".into(),
        &project.mathematical_preview.into(),
    );
    if let Some(revision) = project.project_revision {
        set(&preview, "projectRevision", &revision);
    }
    if let Some(theme) = project.theme {
        set(&preview, "theme", &theme);
    }
    let templates = js_sys::Array::new();
    for template in project.templates {
        templates.push(&template.to_options());
    }
    let _ = js_sys::Reflect::set(&preview, &"templates".into(), &templates);
    let _ = js_sys::Reflect::set(
        &preview,
        &"styles".into(),
        &pdf_preview::style_options(&project.fixed_styles),
    );
    let _ = js_sys::Reflect::set(
        &preview,
        &"running_fields".into(),
        &pdf_preview::running_field_options(&project.fixed_running_fields),
    );
    let _ = js_sys::Reflect::set(&options, &"pdfPreview".into(), &preview);
    start(options).await;
}

fn set(options: &js_sys::Object, key: &str, value: &str) {
    let _ = js_sys::Reflect::set(options, &key.into(), &value.into());
}

async fn start(options: js_sys::Object) {
    let target = JsValue::from_str("body").unchecked_into();
    match mount_desktop(&target, options.unchecked_into()).await {
        // The page is the editor and outlives it; dropping the handle would
        // take the editor straight back off again.
        Ok(editor) => std::mem::forget(editor),
        Err(error) => web_sys::console::error_1(&error),
    }
}
