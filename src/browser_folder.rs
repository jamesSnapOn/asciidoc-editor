//! Optional static-page adapter. The browser owns folder permissions and supplies
//! the same project callbacks as other embedding hosts.
use js_sys::{Function, Promise};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;

fn hook(name: &str) -> Option<Function> {
    crate::function_option(&web_sys::window()?.into(), name)
}

pub(crate) fn available() -> bool {
    hook("adeChooseFolder").is_some()
}

pub(crate) fn choose(filename: &str, target: &str) {
    if let Some(open) = hook("adeChooseFolder") {
        let _ = open.call2(&JsValue::NULL, &filename.into(), &target.into());
    }
}

pub(crate) async fn options(href: &str) -> Result<Option<JsValue>, JsValue> {
    let Some(open) = hook("adeOpenFolderDocument") else {
        return Ok(None);
    };
    let value = open.call1(&JsValue::NULL, &href.into())?;
    let value = JsFuture::from(Promise::resolve(&value)).await?;
    Ok((!value.is_null() && !value.is_undefined()).then_some(value))
}
