//! Shared same-origin JSON transport for the local adapters.

use js_sys::{Array, JSON, Object, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Headers, RequestInit, RequestMode, Response};

pub(crate) fn json_request(method: &str, fields: &[(&str, &str)]) -> Result<RequestInit, String> {
    json_request_with_variant(method, fields, &Default::default())
}

pub(crate) fn json_request_with_variant(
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
    json_text_request(method, &String::from(body))
}

/// A request whose JSON is already written out.
pub(crate) fn json_text_request(method: &str, body: &str) -> Result<RequestInit, String> {
    let failure = |_| "Could not prepare the project service request.".to_string();
    let headers = Headers::new().map_err(failure)?;
    headers
        .set("Content-Type", "application/json")
        .map_err(failure)?;
    let init = request();
    init.set_method(method);
    init.set_headers(headers.as_ref());
    init.set_body(&body.into());
    Ok(init)
}

pub(crate) fn request() -> RequestInit {
    let init = RequestInit::new();
    init.set_mode(RequestMode::SameOrigin);
    init
}

/// Nobody can tell whether the service did what it was asked to.
pub(crate) const NOT_REACHED: &str = "Could not reach the local service.";

pub(crate) async fn fetch(endpoint: &str, init: &RequestInit) -> Result<Response, String> {
    let window =
        web_sys::window().ok_or_else(|| "Could not find the browser window.".to_string())?;
    let response = JsFuture::from(window.fetch_with_str_and_init(endpoint, init))
        .await
        .and_then(JsCast::dyn_into::<Response>)
        .map_err(|_| NOT_REACHED.to_string())?;
    if response.ok() {
        return Ok(response);
    }

    let error = json(&response)
        .await
        .ok()
        .and_then(|value| property(&value, "error"))
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| format!("Request failed (HTTP {}).", response.status()));
    Err(error)
}

pub(crate) async fn json(response: &Response) -> Result<JsValue, JsValue> {
    JsFuture::from(response.json()?).await
}

/// Reads an answer into the type that the service wrote it from.
pub(crate) async fn read_json<T: serde::de::DeserializeOwned>(response: &Response) -> Option<T> {
    let text = JsFuture::from(response.text().ok()?).await.ok()?;
    serde_json::from_str(&text.as_string()?).ok()
}

pub(crate) fn property(value: &JsValue, key: &str) -> Option<String> {
    Reflect::get(value, &key.into()).ok()?.as_string()
}
