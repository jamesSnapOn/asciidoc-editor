use crate::{
    Config, files, hash, legacy_json,
    publishing::{self, Proof},
    templates::Catalog,
    token,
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
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    convert::Infallible,
    io::{Read, Seek, SeekFrom},
    net::TcpListener,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};
use tokio::{io::AsyncReadExt, runtime::Builder, sync::oneshot};
use tokio_util::io::ReaderStream;

type Request = hyper::Request<Bytes>;
type ResponseBox = Response<UnsyncBoxBody<Bytes, std::io::Error>>;

const MEDIA: &str = "/_ade-project/";
const PDF: &str = "/api/pdf-preview";
const TYPST: &str = "/api/typst-preview";
const PROJECT: &str = "/api/project";

/// Drop the handle to stop accepting requests for this project.
pub struct Service {
    url: String,
    _shutdown: oneshot::Sender<()>,
}
struct Host {
    cfg: Config,
    port: u16,
    catalog: Mutex<Catalog>,
    writes: Mutex<()>,
    renders: Mutex<()>,
    equation: Mutex<Option<(Value, Value)>>,
    start: Mutex<Option<String>>,
    cookie: Option<String>,
    language: Box<dyn Fn(bool) + Send + Sync>,
}
impl Service {
    pub fn start(
        mut cfg: Config,
        language: impl Fn(bool) + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        cfg.prepare()?;
        let listener = TcpListener::bind(("127.0.0.1", cfg.port))
            .map_err(|e| anyhow::anyhow!("Cannot bind port {}: {e}", cfg.port))?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let catalog = Mutex::new(Catalog::load(&cfg)?);
        let mut url = format!("http://127.0.0.1:{port}/");
        let desktop = cfg.runtime.is_some();
        let key = desktop.then(|| format!("/_start/{}", token()));
        if let Some(path) = &key {
            url.push_str(&path[1..]);
        }
        let host = Arc::new(Host {
            cfg,
            port,
            catalog,
            writes: Mutex::new(()),
            renders: Mutex::new(()),
            equation: Mutex::new(None),
            start: Mutex::new(key),
            cookie: desktop.then(|| format!("ade_{port}={}", token())),
            language: Box::new(language),
        });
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
        thread::Builder::new()
            .name("project-http".into())
            .spawn(move || {
                runtime.spawn(async move {
                    loop {
                        let Ok((socket, _)) = listener.accept().await else {
                            break;
                        };
                        let host = host.clone();
                        tokio::spawn(async move {
                            let service = service_fn(move |request| serve(host.clone(), request));
                            let _ = http1::Builder::new()
                                .timer(TokioTimer::new())
                                .serve_connection(TokioIo::new(socket), service)
                                .await;
                        });
                    }
                });
                let _ = runtime.block_on(closed);
                runtime.shutdown_timeout(Duration::from_secs(1));
            })?;
        Ok(Self {
            url,
            _shutdown: shutdown,
        })
    }
    pub fn url(&self) -> &str {
        &self.url
    }
}

