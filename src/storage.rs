//! Draft storage, plus file import and export.

use js_sys::{Array, Promise, Uint8Array};
use send_wrapper::SendWrapper;
use wasm_bindgen::{JsCast, JsValue, prelude::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Blob, BlobPropertyBag, File, FileReader, HtmlAnchorElement, HtmlImageElement, IdbDatabase,
    IdbRequest, IdbTransactionMode, Url,
};

const DRAFT_DATABASE: &str = "asciidoc-editor-drafts";
const DRAFTS: &str = "documents";

#[derive(Clone)]
pub(crate) struct PendingImage {
    pub(crate) name: String,
    pub(crate) data: String,
    /// The file the writer picked, so that it can be saved in the project.
    /// An image that is already embedded in the document has none.
    pub(crate) file: Option<SendWrapper<File>>,
}

pub(crate) async fn load_image_file(file: File) -> Result<PendingImage, String> {
    let name = file.name();
    let mime = file.type_();
    let extension = name
        .rsplit_once('.')
        .map(|(_, suffix)| suffix.to_ascii_lowercase());
    let mime = match (mime.as_str(), extension.as_deref()) {
        ("image/png", _) | ("", Some("png")) => "image/png",
        ("image/jpeg", _) | ("", Some("jpg" | "jpeg")) => "image/jpeg",
        ("image/svg+xml", _) | ("", Some("svg")) => "image/svg+xml",
        _ => {
            return Err(
                "Choose a PNG, JPEG, or SVG image for both the editor and PDF preview.".into(),
            );
        }
    };
    let data = read_data_url(&file)
        .await
        .map_err(|_| format!("Could not read {name}. Choose the file again."))?;
    let encoded = data.split_once(',').map_or("", |(_, encoded)| encoded);
    if encoded.is_empty()
        || (mime == "image/png" && !encoded.starts_with("iVBORw0KGgo"))
        || (mime == "image/jpeg" && !encoded.starts_with("/9j/"))
    {
        return Err(format!(
            "{name} could not be opened as an image. Check the file or choose another."
        ));
    }
    let data = format!("data:{mime};base64,{encoded}");
    let preview =
        HtmlImageElement::new().map_err(|_| "Could not open the image preview.".to_string())?;
    preview.set_src(&data);
    JsFuture::from(preview.decode()).await.map_err(|_| {
        format!("{name} could not be opened as an image. Check the file or choose another.")
    })?;
    Ok(PendingImage {
        name,
        data,
        file: Some(SendWrapper::new(file)),
    })
}

/// Reads the autosaved document, if there is one.
///
/// Storage is unavailable in some privacy modes; a failure there just means
/// starting from the sample document.
pub fn load(key: &str) -> Option<String> {
    let stored = web_sys::window()?
        .local_storage()
        .ok()??
        .get_item(key)
        .ok()?;
    stored.filter(|saved| !saved.is_empty())
}

pub fn save(key: &str, source: &str) {
    if let Some(Ok(Some(storage))) = web_sys::window().map(|window| window.local_storage()) {
        let _ = storage.set_item(key, source);
    }
}

/// Reads a desktop draft, accepting autosaves from earlier editor versions.
pub async fn load_draft(key: &str) -> Result<Option<String>, JsValue> {
    Ok(read_draft(key).await?.or_else(|| load(key)))
}

/// Stores a desktop draft in IndexedDB so it can include large embedded files.
pub async fn save_draft(key: &str, source: &str) -> Result<(), JsValue> {
    let database = open_draft_database().await?;
    let queued = (|| {
        let transaction =
            database.transaction_with_str_and_mode(DRAFTS, IdbTransactionMode::Readwrite)?;
        transaction
            .object_store(DRAFTS)?
            .put_with_key(&JsValue::from_str(source), &JsValue::from_str(key))?;
        Ok::<_, JsValue>(transaction)
    })();
    database.close();
    let transaction = queued?;
    let committed = JsFuture::from(Promise::new(&mut |resolve, reject| {
        transaction.set_oncomplete(Some(&resolve));
        transaction.set_onabort(Some(&reject));
    }))
    .await;
    transaction.set_oncomplete(None);
    transaction.set_onabort(None);
    committed.map_err(|event| transaction.error().map(JsValue::from).unwrap_or(event))?;

    // Keep the earlier autosave until the replacement has been committed.
    if let Some(Ok(Some(storage))) = web_sys::window().map(|window| window.local_storage()) {
        let _ = storage.remove_item(key);
    }
    Ok(())
}

