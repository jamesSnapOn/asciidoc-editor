use crate::{
    Config, config, files, hash, legacy_json,
    publishing::{self, Proof},
    templates::Catalog,
    token,
    user_settings::{self, SidePanel, UserSettings},
    versions, workspace,
};
use futures_util::TryStreamExt;
use http_body_util::{BodyExt, Full, StreamBody, combinators::UnsyncBoxBody};
use hyper::{
    Method, Response,
    body::{Bytes, Frame, Incoming},
    header::HeaderValue,
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    convert::Infallible,
    io::{Read, Seek, SeekFrom},
    net::TcpListener,
    path::Path,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    runtime::Builder,
    sync::{mpsc, oneshot},
};
use tokio_util::io::ReaderStream;

pub(crate) type Request = hyper::Request<Bytes>;
pub(crate) type ResponseBox = Response<UnsyncBoxBody<Bytes, std::io::Error>>;

const MEDIA: &str = "/_ade-project/";
const PDF: &str = "/api/pdf-preview";
const TYPST: &str = "/api/typst-preview";
const PROJECT: &str = "/api/project";
const PROJECT_FILE: &str = "/api/project-file";
const PROJECT_IMPORT: &str = "/api/project-import";
/// The largest file that can be copied into a project, in bytes.
pub(crate) const LARGEST_IMPORT: usize = 256 * 1024 * 1024;
const SETTINGS: &str = "/api/settings";

/// Held by a request that changes something. Others wait for it in the order in
/// which they came, and without a worker, so that reading goes on meanwhile.
pub(crate) type Turn = tokio::sync::Mutex<()>;

/// How long the changes that were sent can still take after the end. Several can
/// wait for a version, and Git alone may take ten minutes for one of its steps.
const LAST_CHANGES: Duration = Duration::from_secs(60 * 60);

/// Drop the handle to stop accepting requests for this project. The changes that
/// were sent before are still made, on a thread that nobody has to wait for.
pub struct Service {
    url: String,
    _shutdown: oneshot::Sender<()>,
}
struct Host {
    cfg: Config,
    gate: Gate,
    catalog: Mutex<Catalog>,
    writes: Arc<Turn>,
    renders: Mutex<()>,
    equation: Mutex<Option<(Value, Value)>>,
    language: Box<dyn Fn(bool) + Send + Sync>,
    versions: versions::Api,
}
impl Service {
    pub fn start(
        mut cfg: Config,
        language: impl Fn(bool) + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        cfg.prepare()?;
        let listener = bind(cfg.port)?;
        let catalog = Mutex::new(Catalog::load(&cfg)?);
        let (gate, url) = Gate::new(listener.local_addr()?.port(), cfg.runtime.is_some());
        let host = Arc::new(Host {
            cfg,
            gate,
            catalog,
            writes: Arc::default(),
            renders: Mutex::new(()),
            equation: Mutex::new(None),
            language: Box::new(language),
            versions: versions::Api::default(),
        });
        Ok(Self {
            url,
            _shutdown: listen(listener, "project-http", host)?,
        })
    }
    pub fn url(&self) -> &str {
        &self.url
    }
}

/// One loopback server: the project service or the launcher.
pub(crate) trait Handler: Send + Sync + 'static {
    fn gate(&self) -> &Gate;
    /// Checks a request before its body is read.
    fn check(&self, _req: &Request) -> Result<()> {
        Ok(())
    }
    /// What a request has to wait for, and then holds until it is answered.
    fn turn(&self, _req: &Request) -> Option<Arc<Turn>> {
        None
    }
    /// Answers an admitted request. It runs on a blocking thread.
    fn route(&self, req: &Request) -> Result;
}

/// Listens on this computer only. Port 0 takes a free port.
pub(crate) fn bind(port: u16) -> anyhow::Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", port)).map_err(|e| {
        anyhow::anyhow!("Cannot use port {port}: {e}. Choose another one with --port.")
    })
}

/// Accepts connections on `listener` until the returned sender is dropped.
pub(crate) fn listen(
    listener: TcpListener,
    name: &str,
    handler: Arc<impl Handler>,
) -> anyhow::Result<oneshot::Sender<()>> {
    listener.set_nonblocking(true)?;
    // Idle keep-alive connections must never occupy a filesystem worker.
    // Tauri and the CLI each own the lifetime of their project runtime.
    let runtime = Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(6)
        .build()?;
    let listener = {
        let _context = runtime.enter();
        tokio::net::TcpListener::from_std(listener)?
    };
    let (shutdown, closed) = oneshot::channel::<()>();
    // Every change has a copy of `busy` until it is made. Connections don't, so
    // that an idle one keeps nothing alive.
    let (busy, mut changes) = mpsc::channel::<()>(1);
    let sent = busy.downgrade();
    thread::Builder::new().name(name.into()).spawn(move || {
        let accepting = runtime.spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let (handler, sent) = (handler.clone(), sent.clone());
                tokio::spawn(async move {
                    let service =
                        service_fn(move |request| serve(handler.clone(), sent.clone(), request));
                    let _ = http1::Builder::new()
                        // A page that closes at once has still sent its request.
                        .half_close(true)
                        .timer(TokioTimer::new())
                        .serve_connection(TokioIo::new(socket), service)
                        .await;
                });
            }
        });
        runtime.block_on(async {
            let _ = closed.await;
            accepting.abort();
            // What a page sent last can still be on its way through a connection.
            tokio::time::sleep(Duration::from_millis(100)).await;
            drop(busy);
            let _ = tokio::time::timeout(LAST_CHANGES, changes.recv()).await;
        });
        runtime.shutdown_timeout(Duration::from_secs(1));
    })?;
    Ok(shutdown)
}

