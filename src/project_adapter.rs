//! Translate an embedding host's callbacks into editor operations.
//! Each callback retains its original receiver, scoped to this mount.

use js_sys::{Array, Function, Promise, Reflect};
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::{project::*, string_option};

struct Callback {
    host: JsValue,
    function: Function,
}

impl Callback {
    fn get(host: &JsValue, key: &str) -> Result<Option<Rc<Self>>, JsValue> {
        let value = Reflect::get(host, &key.into())?;
        if value.is_null() || value.is_undefined() {
            return Ok(None);
        }
        let function = value
            .dyn_into()
            .map_err(|_| JsValue::from_str(&format!("project.{key} must be a function")))?;
        Ok(Some(Rc::new(Self {
            host: host.clone(),
            function,
        })))
    }

    async fn call(&self, fields: &[&str]) -> Result<JsValue, String> {
        self.call_with(fields.iter().map(|value| JsValue::from_str(value)).collect())
            .await
    }

    async fn call_with(&self, args: Array) -> Result<JsValue, String> {
        let result = self.function.apply(&self.host, &args).map_err(message)?;
        JsFuture::from(Promise::resolve(&result))
            .await
            .map_err(message)
    }
}

fn message(value: JsValue) -> String {
    value
        .as_string()
        .or_else(|| string_option(&value, "message"))
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| "The project could not complete this request.".into())
}

pub(super) fn required(data: &JsValue, key: &str) -> Result<String, String> {
    crate::raw_string(data, key)
        .filter(|value| match key {
            "document" | "path" => valid_path(value),
            "source" => true,
            _ => !value.trim().is_empty(),
        })
        .ok_or_else(|| format!("The project did not supply a valid {key}."))
}

pub(super) fn entries(items: JsValue) -> Result<Vec<ProjectFileChoice>, String> {
    items
        .dyn_into::<Array>()
        .map_err(|_| "Could not read the project folder.")?
        .iter()
        .map(|entry| {
            let target = Reflect::get(&entry, &"target".into()).map_err(message)?;
            Ok(ProjectFileChoice {
                name: required(&entry, "name")?,
                path: required(&entry, "path")?,
                target: if target.is_null() || target.is_undefined() {
                    None
                } else {
                    Some(required(&entry, "target")?)
                },
            })
        })
        .collect()
}

pub(super) fn resource(file: &JsValue) -> Result<IncludedResource, String> {
    Ok(IncludedResource {
        document: required(file, "document")?,
        source: required(file, "source")?,
        revision: string_option(file, "revision").filter(|revision| !revision.trim().is_empty()),
    })
}

pub(super) fn project(options: &JsValue) -> Result<Option<Project>, JsValue> {
    let Ok(host) = Reflect::get(options, &"project".into()) else {
        return Ok(None);
    };
    if host.is_undefined() || host.is_null() {
        return Ok(None);
    }
    let reader = Callback::get(&host, "read")?.ok_or("project.read is required")?;
    let writer = Callback::get(&host, "save")?.map(|cb| cb as Rc<dyn Writer>);
    let revision =
        string_option(&host, "revision").filter(|rev| writer.is_some() && !rev.trim().is_empty());
    let document = required(&host, "document")?;
    if crate::raw_string(options, "value").is_none() {
        return Err("Supply the opening document as value when using project".into());
    }
    Ok(Some(Project {
        name: string_option(&host, "name").unwrap_or_else(|| "Project".into()),
        document,
        revision,
        browse_documents: true,
        browse_includes: true,
        compose_on_open: crate::bool_option(&host, "composeOnOpen") == Some(true),
        assets_root: string_option(&host, "assetsRoot"),
        initial_anchor: string_option(&host, "initialAnchor"),
        resources: Resources {
            reader,
            catalog: Callback::get(&host, "list")?.map(|cb| cb as Rc<dyn Catalog>),
            navigation: Callback::get(&host, "url")?.map(|cb| cb as Rc<dyn Navigation>),
            writer,
            creator: Callback::get(&host, "create")?.map(|cb| cb as Rc<dyn Creator>),
            importer: Callback::get(&host, "importFile")?.map(|cb| cb as Rc<dyn Importer>),
            versions: None,
        },
    }))
}

impl Reader for Callback {
    fn read<'a>(&'a self, owner: &'a str, target: &'a str) -> Reply<'a, IncludedResource> {
        Box::pin(async move { resource(&self.call(&[owner, target]).await?) })
    }
}

impl Catalog for Callback {
    fn list<'a>(
        &'a self,
        owner: &'a str,
        folder: &'a str,
        kind: ProjectFileKind,
    ) -> Reply<'a, Vec<ProjectFileChoice>> {
        let kind = match kind {
            ProjectFileKind::Open | ProjectFileKind::Document => "document",
            ProjectFileKind::Source => "source",
            ProjectFileKind::Image => "image",
            ProjectFileKind::Artwork => "artwork",
            ProjectFileKind::Audio => "audio",
            ProjectFileKind::Video => "video",
        };
        Box::pin(async move { entries(self.call(&[owner, folder, kind]).await?) })
    }
}

impl Writer for Callback {
    fn save<'a>(
        &'a self,
        document: &'a str,
        revision: &'a str,
        source: &'a str,
    ) -> Reply<'a, String> {
        Box::pin(async move {
            self.call(&[document, revision, source])
                .await?
                .as_string()
                .filter(|rev| !rev.trim().is_empty())
                .ok_or_else(|| "The project did not confirm the save.".into())
        })
    }
}

fn written_path(value: JsValue) -> Result<String, String> {
    value
        .as_string()
        .filter(|path| valid_path(path))
        .ok_or_else(|| "The project did not confirm the new file.".into())
}

impl Creator for Callback {
    fn create<'a>(&'a self, document: &'a str, source: &'a str) -> Reply<'a, String> {
        Box::pin(async move { written_path(self.call(&[document, source]).await?) })
    }
}

impl Importer for Callback {
    fn import<'a>(&'a self, folder: &'a str, file: &'a web_sys::File) -> Reply<'a, String> {
        Box::pin(async move {
            let args = Array::of2(&folder.into(), file.as_ref());
            written_path(self.call_with(args).await?)
        })
    }
}

impl Navigation for Callback {
    fn url(&self, owner: &str, target: &str) -> Option<String> {
        let value = self
            .function
            .call2(&self.host, &owner.into(), &target.into())
            .ok()?
            .as_string()?;
        let location = web_sys::window()?.location();
        let url = web_sys::Url::new_with_base(&value, &location.href().ok()?).ok()?;
        if value.trim().is_empty()
            || !matches!(url.protocol().as_str(), "http:" | "https:")
            || url.origin() != location.origin().ok()?
        {
            return None;
        }
        url.set_hash("");
        Some(url.href())
    }
}