async fn read_draft(key: &str) -> Result<Option<String>, JsValue> {
    let database = open_draft_database().await?;
    let request = database
        .transaction_with_str(DRAFTS)
        .and_then(|transaction| transaction.object_store(DRAFTS))
        .and_then(|store| store.get(&JsValue::from_str(key)));
    database.close();
    let value = request_result(&request?).await?;
    if value.is_undefined() {
        Ok(None)
    } else {
        value
            .as_string()
            .map(Some)
            .ok_or_else(|| JsValue::from_str("The saved draft is not text."))
    }
}

async fn open_draft_database() -> Result<IdbDatabase, JsValue> {
    let unavailable = || JsValue::from_str("IndexedDB is unavailable.");
    let request = web_sys::window()
        .ok_or_else(unavailable)?
        .indexed_db()?
        .ok_or_else(unavailable)?
        .open(DRAFT_DATABASE)?;
    let upgrade = request.clone();
    let initialize = Closure::<dyn FnMut()>::new(move || {
        let result = upgrade
            .result()
            .and_then(JsCast::dyn_into::<IdbDatabase>)
            .and_then(|database| database.create_object_store(DRAFTS));
        if result.is_err()
            && let Some(transaction) = upgrade.transaction()
        {
            let _ = transaction.abort();
        }
    });
    request.set_onupgradeneeded(Some(initialize.as_ref().unchecked_ref()));
    let database = request_result(&request).await;
    request.set_onupgradeneeded(None);
    database?.dyn_into()
}

async fn request_result(request: &IdbRequest) -> Result<JsValue, JsValue> {
    let ready = JsFuture::from(Promise::new(&mut |resolve, reject| {
        request.set_onsuccess(Some(&resolve));
        request.set_onerror(Some(&reject));
    }))
    .await;
    request.set_onsuccess(None);
    request.set_onerror(None);
    ready.map_err(|event| {
        request
            .error()
            .ok()
            .flatten()
            .map(JsValue::from)
            .unwrap_or(event)
    })?;
    request.result()
}

/// Triggers a browser download of `content`.
pub fn download(file_name: &str, mime: &str, content: &str) -> Option<()> {
    let document = web_sys::window()?.document()?;

    let parts = Array::new();
    parts.push(&content.into());
    let properties = BlobPropertyBag::new();
    properties.set_type(mime);
    let blob = Blob::new_with_str_sequence_and_options(&parts, &properties).ok()?;

    let url = Url::create_object_url_with_blob(&blob).ok()?;
    let anchor: HtmlAnchorElement = document.create_element("a").ok()?.dyn_into().ok()?;
    anchor.set_href(&url);
    anchor.set_download(file_name);
    anchor.click();

    // The object URL would pin the blob for the lifetime of the document.
    let _ = Url::revoke_object_url(&url);
    Some(())
}

/// Reads a picked `.adoc` file, handing the text to `on_load`.
pub fn read_file(file: &File, on_load: impl Fn(String) + 'static) -> Option<()> {
    let prefix = file.slice_with_f64_and_f64(0.0, 3.0).ok()?.array_buffer();
    let file = file.clone();
    spawn_local(async move {
        if let Ok(mut text) = read(&file, FileReader::read_as_text).await {
            if let Ok(prefix) = JsFuture::from(prefix).await
                && Uint8Array::new(&prefix).to_vec() == crate::line_ends::UTF8_BOM.as_bytes()
            {
                text.insert_str(0, crate::line_ends::UTF8_BOM);
            }
            on_load(text);
        }
    });
    Some(())
}

/// Reads a picked file as a `data:` URL, for embedding it in the document.
pub async fn read_data_url(file: &File) -> Result<String, JsValue> {
    read(file, FileReader::read_as_data_url).await
}

async fn read(
    file: &File,
    start: fn(&FileReader, &Blob) -> Result<(), JsValue>,
) -> Result<String, JsValue> {
    let reader = FileReader::new()?;
    let read = js_sys::Promise::new(&mut |resolve, reject| {
        let handle = reader.clone();
        let fail = reject.clone();
        let finished = Closure::once_into_js(move || {
            handle.set_onloadend(None);
            match handle.result().ok().and_then(|result| result.as_string()) {
                Some(text) => {
                    let _ = resolve.call1(&JsValue::UNDEFINED, &text.into());
                }
                None => {
                    let _ = fail.call0(&JsValue::UNDEFINED);
                }
            }
        });
        reader.set_onloadend(Some(finished.unchecked_ref()));
        if let Err(error) = start(&reader, file) {
            reader.set_onloadend(None);
            let _ = reject.call1(&JsValue::UNDEFINED, &error);
        }
    });
    JsFuture::from(read)
        .await?
        .as_string()
        .ok_or(JsValue::UNDEFINED)
}
