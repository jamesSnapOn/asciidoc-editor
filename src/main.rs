//! Static standalone editor or desktop project, selected by the serving host.

use wasm_bindgen::{JsCast, JsValue};

fn main() {
    // Importing the same module from a host page must not mount an extra
    // desktop editor on its body or open that page's local draft.
    if !web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.body())
        .is_some_and(|body| {
            body.has_attribute("data-asciidoc-desktop") && !body.has_attribute("data-ade-workspace")
        })
    {
        return;
    }
    wasm_bindgen_futures::spawn_local(async {
        let target = JsValue::from_str("body").unchecked_into();
        match asciidoc_editor::local_project::mount_page(&target).await {
            // The page owns its editor for the lifetime of the tab.
            Ok(editor) => std::mem::forget(editor),
            Err(error) => {
                web_sys::console::error_1(&error);
                if let Some(body) = web_sys::window()
                    .and_then(|window| window.document())
                    .and_then(|document| document.body())
                {
                    let reason = error
                        .as_string()
                        .unwrap_or_else(|| "Check the project settings.".into());
                    body.set_text_content(Some(&asciidoc_editor::local_project::startup_error(
                        &reason,
                    )));
                }
            }
        }
    });
}
