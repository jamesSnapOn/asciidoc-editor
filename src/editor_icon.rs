//! Decorative toolbar glyphs. The enclosing control supplies the accessible name.

use leptos::prelude::*;

/// The initial folder dialog is created by the browser's directory adapter.
#[wasm_bindgen::prelude::wasm_bindgen(js_name = setDocumentIcon)]
pub fn set_document_icon(container: &web_sys::Element) {
    set_icon(container, "document");
}

/// Preview controls live in the document iframe, outside the toolbar view.
pub(crate) fn set_icon(button: &web_sys::Element, name: &'static str) {
    use leptos::tachys::view::{Mountable, Render};

    if button.get_attribute("data-icon").as_deref() != Some(name) {
        button.set_text_content(None);
        icon(name).build().mount(button, None);
        let _ = button.set_attribute("data-icon", name);
    }
}

pub(crate) fn icon(name: &'static str) -> impl IntoView {
    let path = match name {
        "globe" => "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0ZM2 12h20M12 2c-5.5 5.5-5.5 14.5 0 20 5.5-5.5 5.5-14.5 0-20Z",
        "brand" => "M5 22V2h10l5 5v15H5ZM15 2v5h5M8.5 18l3.5-9 3.5 9M10 15h4",
        "file-plus" => "M5 21V3h10l4 4v14H5ZM14 3v5h5M9 14h6m-3-3v6",
        "folder" => "M3 19V5h6l2 2h9v3M3 19l2-9h17l-2 9H3Z",
        "save" => "M4 20V4h12l4 4v12H4ZM8 4v6h7V4M8 20v-6h8v6",
        "download" => "M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4",
        "open" => "M10 5H4v15h15v-6M13 4h7v7M20 4 9 15",
        "resize" => "M5 5l14 14m-10 0h10V9",
        "export" => "M12 15V3m-5 5 5-5 5 5M4 13v7h16v-7",
        "preview" => {
            "M10 21H4V3h10l5 5v2M14 3v5h5M19 15.5a4.5 4.5 0 1 1-9 0 4.5 4.5 0 1 1 9 0Zm-1.3 3.2L21 22"
        }
        "undo" => "M9 5 4 10l5 5M4 10h10a6 6 0 0 1 6 6v2",
        "redo" => "m15 5 5 5-5 5M20 10H10a6 6 0 0 0-6 6v2",
        "bold" => "M7 4h6a4 4 0 0 1 0 8H7m0 0h7a4 4 0 0 1 0 8H7V4",
        "italic" => "M10 4h9M5 20h9M15 4 9 20",
        "code" => "M7 7l-5 5 5 5m10-10 5 5-5 5M14 4l-4 16",
        "link" => {
            "M13 6l1-1a4.3 4.3 0 0 1 6 6l-4 4a4.3 4.3 0 0 1-6 0m1 3-1 1a4.3 4.3 0 0 1-6-6l4-4a4.3 4.3 0 0 1 6 0"
        }
        "unlink" => {
            "M14 5a4 4 0 0 1 6 6l-3 3M10 19a4 4 0 0 1-6-6l3-3M4 4l16 16M10 3v2M3 10h2m14 4h2m-7 5v2"
        }
        "grid" => "M3 3h7v7H3ZM14 3h7v7h-7ZM3 14h7v7H3ZM14 14h7v7h-7Z",
        "list" => "M4 5h.5M4 12h.5M4 19h.5M9 5h12M9 12h12M9 19h12",
        "steps" => "M3 5l2-1v6M3 15a2 2 0 1 1 3 2l-3 3h4M11 7h10m-10 10h10",
        "note" => "M3 5h18v13H10l-5 4v-4H3ZM12 8.5v.1M12 12v3",
        "table" => "M3 4h18v16H3ZM3 9h18M3 14.5h18M9 9v11m6-11v11",
        "image" => "M3 4h18v16H3ZM3 17l5-5 4 4 5-6 4 5M11 8.5a1.5 1.5 0 1 1-3 0 1.5 1.5 0 1 1 3 0Z",
        "video" => "M3 5h18v14H3ZM10 9l5 3-5 3Z",
        "audio" => "M9 18V6l11-2v12M9 18a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0Zm11-2a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0Z",
        "equation" => "M18 7V4H6l7 8-7 8h12v-3",
        "rule" => "M3 12h18",
        "page-break" => "M5 3v5h14V3M5 21v-5h14v5M2 12h2m4 0h2m4 0h2m4 0h2",
        "plus" => "M4 12h16M12 4v16",
        "section" => "M4 5h16M4 10h8M4 15h5m8-3v8m-4-4h8",
        "outline" => "M4 4h16M4 4v15h4M4 11h4m4 0h8M12 19h8",
        "search" => "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0Zm-2 5 6 6",
        "settings" => concat!(
            "M10.4 2h3.2l.6 2.7 1.4.6 2.3-1.5 2.3 2.3-1.5 2.3.6 1.4 2.7.6",
            "v3.2l-2.7.6-.6 1.4 1.5 2.3-2.3 2.3-2.3-1.5-1.4.6-.6 2.7",
            "h-3.2l-.6-2.7-1.4-.6-2.3 1.5-2.3-2.3 1.5-2.3-.6-1.4-2.7-.6",
            "v-3.2l2.7-.6.6-1.4-1.5-2.3 2.3-2.3 2.3 1.5 1.4-.6Z",
            "M15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0Z",
        ),
        "history" => "M4 5v5h5M4 10a8.5 8.5 0 1 1-.5 4M12 7.5V12l3.5 2",
        "review" => "M3 4h18v14H10l-5 4v-4H3Zm5 7 3 3 5-6",
        "sliders" => "M3 7h3m5 0h10M6 4.5h5v5H6ZM3 17h10m5 0h3m-8-2.5h5v5h-5Z",
        "panels" => "M3 4h18v16H3ZM14 4v16",
        "chevron" => "m6 9 6 6 6-6",
        "x" => "M6 6l12 12M18 6 6 18",
        "check" => "m4 12 5 5L20 6",
        "ellipsis" => "M5 12h.3M12 12h.3M19 12h.3",
        "trash" => "M4 6h16M9 6V3h6v3m3 0-1 15H7L6 6m4 4v7m4-7v7",
        "up" => "M12 20V4m-7 7 7-7 7 7",
        "down" => "M12 4v16m-7-7 7 7 7-7",
        "indent" => "M3 4h18M3 20h18M12 9h9m-9 6h9M4 9l3 3-3 3",
        "outdent" => "M3 4h18M3 20h18M12 9h9m-9 6h9M7 9l-3 3 3 3",
        "grip" => "M9 5h.2M15 5h.2M9 12h.2m5.8 0h.2M9 19h.2M15 19h.2",
        "paragraph" => "M19 4H10a5 5 0 0 0 0 10h1m0-10v16M16 4v16",
        "quote" => "M4 6h6v7l-4 5H4l3-5H4Zm10 0h6v7l-4 5h-2l3-5h-3Z",
        "keyboard" => {
            "M2 5h20v14H2ZM6 9h.1M10 9h.1M14 9h.1M18 9h.1M6 12h.1M10 12h.1M14 12h.1M18 12h.1M8 15h8"
        }
        "layout" => "M4 3h16v18H4ZM4 8h16M10 8v13",
        "document" => "M5 21V3h10l4 4v14H5ZM14 3v5h5M9 12h6m-6 4h5",
        "pencil" => "M4 20l1-5L17 3l4 4L9 19l-5 1ZM14 6l4 4",
        "help" => "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0ZM9.5 9a2.5 2.5 0 1 1 4 2L12 12.5V14m0 3v.1",
        "warning" => "M12 3 2 20h20L12 3ZM12 9v4m0 3.5v.1",
        _ => "",
    };
    view! {
        <svg class="editor-icon" width="18" height="18" viewBox="0 0 24 24"
            stroke="currentColor" fill="none" stroke-linecap="round"
            stroke-linejoin="round" stroke-width="1.8" aria-hidden="true">
            <path d=path />
        </svg>
    }
}