async fn serve(
    handler: Arc<impl Handler>,
    sent: mpsc::WeakSender<()>,
    request: hyper::Request<Incoming>,
) -> std::result::Result<ResponseBox, Infallible> {
    let (parts, stream) = request.into_parts();
    let mut req = Request::from_parts(parts, Bytes::new());
    let result = async {
        handler.gate().authorize(&req)?;
        let turn = handler.turn(&req);
        let busy = turn.as_ref().and_then(|_| sent.upgrade());
        if matches!(*req.method(), Method::POST | Method::PUT) {
            if req.headers().contains_key("transfer-encoding") {
                return Err(Error(411, "Missing content length".into()));
            }
            handler.check(&req)?;
            *req.body_mut() = stream.collect().await.map_err(bad)?.to_bytes();
        }
        if let Some(response) = handler.gate().admit(&req)? {
            return Ok(response);
        }
        // On its own, so that a page that closes doesn't take back what it sent.
        let work = tokio::spawn(async move {
            let turn = match turn {
                Some(turn) => Some(turn.lock_owned().await),
                None => None,
            };
            let work = move || {
                let (_turn, _busy) = (turn, busy);
                handler.route(&req)
            };
            tokio::task::spawn_blocking(work).await
        });
        let failed = |_| Error(500, "Project request failed.".into());
        work.await.map_err(failed)?.map_err(failed)?
    }
    .await;
    let mut response =
        result.unwrap_or_else(|Error(code, msg)| json_response(code, json!({"error":msg})));
    let headers = response.headers_mut();
    // Only what never changes says otherwise.
    headers
        .entry("cache-control")
        .or_insert(HeaderValue::from_static("no-store"));
    for (name, value) in [
        ("x-content-type-options", "nosniff"),
        ("cross-origin-resource-policy", "same-origin"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    Ok(response)
}

/// A whole page load that began on another port of this computer. In a browser,
/// the start screen hands over to a project this way. Frames, scripts and
/// pages on other sites don't match.
fn from_start_screen(req: &Request) -> bool {
    req.method() == Method::GET
        && get(req, "Sec-Fetch-Site") == Some("same-site")
        && get(req, "Sec-Fetch-Mode") == Some("navigate")
        && get(req, "Sec-Fetch-Dest") == Some("document")
}

/// Who may talk to a loopback server. Every request must name this server as
/// its host and origin. A desktop server also hands out one cookie, once, at
/// `/_start/<token>`, and then refuses requests without it.
pub(crate) struct Gate {
    port: u16,
    start: Mutex<Option<String>>,
    cookie: Option<String>,
}
impl Gate {
    /// The gate and the URL to open first.
    pub(crate) fn new(port: u16, desktop: bool) -> (Self, String) {
        let mut url = format!("http://127.0.0.1:{port}/");
        let key = desktop.then(|| format!("/_start/{}", token()));
        if let Some(path) = &key {
            url.push_str(&path[1..]);
        }
        let gate = Gate {
            port,
            start: Mutex::new(key),
            cookie: desktop.then(|| format!("ade_{port}={}", token())),
        };
        (gate, url)
    }
    fn authorize(&self, req: &Request) -> Result<()> {
        let host = get(req, "Host").unwrap_or("");
        if !(["127.0.0.1", "localhost"].iter().any(|name| {
            host == format!("{name}:{}", self.port) || (self.port == 80 && host == *name)
        })) || get(req, "Origin").is_some_and(|o| o != format!("http://{host}"))
            || !(matches!(
                get(req, "Sec-Fetch-Site"),
                None | Some("same-origin" | "none")
            ) || from_start_screen(req))
        {
            return Err(forbidden());
        }
        Ok(())
    }
    /// Answers the one-time start URL, or refuses a request without the cookie.
    fn admit(&self, req: &Request) -> Result<Option<ResponseBox>> {
        let Some(cookie) = &self.cookie else {
            return Ok(None);
        };
        let url = req.uri().path_and_query().map_or("/", |p| p.as_str());
        let mut start = self.start.lock().unwrap();
        if req.method() == Method::GET && start.as_deref() == Some(url) {
            *start = None;
            let mut response = reply(303, "text/plain", "");
            let headers = response.headers_mut();
            headers.insert("location", HeaderValue::from_static("/"));
            headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
            headers.insert(
                "set-cookie",
                format!("{cookie}; Path=/; HttpOnly; SameSite=Strict")
                    .parse()
                    .unwrap(),
            );
            return Ok(Some(response));
        }
        if !get(req, "Cookie").is_some_and(|s| s.split(';').any(|v| v.trim() == cookie)) {
            return Err(forbidden());
        }
        Ok(None)
    }
}

pub(crate) struct Error(pub(crate) u16, pub(crate) String);
pub(crate) type Result<T = ResponseBox> = std::result::Result<T, Error>;
pub(crate) fn bad(msg: impl ToString) -> Error {
    Error(400, msg.to_string())
}
pub(crate) fn missing<E>(_: E) -> Error {
    Error(404, "The project file is unavailable.".into())
}
/// Why a new file couldn't be written: a name to change, or a disk error.
fn unwritten(e: anyhow::Error) -> Error {
    if e.chain().any(|e| {
        e.is::<std::io::Error>() || {
            #[cfg(unix)]
            {
                e.is::<rustix::io::Errno>()
            }
            #[cfg(not(unix))]
            {
                false
            }
        }
    }) {
        Error(500, format!("Could not save the project file. {e}"))
    } else {
        bad(e)
    }
}
fn invalid(msg: impl ToString) -> Error {
    Error(422, msg.to_string())
}
pub(crate) fn forbidden() -> Error {
    Error(
        403,
        "This operation is unavailable for this session.".into(),
    )
}
pub(crate) fn reply(status: u16, mime: &str, data: impl Into<Vec<u8>>) -> ResponseBox {
    send(status, mime, data.into().into())
}
fn send(status: u16, mime: &str, bytes: Bytes) -> ResponseBox {
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Content-Length", bytes.len())
        .body(
            Full::new(bytes)
                .map_err(|never| match never {})
                .boxed_unsync(),
        )
        .unwrap()
}
fn stream_file(file: std::fs::File, count: u64, status: u16, mime: &str) -> ResponseBox {
    let file = tokio::fs::File::from_std(file).take(count);
    let stream = ReaderStream::with_capacity(file, 64 * 1024).map_ok(Frame::data);
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Content-Length", count)
        .body(StreamBody::new(stream).boxed_unsync())
        .unwrap()
}
pub(crate) fn json_response(status: u16, data: Value) -> ResponseBox {
    reply(
        status,
        "application/json",
        serde_json::to_vec(&data).unwrap(),
    )
}
pub(crate) fn get<'a>(req: &'a Request, name: &'static str) -> Option<&'a str> {
    req.headers().get(name)?.to_str().ok()
}
pub(crate) fn length(req: &Request) -> Option<usize> {
    get(req, "Content-Length")?.parse().ok()
}
pub(crate) fn query(s: &str) -> Result<HashMap<String, String>> {
    let mut map = HashMap::new();
    for (key, value) in form_urlencoded::parse(s.as_bytes()) {
        if map.insert(key.into_owned(), value.into_owned()).is_some() {
            return Err(bad("Duplicate query parameter"));
        }
    }
    Ok(map)
}
fn body(req: &Request, allowed: &[&str]) -> Result<Value> {
    if get(req, "Content-Type").and_then(|s| s.split(';').next()) != Some("application/json") {
        return Err(Error(415, "Send AsciiDoc source as JSON.".into()));
    }
    let size = length(req).ok_or_else(|| {
        if get(req, "Content-Length").is_some() {
            bad("Invalid length for UTF-8 source text")
        } else {
            Error(411, "Missing content length".into())
        }
    })?;
    let bytes = req.body();
    if bytes.len() != size {
        return Err(bad("Incomplete request"));
    }
    let payload: Value = serde_json::from_slice(bytes).map_err(bad)?;
    if !payload["source"].is_string()
        || !payload
            .as_object()
            .unwrap()
            .keys()
            .all(|k| k == "source" || allowed.contains(&k.as_str()))
    {
        return Err(bad("Unexpected source fields"));
    }
    Ok(payload)
}

fn range(value: &str, len: u64) -> Option<(u64, u64)> {
    let (unit, s) = value.split_once('=')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (start, end) = s.trim().split_once('-')?;
    if !start.bytes().chain(end.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let last = len.saturating_sub(1);
    if start.is_empty() {
        Some((len.saturating_sub(end.parse().ok()?), last))
    } else {
        Some((
            start.parse().ok()?,
            if end.is_empty() {
                last
            } else {
                last.min(end.parse().ok()?)
            },
        ))
    }
}
/// What a request for a media file gets: all of it, or the part of a video or
/// a sound that it asks for.
struct Part {
    code: u16,
    start: u64,
    count: u64,
    headers: hyper::HeaderMap,
}
impl Part {
    fn of(req: &Request, mime: &str, len: u64) -> Self {
        let (mut code, mut start, mut count) = (200, 0, len);
        let mut headers = hyper::HeaderMap::new();
        headers.insert(
            "content-security-policy",
            HeaderValue::from_static("sandbox"),
        );
        if !mime.starts_with("image/") {
            headers.insert("accept-ranges", HeaderValue::from_static("bytes"));
            if req.method() == Method::GET
                && get(req, "If-Range").is_none()
                && let Some((a, b)) = get(req, "Range").and_then(|v| range(v, len))
            {
                let content = if a > b || a >= len {
                    (code, count) = (416, 0);
                    format!("bytes */{len}")
                } else {
                    (code, start, count) = (206, a, b - a + 1);
                    format!("bytes {a}-{b}/{len}")
                };
                headers.insert("content-range", content.parse().unwrap());
            }
        }
        Self {
            code,
            start,
            count,
            headers,
        }
    }
}
/// Answers a request for a media file whose content is in the memory.
pub(crate) fn media(req: &Request, mime: &str, data: Bytes) -> ResponseBox {
    let part = Part::of(req, mime, data.len() as u64);
    let data = data.slice(part.start as usize..(part.start + part.count) as usize);
    let mut response = send(part.code, mime, data);
    response.headers_mut().extend(part.headers);
    response
}
impl Handler for Host {
    fn gate(&self) -> &Gate {
        &self.gate
    }
    fn check(&self, req: &Request) -> Result<()> {
        if req.uri().path() == "/api/writer-template" && length(req).is_some_and(|len| len > 32768)
        {
            return Err(bad("Invalid template request"));
        }
        if versions::Api::has(req.uri().path())
            && length(req).is_some_and(|len| len > versions::LARGEST_REQUEST)
        {
            return Err(Error(413, "The request is too large".into()));
        }
        if req.uri().path() == PROJECT_IMPORT {
            match length(req) {
                None => return Err(Error(411, "Missing content length".into())),
                Some(size) if size > LARGEST_IMPORT => {
                    return Err(Error(413, "Choose a file smaller than 256 MB.".into()));
                }
                _ => (),
            }
        }
        Ok(())
    }
    /// Every request that writes to the project or to the settings.
    fn turn(&self, req: &Request) -> Option<Arc<Turn>> {
        let path = req.uri().path();
        let changes = match *req.method() {
            Method::PUT => true,
            Method::POST => {
                matches!(path, PROJECT_FILE | PROJECT_IMPORT) || versions::Api::changes(path)
            }
            _ => false,
        };
        changes.then(|| self.writes.clone())
    }
    fn route(&self, req: &Request) -> Result {
        let url = req.uri().path_and_query().map_or("/", |p| p.as_str());
        let (path, args) = url.split_once('?').unwrap_or((url, ""));
        if versions::Api::has(path) {
            if !self.cfg.versions {
                return Err(missing(()));
            }
            return self
                .versions
                .answer(&self.cfg, &self.writes, req, path, args);
        }
        match *req.method() {
            Method::GET | Method::HEAD => self.read(req, path, args),
            Method::PUT if url == SETTINGS && self.cfg.settings.is_some() => self.put_settings(req),
            Method::PUT if url == PROJECT_FILE => {
                if self.cfg.read_only {
                    return Err(forbidden());
                }
                let data = body(req, &["document", "revision"])?;
                let rev = data["revision"]
                    .as_str()
                    .filter(|s| {
                        s.len() == 64
                            && s.bytes()
                                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    })
                    .ok_or_else(|| bad("Reopen the file to obtain its current revision."))?;
                let file = data["document"]
                    .as_str()
                    .ok_or_else(|| bad("Missing document"))?;
                files::document(&self.cfg.project_root, file).map_err(missing)?;
                let source = data["source"].as_str().unwrap().as_bytes();
                let revision = files::save(&self.cfg.project_root, file, rev, source)
                    .map_err(|e| Error(500, format!("Could not save the project file. {e}")))?
                    .ok_or_else(|| Error(409, "The project file changed on disk. Keep a copy of this draft and reopen the saved file.".into()))?;
                Ok(json_response(200, json!({"revision":revision})))
            }
            Method::POST if url == PROJECT_FILE => self.create(req),
            Method::POST if path == PROJECT_IMPORT => self.import(req, args),
            Method::POST => self.post(req, path),
            _ => Err(missing(())),
        }
    }
}
impl Host {
    fn read(&self, req: &Request, path: &str, args: &str) -> Result {
        let cfg = &self.cfg;
        let root = &cfg.project_root;
        if let Some(asset) = path.strip_prefix(MEDIA) {
            let path = percent_decode_str(asset).decode_utf8().map_err(missing)?;
            let mime = files::mime(&path).ok_or_else(|| missing(()))?;
            let mut file = files::open(root, &path).map_err(missing)?;
            let len = file.metadata().map_err(missing)?.len();
            let part = Part::of(req, mime, len);
            if part.start > 0 {
                file.seek(SeekFrom::Start(part.start)).map_err(missing)?;
            }
            let mut response = stream_file(file, part.count, part.code, mime);
            response.headers_mut().extend(part.headers);
            return Ok(response);
        }
        if !path.starts_with("/api/") {
            let name = dist_name(path)?;
            let mut metas = String::new();
            if is_index(&name) {
                metas.push_str(r#"<meta name="asciidoc-project" content="/api/project">"#);
                if let Some(file) = &cfg.settings {
                    metas.push_str(&settings_meta(&read_settings(file).unwrap_or_default()));
                }
            }
            return serve_dist(&cfg.dist, &name, &metas);
        }
        if path == SETTINGS {
            let file = cfg.settings.as_deref().ok_or_else(|| missing(()))?;
            // An unreadable file is left for the start screen to move aside.
            let settings = read_settings(file).unwrap_or_default();
            return Ok(json_response(200, shown_settings(&settings)));
        }
        let mut params = query(args)?;
        if path == "/api/project-files" {
            let from = params.remove("from").ok_or_else(|| bad("Missing owner"))?;
            let folder = params
                .remove("folder")
                .ok_or_else(|| bad("Missing folder"))?;
            let kind = match params.iter().next().map(|(k, v)| (k.as_str(), v.as_str())) {
                None => "",
                Some((k @ ("documents" | "images" | "artwork" | "resources"), "true"))
                    if params.len() == 1 =>
                {
                    k
                }
                Some(("media", k @ ("video" | "audio"))) if params.len() == 1 => k,
                _ => return Err(bad("Unexpected file filter")),
            };
            if cfg.read_only && matches!(kind, "" | "resources") {
                return Err(forbidden());
            }
            return Ok(json_response(
                200,
                files::list(root, &from, &folder, kind).map_err(missing)?,
            ));
        }
        let resource = path == "/api/project-resource";
        if path != PROJECT && !resource && (path != PDF || cfg.no_pdf) {
            return Err(missing(()));
        }
        let selected = if resource || !args.is_empty() {
            if params.len() != 2 {
                return Err(bad("Choose one included file"));
            }
            let owner = params.get("from").ok_or_else(|| bad("Missing owner"))?;
            let target = params.get("include").ok_or_else(|| bad("Missing target"))?;
            files::resolve(root, owner, target).map_err(missing)?
        } else {
            cfg.document.clone()
        };
        let mut bytes = Vec::new();
        if resource {
            if files::mime(&selected).is_some() {
                return Err(missing(()));
            }
            files::open(root, &selected)
                .map_err(missing)?
                .read_to_end(&mut bytes)
                .map_err(missing)?;
            return Ok(json_response(
                200,
                json!({"document":selected,"source":files::text(&bytes).map_err(|_|invalid("The included resource must be UTF-8 text."))?}),
            ));
        }
        files::document(root, &selected)
            .map_err(|_| {
                if args.is_empty() {
                    invalid("Reopen the project. Its selected file is no longer available.")
                } else {
                    missing(())
                }
            })?
            .read_to_end(&mut bytes)
            .map_err(missing)?;
        let source = std::str::from_utf8(&bytes)
            .map_err(|_| invalid("The source file must be UTF-8 AsciiDoc."))?;
        let mut base = MEDIA.to_owned();
        if let Some((dir, _)) = selected.rsplit_once('/') {
            for part in dir.split('/') {
                base.push_str(&encode(part));
                base.push('/');
            }
        }
        let mut fields = json!([
            root,
            selected,
            cfg.theme,
            cfg.themes_dir,
            cfg.fonts_dir,
            cfg.safe_mode,
            cfg.attribute,
            cfg.asciidoctor_pdf,
            cfg.working_directory
                .as_deref()
                .map_or_else(|| "None".into(), |p| p.to_string_lossy())
        ]);
        if !cfg.require.is_empty() {
            fields.as_array_mut().unwrap().push(json!(cfg.require));
        }
        let mut data = json!({"document":selected,"source":source,"id":hash(legacy_json(&fields)),"baseUrl":base,"projectComposition":true});
        if !cfg.read_only {
            data["revision"] = json!(hash(&bytes));
            data["projectEditing"] = json!(true);
            data["projectCreating"] = json!(true);
        }
        if path == PROJECT {
            data["draftId"] = json!(hash(legacy_json(&json!([root, selected]))));
            data["assetsRoot"] = json!(MEDIA);
            // Settings beside a single file aren't about it.
            data["projectName"] = json!(if cfg.versions {
                config::project_name(root)
            } else {
                config::folder_name(root)
            });
            data["projectBrowsing"] = json!(true);
            data["pdfPreview"] = json!(!cfg.no_pdf);
            if cfg.versions {
                data["projectVersions"] = json!(true);
            }
            if cfg.runtime.is_some() {
                data["composeOnOpen"] = json!(true);
                data["nativeMenu"] = json!(true);
            }
        }
        if !cfg.no_pdf {
            if cfg.typst_adapter.is_some() {
                data["typstPreview"] = json!(true);
            }
            for (key, on) in [
                ("diagramPreview", cfg.diagram()),
                ("graphvizPreview", cfg.graphviz()),
                ("mathematicalPreview", cfg.math()),
            ] {
                if on {
                    data[key] = json!(true)
                }
            }
            let catalog = self.catalog.lock().unwrap();
            if let Some(theme) = &cfg.theme {
                data["theme"] = json!(theme);
            }
            if !catalog.items.is_empty() {
                data["templates"] = json!(catalog.items);
            }
            for key in ["styles", "running_fields"] {
                if catalog.fixed[key].as_array().is_some_and(|v| !v.is_empty()) {
                    data[key] = catalog.fixed[key].clone();
                }
            }
        }
        Ok(json_response(200, data))
    }
    fn put_settings(&self, req: &Request) -> Result {
        let file = self.cfg.settings.as_deref().ok_or_else(|| missing(()))?;
        let Preferences {
            language,
            appearance,
            side_panel,
        } = preferences(req)?;
        let mut changed = false;
        let settings = change_settings(file, |settings| {
            changed = language.is_some_and(|v| v != settings.language);
            if let Some(v) = language {
                settings.language = v.into();
            }
            if let Some(v) = appearance {
                settings.appearance = v.into();
            }
            if side_panel.is_some() {
                settings.side_panel = side_panel;
            }
        })?;
        if changed {
            (self.language)(settings.language == "sv");
        }
        Ok(json_response(200, shown_settings(&settings)))
    }
    /// Writes a new document. An existing file is never replaced.
    fn create(&self, req: &Request) -> Result {
        if self.cfg.read_only {
            return Err(forbidden());
        }
        let data = body(req, &["document"])?;
        let file = data["document"]
            .as_str()
            .ok_or_else(|| bad("Missing document"))?;
        let source = data["source"].as_str().unwrap().as_bytes();
        let revision = files::create(&self.cfg.project_root, file, source)
            .map_err(unwritten)?
            .ok_or_else(|| {
                Error(
                    409,
                    "The project already has a file with this name. Choose another name.".into(),
                )
            })?;
        Ok(json_response(
            201,
            json!({"document": file, "revision": revision}),
        ))
    }
    /// Copies the request body into the project as a file.
    fn import(&self, req: &Request, args: &str) -> Result {
        if self.cfg.read_only {
            return Err(forbidden());
        }
        let params = query(args)?;
        let (Some(folder), Some(name), 2) =
            (params.get("folder"), params.get("name"), params.len())
        else {
            return Err(bad("Choose a folder and a file name"));
        };
        if length(req) != Some(req.body().len()) {
            return Err(bad("Incomplete request"));
        }
        let path =
            files::import(&self.cfg.project_root, folder, name, req.body()).map_err(unwritten)?;
        Ok(json_response(201, json!({"path": path})))
    }
    fn post(&self, req: &Request, path: &str) -> Result {
        let cfg = &self.cfg;
        if cfg.runtime.is_some() && matches!(path, "/api/ui-language/sv" | "/api/ui-language/en") {
            (self.language)(path.ends_with("/sv"));
            return Ok(json_response(200, json!({})));
        }
        if cfg.no_pdf {
            return Err(missing(()));
        }
        if let Some(message) = cfg.pdf_missing
            && !matches!(path, "/api/writer-template" | TYPST)
        {
            // The title check runs by itself. Without a publisher to compare
            // PDFs with, it has nothing to offer.
            if path == "/api/legacy-title" {
                return Ok(json_response(200, json!({"status": "blocked"})));
            }
            return Err(invalid(message));
        }
        match path {
            "/api/writer-template" => {
                if cfg.writer_templates.is_none() {
                    return Err(forbidden());
                }
                if !get(req, "Content-Type")
                    .is_some_and(|s| s.split(';').next() == Some("application/json"))
                    || !matches!(length(req), Some(1..=32768))
                {
                    return Err(bad("Invalid template request"));
                }
                let data = serde_json::from_slice(req.body()).map_err(bad)?;
                return Ok(json_response(
                    201,
                    self.catalog.lock().unwrap().save(cfg, &data).map_err(bad)?,
                ));
            }
            "/api/diagram-preview" if cfg.diagram() => {
                let data = body(req, &["kind"])?;
                let kind = match data.get("kind") {
                    None => "plantuml",
                    Some(v) => v.as_str().ok_or_else(|| bad("Invalid diagram"))?,
                };
                if kind == "graphviz" && !cfg.graphviz() {
                    return Err(missing(()));
                }
                let source = data["source"].as_str().unwrap();
                if !publishing::diagram_valid(kind, source) {
                    return Err(bad("The diagram is outside the visual editor's format."));
                }
                let _guard = self.renders.lock().unwrap();
                return Ok(json_response(200, cfg.draw(kind, source).map_err(invalid)?));
            }
            "/api/math-preview" if cfg.math() => {
                let data = body(req, &["notation", "layout"])?;
                if data["source"].as_str().unwrap().trim().is_empty()
                    || !matches!(data["notation"].as_str(), Some("asciimath" | "latexmath"))
                    || !matches!(data["layout"].as_str(), Some("inline" | "display"))
                {
                    return Err(bad("Invalid equation"));
                }
                let mut cache = self.equation.lock().unwrap();
                if let Some((key, value)) = &*cache
                    && *key == data
                {
                    return Ok(json_response(200, value.clone()));
                }
                let value = cfg.equation(data.clone()).map_err(invalid)?;
                *cache = Some((data, value.clone()));
                return Ok(json_response(200, value));
            }
            TYPST if cfg.typst_adapter.is_some() => (),
            PDF | "/api/legacy-title" => (),
            _ => return Err(missing(())),
        }
        let data = body(
            req,
            &[
                "document",
                "file",
                "projectDocument",
                if path == "/api/legacy-title" {
                    "scope"
                } else {
                    "variant"
                },
            ],
        )?;
        if data.get("file").is_some() && data.get("projectDocument").is_some() {
            return Err(bad("Choose one document"));
        }
        if data.get("file").is_some() && cfg.read_only {
            return Err(forbidden());
        }
        let file = match data.get("file").or_else(|| data.get("projectDocument")) {
            None => &cfg.document,
            Some(v) => v.as_str().ok_or_else(|| missing(()))?,
        };
        files::document(&cfg.project_root, file).map_err(missing)?;
        let draft = match data.get("document") {
            None => None,
            Some(v) => Some(
                v.as_str()
                    .filter(|s| files::draft(s))
                    .ok_or_else(|| bad("Invalid draft filename"))?,
            ),
        };
        let proof = Proof {
            cfg,
            source: data["source"].as_str().unwrap(),
            file,
            draft,
        };
        let _guard = self.renders.lock().unwrap();
        if path == "/api/legacy-title" {
            if !data["scope"].is_null() && data["scope"] != "headings" {
                return Err(bad("Invalid scope"));
            }
            return Ok(json_response(
                200,
                proof.legacy(data["scope"] == "headings").map_err(invalid)?,
            ));
        }
        let args = match data.get("variant") {
            None => vec![],
            Some(v) => publishing::variants(proof.source, v).map_err(bad)?,
        };
        let (bytes, mut message) = if path == TYPST {
            proof.typst(&args)
        } else {
            proof.render(&args)
        }
        .map_err(invalid)?;
        let mut response = reply(200, "application/pdf", bytes);
        if !message.is_empty() {
            if message.len() > 4096 {
                message.truncate(message.floor_char_boundary(4096));
                message.push('…');
            }
            response.headers_mut().insert(
                "x-asciidoc-publishing-diagnostics",
                encode(&message).parse().unwrap(),
            );
        }
        Ok(response)
    }
}
/// The URL path as a name inside the web build: decoded, without the leading `/`.
pub(crate) fn dist_name(path: &str) -> Result<String> {
    let name = path.strip_prefix('/').ok_or_else(|| missing(()))?;
    Ok(percent_decode_str(name)
        .decode_utf8()
        .map_err(missing)?
        .into_owned())
}
/// True for the names that serve the editor page.
pub(crate) fn is_index(name: &str) -> bool {
    name.is_empty() || name == "index.html"
}
/// Serves a file of the web build. The page itself gets `metas` at the start of its head.
pub(crate) fn serve_dist(dist: &Path, name: &str, metas: &str) -> Result {
    if is_index(name) {
        let mut html = String::new();
        files::open(dist, "index.html")
            .map_err(missing)?
            .read_to_string(&mut html)
            .map_err(missing)?;
        let head = regex::Regex::new(r"(?i)<head(?:\s[^>]*)?>").unwrap();
        let html = head.replace(&html, |caps: &regex::Captures| {
            format!("{}{metas}", &caps[0])
        });
        return Ok(reply(200, "text/html; charset=utf-8", html.into_owned()));
    }
    let file = files::open(dist, name).map_err(missing)?;
    let mime = match name.rsplit('.').next().unwrap() {
        "wasm" => "application/wasm",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "html" => "text/html",
        "woff2" => "font/woff2",
        "txt" => "text/plain",
        _ => files::mime(name).unwrap_or("application/octet-stream"),
    };
    let len = file.metadata().map_err(missing)?.len();
    Ok(stream_file(file, len, 200, mime))
}
/// The settings file, or an error when it is missing, unreadable or newer.
pub(crate) fn read_settings(file: &Path) -> std::result::Result<UserSettings, String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    user_settings::parse(&text)
}
/// Reads the settings file again, changes it and saves it at once. One that
/// can't be read is left for the start screen to move aside.
pub(crate) fn change_settings(
    file: &Path,
    edit: impl FnOnce(&mut UserSettings),
) -> Result<UserSettings> {
    let mut settings = match std::fs::read_to_string(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => UserSettings::default(),
        text => text
            .map_err(|e| e.to_string())
            .and_then(|text| user_settings::parse(&text))
            .map_err(|_| {
                Error(
                    409,
                    "The settings file cannot be read, so it was left unchanged.".into(),
                )
            })?,
    };
    edit(&mut settings);
    workspace::save_settings(file, &settings)
        .map_err(|e| Error(500, format!("Could not save the settings. {e}")))?;
    Ok(settings)
}
/// The part of the settings a project window sees. The project list stays private,
/// so one project window never learns the paths of the user's other projects.
fn shown_settings(settings: &UserSettings) -> Value {
    let mut shown = json!({"language": settings.language, "appearance": settings.appearance});
    if let Some(side_panel) = settings.side_panel {
        shown["sidePanel"] = json!(side_panel);
    }
    shown
}
/// The page's `asciidoc-settings` meta: everything but the project list.
pub(crate) fn settings_meta(settings: &UserSettings) -> String {
    format!(
        r#"<meta name="asciidoc-settings" content="{}">"#,
        attribute(&shown_settings(settings).to_string())
    )
}
/// A JSON object body with exactly the named fields.
pub(crate) fn fields(req: &Request, names: &[&str]) -> Result<Map<String, Value>> {
    if get(req, "Content-Type").and_then(|s| s.split(';').next()) != Some("application/json") {
        return Err(Error(415, "Send JSON.".into()));
    }
    if length(req) != Some(req.body().len()) {
        return Err(bad("Incomplete request"));
    }
    let Ok(Value::Object(map)) = serde_json::from_slice(req.body()) else {
        return Err(bad("Send a JSON object"));
    };
    if map.len() != names.len() || !names.iter().all(|n| map.contains_key(*n)) {
        return Err(bad("Unexpected request fields"));
    }
    Ok(map)
}
/// The settings that a page may change. Each one it leaves out stays as it is.
#[derive(Default)]
pub(crate) struct Preferences {
    pub language: Option<&'static str>,
    pub appearance: Option<&'static str>,
    pub side_panel: Option<SidePanel>,
}
/// Reads a JSON request that changes one or more settings.
pub(crate) fn preferences(req: &Request) -> Result<Preferences> {
    if get(req, "Content-Type").and_then(|s| s.split(';').next()) != Some("application/json") {
        return Err(Error(415, "Send the settings as JSON.".into()));
    }
    if length(req) != Some(req.body().len()) {
        return Err(bad("Incomplete request"));
    }
    let data: Value = serde_json::from_slice(req.body()).map_err(bad)?;
    let fields = data
        .as_object()
        .filter(|map| !map.is_empty())
        .ok_or_else(|| bad("Send a language, an appearance or side panel sizes"))?;
    let pick = |value: &Value, options: &[&'static str]| {
        options.iter().copied().find(|o| value.as_str() == Some(o))
    };
    let mut found = Preferences::default();
    for (key, value) in fields {
        let known = match key.as_str() {
            "language" => {
                found.language = pick(value, &["en", "sv"]);
                found.language.is_some()
            }
            "appearance" => {
                found.appearance = pick(value, &["auto", "light", "dark"]);
                found.appearance.is_some()
            }
            "sidePanel" => {
                found.side_panel = serde_json::from_value(value.clone())
                    .ok()
                    .filter(SidePanel::is_valid);
                found.side_panel.is_some()
            }
            _ => false,
        };
        if !known {
            return Err(bad(format!("Invalid setting: {key}")));
        }
    }
    Ok(found)
}
/// Escapes text for a double-quoted HTML attribute.
fn attribute(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn encode(s: &str) -> String {
    utf8_percent_encode(
        s,
        const {
            &NON_ALPHANUMERIC
                .remove(b'.')
                .remove(b'-')
                .remove(b'_')
                .remove(b'~')
        },
    )
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpStream,
        sync::mpsc::{Receiver, Sender, channel},
    };

    /// Every `PUT` waits for a word from the test, and `/panic` then panics.
    struct Slow {
        gate: Gate,
        turn: Arc<Turn>,
        began: Mutex<Sender<String>>,
        go_on: Mutex<Receiver<()>>,
    }
    impl Handler for Slow {
        fn gate(&self) -> &Gate {
            &self.gate
        }
        fn turn(&self, req: &Request) -> Option<Arc<Turn>> {
            (req.method() == Method::PUT).then(|| self.turn.clone())
        }
        fn route(&self, req: &Request) -> Result {
            if req.method() == Method::PUT {
                let path = req.uri().path().to_owned();
                let panics = path == "/panic";
                self.began.lock().unwrap().send(path).unwrap();
                let wait = Duration::from_secs(20);
                self.go_on.lock().unwrap().recv_timeout(wait).unwrap();
                assert!(!panics, "as the test wants");
            }
            Ok(reply(200, "text/plain", ""))
        }
    }

    fn send_to(port: u16, method: &str, path: &str) -> TcpStream {
        send_body(port, method, path, "")
    }

    fn send_body(port: u16, method: &str, path: &str, body: &str) -> TcpStream {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let wait = Some(Duration::from_secs(10));
        stream.set_read_timeout(wait).unwrap();
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(head.as_bytes()).unwrap();
        stream
    }

    fn code(mut stream: TcpStream) -> String {
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        text[9..12].to_owned()
    }

    /// The port, the handle that stops it, the changes that began, and the word
    /// that lets one of them go on.
    fn slow() -> (u16, oneshot::Sender<()>, Receiver<String>, Sender<()>) {
        let listener = bind(0).unwrap();
        let port = listener.local_addr().unwrap().port();
        let ((began, begun), (go, go_on)) = (channel(), channel());
        let slow = Slow {
            gate: Gate::new(port, false).0,
            turn: Arc::default(),
            began: Mutex::new(began),
            go_on: Mutex::new(go_on),
        };
        let shutdown = listen(listener, "slow", Arc::new(slow)).unwrap();
        (port, shutdown, begun, go)
    }

    #[test]
    fn waiting_changes_leave_room_for_reading_and_survive_a_failure() {
        let (port, _shutdown, begun, go) = slow();
        let next = || begun.recv_timeout(Duration::from_secs(10)).unwrap();

        let first = send_to(port, "PUT", "/panic");
        assert_eq!(next(), "/panic");
        // The page that sent this one doesn't wait for the answer.
        drop(send_to(port, "PUT", "/closed"));
        let paths: Vec<String> = (0..12).map(|number| format!("/{number}")).collect();
        let others: Vec<_> = paths
            .iter()
            .map(|path| {
                let stream = send_to(port, "PUT", path);
                // An answer to a later request tells that this one has come.
                assert_eq!(code(send_to(port, "GET", "/")), "200");
                stream
            })
            .collect();
        assert!(begun.try_recv().is_err(), "two changes at once");

        go.send(()).unwrap();
        assert_eq!(code(first), "500");
        let mut order = Vec::new();
        for _ in 0..13 {
            order.push(next());
            go.send(()).unwrap();
        }
        assert_eq!(order[0], "/closed");
        assert_eq!(order[1..], paths);
        for stream in others {
            assert_eq!(code(stream), "200");
        }
    }
    #[test]
    fn changes_that_were_sent_are_finished_after_the_end() {
        let (port, shutdown, begun, go) = slow();
        let next = || begun.recv_timeout(Duration::from_secs(10));
        // A page keeps a connection open, and another request never gets whole.
        let _idle = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let running = send_to(port, "PUT", "/0");
        assert_eq!(next().unwrap(), "/0");
        // The window is gone, and with it everyone who waits for an answer.
        for number in 1..4 {
            drop(send_to(port, "PUT", &format!("/{number}")));
            assert_eq!(code(send_to(port, "GET", "/")), "200");
        }
        drop(running);
        drop(shutdown);
        // Longer than the runtime waits for its workers.
        thread::sleep(Duration::from_millis(1500));
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
        for number in 1..4 {
            go.send(()).unwrap();
            assert_eq!(next().as_deref(), Ok(&*format!("/{number}")));
        }
        go.send(()).unwrap();
        // Then nothing is left of it.
        let end = begun.recv_timeout(Duration::from_secs(10));
        assert_eq!(end, Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
    }

    #[cfg(unix)]
    #[test]
    fn a_document_saved_behind_a_version_is_written_after_the_window_closed() {
        use clap::Parser;
        use std::{fs, os::unix::fs::PermissionsExt, time::Instant};
        let Some(git) = crate::config::find(Path::new("git")) else {
            eprintln!("Skipped: needs git");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let place = |name: &str| dir.path().join(name);
        for name in ["home", "dist", "Field notes/parts"] {
            fs::create_dir_all(place(name)).unwrap();
        }
        fs::write(place("dist/index.html"), "<head></head>").unwrap();
        let document = place("Field notes/parts/a.asc");
        fs::write(&document, "= A\n").unwrap();
        // It has a home of its own, and waits in the middle of a version.
        let program = place("slow-git");
        let script = format!(
            "#!/bin/sh\nexport HOME='{0}/home'\nunset XDG_CONFIG_HOME\n\
             case \" $* \" in *\" commit-tree \"*)\n\
             if [ -e '{0}/pause' ]; then : > '{0}/paused'; n=0\n\
             while [ -e '{0}/pause' ] && [ $n -lt 600 ]; do n=$((n+1)); sleep 0.05; done; fi\n\
             esac\nexec '{1}' \"$@\"\n",
            dir.path().display(),
            git.display()
        );
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let until = |what: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !what() {
                assert!(start.elapsed() < Duration::from_secs(20));
                thread::sleep(Duration::from_millis(10));
            }
        };

        let mut cfg = Config::try_parse_from([
            "editor",
            "--project-root",
            place("Field notes").to_str().unwrap(),
            "--document",
            "parts/a.asc",
            "--no-pdf",
            "--port",
            "0",
        ])
        .unwrap();
        cfg.dist = place("dist");
        cfg.git = Some(program);
        let service = Service::start(cfg, |_| {}).unwrap();
        let port = service.url().trim_end_matches('/').rsplit(':').next();
        let port: u16 = port.unwrap().parse().unwrap();
        let start = r#"{"projectName":"Notes","name":"Kim","email":""}"#;
        let start = send_body(port, "POST", "/api/versions/start", start);
        assert_eq!(code(start), "201");
        fs::write(&document, "= A2\n").unwrap();
        fs::write(place("pause"), "").unwrap();
        let save = r#"{"note":"Two","files":["parts/a.asc"],"mark":null}"#;
        let save = send_body(port, "POST", "/api/versions/save", save);
        until(&|| place("paused").exists());
        let revision = crate::hash("= A2\n");
        let put = json!({"document": "parts/a.asc", "source": "= A3\n", "revision": revision});
        let put = send_body(port, "PUT", PROJECT_FILE, &put.to_string());
        assert_eq!(code(send_to(port, "GET", PROJECT)), "200");

        drop((save, put, service));
        thread::sleep(Duration::from_millis(1500));
        assert_eq!(fs::read_to_string(&document).unwrap(), "= A2\n");
        fs::remove_file(place("pause")).unwrap();
        until(&|| fs::read_to_string(&document).unwrap() == "= A3\n");
    }
}