async fn serve(
    host: Arc<Host>,
    request: hyper::Request<Incoming>,
) -> std::result::Result<ResponseBox, Infallible> {
    let (parts, stream) = request.into_parts();
    let mut req = Request::from_parts(parts, Bytes::new());
    let result = async {
        host.authorize(&req)?;
        if matches!(*req.method(), Method::POST | Method::PUT) {
            if req.headers().contains_key("transfer-encoding") {
                return Err(Error(411, "Missing content length".into()));
            }
            if req.uri().path() == "/api/writer-template"
                && length(&req).is_some_and(|len| len > 32768)
            {
                return Err(bad("Invalid template request"));
            }
            *req.body_mut() = stream.collect().await.map_err(bad)?.to_bytes();
        }
        tokio::task::spawn_blocking(move || host.route(&req))
            .await
            .map_err(|_| Error(500, "Project request failed.".into()))?
    }
    .await;
    let mut response =
        result.unwrap_or_else(|Error(code, msg)| json_response(code, json!({"error":msg})));
    for (name, value) in [
        ("cache-control", "no-store"),
        ("x-content-type-options", "nosniff"),
        ("cross-origin-resource-policy", "same-origin"),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    Ok(response)
}

struct Error(u16, String);
type Result<T = ResponseBox> = std::result::Result<T, Error>;
fn bad(msg: impl ToString) -> Error {
    Error(400, msg.to_string())
}
fn missing<E>(_: E) -> Error {
    Error(404, "The project file is unavailable.".into())
}
fn invalid(msg: impl ToString) -> Error {
    Error(422, msg.to_string())
}
fn forbidden() -> Error {
    Error(
        403,
        "This operation is unavailable for this session.".into(),
    )
}
fn reply(status: u16, mime: &str, data: impl Into<Vec<u8>>) -> ResponseBox {
    let bytes = Bytes::from(data.into());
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
fn json_response(status: u16, data: Value) -> ResponseBox {
    reply(
        status,
        "application/json",
        serde_json::to_vec(&data).unwrap(),
    )
}
fn get<'a>(req: &'a Request, name: &'static str) -> Option<&'a str> {
    req.headers().get(name)?.to_str().ok()
}
fn length(req: &Request) -> Option<usize> {
    get(req, "Content-Length")?.parse().ok()
}
fn query(s: &str) -> Result<HashMap<String, String>> {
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
impl Host {
    fn authorize(&self, req: &Request) -> Result<()> {
        let host = get(req, "Host").unwrap_or("");
        if !(["127.0.0.1", "localhost"].iter().any(|name| {
            host == format!("{name}:{}", self.port) || (self.port == 80 && host == *name)
        })) || get(req, "Origin").is_some_and(|o| o != format!("http://{host}"))
            || !matches!(
                get(req, "Sec-Fetch-Site"),
                None | Some("same-origin" | "none")
            )
        {
            return Err(forbidden());
        }
        Ok(())
    }
    fn route(&self, req: &Request) -> Result {
        let url = req.uri().path_and_query().map_or("/", |p| p.as_str());
        if let Some(cookie) = &self.cookie {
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
                return Ok(response);
            }
            if !get(req, "Cookie").is_some_and(|s| s.split(';').any(|v| v.trim() == cookie)) {
                return Err(forbidden());
            }
        }
        let (path, args) = url.split_once('?').unwrap_or((url, ""));
        match *req.method() {
            Method::GET | Method::HEAD => self.read(req, path, args),
            Method::PUT if url == "/api/project-file" => {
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
                let _lock = self.writes.lock().unwrap();
                files::document(&self.cfg.project_root, file).map_err(missing)?;
                let source = data["source"].as_str().unwrap().as_bytes();
                let revision = files::save(&self.cfg.project_root, file, rev, source)
                    .map_err(|e| Error(500, format!("Could not save the project file. {e}")))?
                    .ok_or_else(|| Error(409, "The project file changed on disk. Keep a copy of this draft and reopen the saved file.".into()))?;
                Ok(json_response(200, json!({"revision":revision})))
            }
            Method::POST => self.post(req, path),
            _ => Err(missing(())),
        }
    }

    fn read(&self, req: &Request, path: &str, args: &str) -> Result {
        let cfg = &self.cfg;
        let root = &cfg.project_root;
        if let Some(asset) = path.strip_prefix(MEDIA) {
            let path = percent_decode_str(asset).decode_utf8().map_err(missing)?;
            let mime = files::mime(&path).ok_or_else(|| missing(()))?;
            let mut file = files::open(root, &path).map_err(missing)?;
            let len = file.metadata().map_err(missing)?.len();
            let (mut code, mut count) = (200, len);
            let mut headers = hyper::HeaderMap::new();
            headers.insert(
                "content-security-policy",
                HeaderValue::from_static("sandbox"),
            );
            if !mime.starts_with("image/") {
                headers.insert("accept-ranges", HeaderValue::from_static("bytes"));
                if req.method() == &Method::GET
                    && get(req, "If-Range").is_none()
                    && let Some((a, b)) = get(req, "Range").and_then(|v| range(v, len))
                {
                    if a > b || a >= len {
                        code = 416;
                        count = 0;
                        headers.insert("content-range", format!("bytes */{len}").parse().unwrap());
                    } else {
                        code = 206;
                        count = b - a + 1;
                        file.seek(SeekFrom::Start(a)).map_err(missing)?;
                        headers.insert(
                            "content-range",
                            format!("bytes {a}-{b}/{len}").parse().unwrap(),
                        );
                    }
                }
            }
            let mut response = stream_file(file, count, code, mime);
            response.headers_mut().extend(headers);
            return Ok(response);
        }
        if !path.starts_with("/api/") {
            let name = percent_decode_str(path.strip_prefix('/').ok_or_else(|| missing(()))?)
                .decode_utf8()
                .map_err(missing)?;
            if name.is_empty() || name == "index.html" {
                let mut html = String::new();
                files::open(&cfg.dist, "index.html")
                    .map_err(missing)?
                    .read_to_string(&mut html)
                    .map_err(missing)?;
                let head = regex::Regex::new(r"(?i)<head(?:\s[^>]*)?>").unwrap();
                let html = head.replace(
                    &html,
                    r#"$0<meta name="asciidoc-project" content="/api/project">"#,
                );
                return Ok(reply(200, "text/html; charset=utf-8", html.into_owned()));
            }
            let file = files::open(&cfg.dist, &name).map_err(missing)?;
            let mime = match name.rsplit('.').next().unwrap() {
                "wasm" => "application/wasm",
                "js" | "mjs" => "text/javascript",
                "css" => "text/css",
                "json" => "application/json",
                "html" => "text/html",
                "woff2" => "font/woff2",
                "txt" => "text/plain",
                _ => files::mime(&name).unwrap_or("application/octet-stream"),
            };
            let len = file.metadata().map_err(missing)?.len();
            return Ok(stream_file(file, len, 200, mime));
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
        }
        if path == PROJECT {
            data["draftId"] = json!(hash(legacy_json(&json!([root, selected]))));
            data["assetsRoot"] = json!(MEDIA);
            data["projectName"] = json!(root.file_name().unwrap_or_default().to_string_lossy());
            data["projectBrowsing"] = json!(true);
            data["pdfPreview"] = json!(!cfg.no_pdf);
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
    fn post(&self, req: &Request, path: &str) -> Result {
        let cfg = &self.cfg;
        if cfg.runtime.is_some() && matches!(path, "/api/ui-language/sv" | "/api/ui-language/en") {
            (self.language)(path.ends_with("/sv"));
            return Ok(json_response(200, json!({})));
        }
        if cfg.no_pdf {
            return Err(missing(()));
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
