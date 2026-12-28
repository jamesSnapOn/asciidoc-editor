//! The launcher: a loopback server with no project folder.
//!
//! It serves the web build's start screen and the `/api/workspace` API, and it
//! reads and writes the user settings file. It never serves project files. To
//! open a project it asks a [`Desktop`] to start a project service for that one
//! folder.
use crate::{
    Config,
    config::{self, folder_name},
    files,
    http::{
        self, Error, Gate, Handler, Request, Result, bad, fields, json_response, length, missing,
    },
    project_config::{self, FILE_NAME},
    token,
    user_settings::{ProjectEntry, Source, UserSettings, Writer},
    versions::{Git, Problem, Versions, check_writer},
    workspace,
};
use anyhow::{Context, ensure};
use hyper::Method;
use percent_encoding::percent_decode_str;
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
};
use tokio::sync::oneshot;

const WORKSPACE: &str = "/api/workspace";
const PROJECTS: &str = "/api/workspace/projects/";
/// The largest request body the launcher reads. Its requests carry a title and
/// a writer, a token or a document name.
const MAX_BODY: usize = 16 * 1024;
const NO_DOCUMENTS: &str =
    "This folder has no AsciiDoc documents (.adoc, .asc, .asciidoc, .ad or .txt).";

/// Why the launcher asks for a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderPurpose {
    /// Open an existing folder as a project.
    Open,
    /// Choose the folder to create a new project in.
    CreateIn,
    /// Find a listed project that has moved.
    Locate,
}

/// What the desktop app does for the launcher: native dialogs and project windows.
/// Each method may block until the writer answers.
pub trait Desktop: Send + Sync + 'static {
    /// A folder, or `None` when the writer cancels.
    fn choose_folder(&self, purpose: FolderPurpose) -> Option<PathBuf>;
    /// An AsciiDoc file, or `None` when the writer cancels.
    fn choose_file(&self) -> Option<PathBuf>;
    /// Asks whether to trust the folder. Publishing runs the project's own code.
    fn confirm_trust(&self, root: &Path) -> bool;
    /// Starts a project service for `root` and shows it. The result is a URL
    /// for the start screen to navigate to, or `None` when the desktop opened
    /// its own window. An error is shown to the writer.
    fn open_project(
        &self,
        root: &Path,
        document: &str,
    ) -> std::result::Result<Option<String>, String>;
    /// Starts a service for one AsciiDoc file, not a project, and shows it. A
    /// project dot file in its folder is ignored, and the file is never added to
    /// the project list. The result is as for [`Desktop::open_project`].
    fn open_file(&self, file: &Path) -> std::result::Result<Option<String>, String>;
    /// The writer changed the language.
    fn language(&self, swedish: bool);
}

/// Drop the handle to stop the launcher.
pub struct Launcher {
    url: String,
    _shutdown: oneshot::Sender<()>,
}

impl Launcher {
    /// Serves the start screen from `dist` on a free loopback port. `settings`
    /// is the user settings file. It's created on the first change. `runtime`
    /// is the folder that [`Config::for_project`] gets. The URL works once, in
    /// the desktop app's own window.
    pub fn start(
        dist: PathBuf,
        settings: PathBuf,
        runtime: PathBuf,
        desktop: Arc<dyn Desktop>,
    ) -> anyhow::Result<Self> {
        let git = LazyLock::new(Box::new(move || Git::find(None, Some(&runtime))) as Search);
        Self::listen(dist, settings, desktop, git, 0, true)
    }

    /// Serves the start screen with the web build and on the port of `config`,
    /// for the browser on this computer. The URL is the bare address, so it can
    /// be opened again. Pages from other sites are refused, as they are by a
    /// project service without a window.
    pub fn serve(
        config: &Config,
        settings: PathBuf,
        desktop: Arc<dyn Desktop>,
    ) -> anyhow::Result<Self> {
        let (named, runtime) = (config.git.clone(), config.runtime.clone());
        let find = move || Git::find(named.as_deref(), runtime.as_deref());
        let git = LazyLock::new(Box::new(find) as Search);
        let dist = config.dist.clone();
        Self::listen(dist, settings, desktop, git, config.port, false)
    }

    fn listen(
        dist: PathBuf,
        settings: PathBuf,
        desktop: Arc<dyn Desktop>,
        git: FoundGit,
        port: u16,
        window: bool,
    ) -> anyhow::Result<Self> {
        let dist = dunce::canonicalize(&dist).context(config::NO_BUILD)?;
        ensure!(
            dist.join("index.html").is_file(),
            "The editor build is missing index.html"
        );
        let settings = std::path::absolute(settings)?;
        let listener = http::bind(port)?;
        let (gate, url) = Gate::new(listener.local_addr()?.port(), window);
        let state = Arc::new(State {
            gate,
            dist,
            settings,
            desktop,
            git,
            work: Mutex::new(()),
            pending: Mutex::new(HashMap::new()),
        });
        Ok(Self {
            url,
            _shutdown: http::listen(listener, "launcher-http", state)?,
        })
    }

    /// The URL to open first.
    pub fn url(&self) -> &str {
        &self.url
    }
}

type Search = Box<dyn FnOnce() -> std::result::Result<Git, &'static str> + Send>;
type FoundGit = LazyLock<std::result::Result<Git, &'static str>, Search>;

struct State {
    gate: Gate,
    dist: PathBuf,
    settings: PathBuf,
    desktop: Arc<dyn Desktop>,
    /// The Git that project services use too. Looking for it starts programs,
    /// so it happens once, when the page first asks for the list.
    git: FoundGit,
    /// Serializes the launcher's own changes. The settings file is read again
    /// under it before every change, because project services also write it.
    work: Mutex<()>,
    /// Folders waiting for the writer to choose a main document, by token.
    pending: Mutex<HashMap<String, Pending>>,
}

/// A folder chosen in a dialog that has no dot file yet.
struct Pending {
    root: PathBuf,
    listing: Listing,
}

/// How an opened folder goes into the project list.
#[derive(Clone)]
struct Listing {
    /// The entry to update. `None` adds a new entry.
    id: Option<String>,
    name: String,
    /// The main document remembered for a folder without a dot file.
    document: Option<String>,
    trusted: bool,
}

/// The answer to every request that may open a project.
enum Outcome {
    Cancelled,
    Opened(Option<String>),
    Configure {
        token: String,
        candidates: Vec<String>,
        suggested: Option<String>,
    },
    Refused(String),
}

impl Outcome {
    fn json(self) -> Value {
        match self {
            Outcome::Cancelled => json!({"status": "cancelled"}),
            Outcome::Opened(navigate) => json!({"status": "opened", "navigate": navigate}),
            Outcome::Configure {
                token,
                candidates,
                suggested,
            } => json!({
                "status": "configure",
                "token": token,
                "candidates": candidates,
                "suggested": suggested,
            }),
            Outcome::Refused(message) => json!({"status": "refused", "message": message}),
        }
    }
}

impl Handler for State {
    fn gate(&self) -> &Gate {
        &self.gate
    }

    fn check(&self, req: &Request) -> Result<()> {
        if length(req).is_some_and(|len| len > MAX_BODY) {
            return Err(bad("The request is too large"));
        }
        Ok(())
    }

    fn route(&self, req: &Request) -> Result {
        let path = req.uri().path();
        let method = req.method();
        if path == WORKSPACE && matches!(*method, Method::GET | Method::HEAD) {
            return Ok(json_response(
                200,
                self.workspace(workspace::load_settings(&self.settings)),
            ));
        }
        if path == "/api/workspace/settings" && method == Method::PUT {
            return self.preferences(req);
        }
        if let Some(rest) = path.strip_prefix(PROJECTS) {
            let (id, action) = match rest.split_once('/') {
                Some((id, action)) => (id, Some(action)),
                None => (rest, None),
            };
            let id = percent_decode_str(id).decode_utf8().map_err(missing)?;
            let outcome = match (method, action) {
                (&Method::POST, Some("open")) => self.open_entry(&id),
                (&Method::POST, Some("locate")) => self.locate(&id),
                (&Method::DELETE, None) => return self.remove(&id),
                _ => return Err(missing(())),
            };
            return Ok(json_response(200, outcome.json()));
        }
        let outcome = match (method, path) {
            (&Method::POST, "/api/workspace/open-folder") => self.open_folder(),
            (&Method::POST, "/api/workspace/open-file") => self.open_file(),
            (&Method::POST, "/api/workspace/create") => {
                let data = fields(req, &["title"])
                    .or_else(|_| fields(req, &["title", "name", "email"]))?;
                let title = data["title"].as_str().ok_or_else(|| bad("Send a title"))?;
                let writer = match (data.get("name"), data.get("email")) {
                    (None, None) => None,
                    (Some(Value::String(name)), Some(Value::String(email))) => Some(Writer {
                        name: name.trim().into(),
                        email: email.trim().into(),
                    }),
                    _ => return Err(bad("Send a name and an email")),
                };
                self.create(title, writer)
            }
            (&Method::POST, "/api/workspace/configure") => {
                let data = fields(req, &["token", "document", "save"])?;
                let (Some(token), Some(document), Some(save)) = (
                    data["token"].as_str(),
                    data["document"].as_str(),
                    data["save"].as_bool(),
                ) else {
                    return Err(bad("Send a token, a document and save"));
                };
                self.configure(token, document, save)
            }
            (&Method::GET | &Method::HEAD, _)
                if !path.starts_with("/api/") && !path.starts_with("/_ade-project/") =>
            {
                return self.page(path);
            }
            _ => return Err(missing(())),
        };
        Ok(json_response(200, outcome.json()))
    }
}

impl State {
    fn page(&self, path: &str) -> Result {
        let name = http::dist_name(path)?;
        let mut metas = String::new();
        if http::is_index(&name) {
            metas.push_str(r#"<meta name="asciidoc-launcher" content="/api/workspace">"#);
            let settings = http::read_settings(&self.settings).unwrap_or_default();
            metas.push_str(&http::settings_meta(&settings));
        }
        http::serve_dist(&self.dist, &name, &metas)
    }

    /// The settings, with whether each listed project can be reached now and
    /// whether a new project can have versions.
    fn workspace(&self, settings: UserSettings) -> Value {
        let available: Map<String, Value> = settings
            .projects
            .iter()
            .map(|p| {
                let here = match &p.source {
                    Source::Folder { path } => Path::new(path).is_dir(),
                    Source::Browser { .. } => false,
                };
                (p.id.clone(), Value::Bool(here))
            })
            .collect();
        json!({"settings": settings, "available": available, "versions": self.git.is_ok()})
    }

    /// Reads the settings file again, changes it and saves it at once. An
    /// unreadable file that could not be moved aside is never overwritten.
    fn change(&self, edit: impl FnOnce(&mut UserSettings) -> bool) -> Result<UserSettings> {
        let mut settings =
            workspace::settings_to_change(&self.settings).map_err(|message| Error(409, message))?;
        if edit(&mut settings) {
            workspace::save_settings(&self.settings, &settings)
                .map_err(|e| Error(500, format!("Could not save the settings. {e}")))?;
        }
        Ok(settings)
    }

    fn preferences(&self, req: &Request) -> Result {
        let http::Preferences { language, appearance, side_panel } = http::preferences(req)?;
        let _work = self.work.lock().unwrap();
        let mut changed = false;
        let settings = self.change(|s| {
            if let Some(v) = language {
                changed = s.language != v;
                s.language = v.into();
            }
            if let Some(v) = appearance {
                s.appearance = v.into();
            }
            if side_panel.is_some() {
                s.side_panel = side_panel;
            }
            true
        })?;
        if changed {
            self.desktop.language(settings.language == "sv");
        }
        Ok(json_response(200, self.workspace(settings)))
    }

    fn remove(&self, id: &str) -> Result {
        let _work = self.work.lock().unwrap();
        let settings = self.change(|s| s.remove(id))?;
        Ok(json_response(200, self.workspace(settings)))
    }

    fn open_folder(&self) -> Outcome {
        let _work = self.work.lock().unwrap();
        let Some(chosen) = self.desktop.choose_folder(FolderPurpose::Open) else {
            return Outcome::Cancelled;
        };
        let root = match folder(&chosen) {
            Ok(root) => root,
            Err(message) => return Outcome::Refused(message),
        };
        let settings = workspace::load_settings(&self.settings);
        let listing = match settings.find_source(&source(&root)) {
            Some(entry) => Listing {
                id: Some(entry.id.clone()),
                name: entry.name.clone(),
                document: entry.document.clone(),
                trusted: entry.trusted,
            },
            None => Listing {
                id: None,
                name: folder_name(&root),
                document: None,
                trusted: false,
            },
        };
        self.open_root(root, listing, false)
    }

    fn open_entry(&self, id: &str) -> Outcome {
        let _work = self.work.lock().unwrap();
        let settings = workspace::load_settings(&self.settings);
        let Some(entry) = settings.find(id) else {
            return Outcome::Refused("This project is no longer in the list.".into());
        };
        let Source::Folder { path } = &entry.source else {
            return Outcome::Refused("This project can only be opened in the browser.".into());
        };
        let root = match folder(Path::new(path)) {
            Ok(root) => root,
            Err(_) => {
                return Outcome::Refused(format!("The project folder is missing: {path}"));
            }
        };
        let listing = Listing {
            id: Some(entry.id.clone()),
            name: entry.name.clone(),
            document: entry.document.clone(),
            trusted: entry.trusted && source(&root) == entry.source,
        };
        self.open_root(root, listing, true)
    }

    fn locate(&self, id: &str) -> Outcome {
        let _work = self.work.lock().unwrap();
        let settings = workspace::load_settings(&self.settings);
        let Some(entry) = settings.find(id).cloned() else {
            return Outcome::Refused("This project is no longer in the list.".into());
        };
        let Some(chosen) = self.desktop.choose_folder(FolderPurpose::Locate) else {
            return Outcome::Cancelled;
        };
        let root = match folder(&chosen) {
            Ok(root) => root,
            Err(message) => return Outcome::Refused(message),
        };
        let listing = Listing {
            // A different folder is a new trust decision.
            trusted: entry.trusted && source(&root) == entry.source,
            id: Some(entry.id),
            name: entry.name,
            document: entry.document,
        };
        self.open_root(root, listing, true)
    }

    /// Creates a project, with a first version by `writer`.
    fn create(&self, title: &str, writer: Option<Writer>) -> Outcome {
        let title = title.trim();
        // A reserved name is refused after the folder dialog, by `create`.
        if let Err(e @ project_config::StemError::Empty) = project_config::project_stem(title) {
            return Outcome::Refused(e.to_string());
        }
        if let Some(Err(Problem(_, message))) = writer.as_ref().map(check_writer) {
            return Outcome::Refused(message);
        }
        let _work = self.work.lock().unwrap();
        let Some(parent) = self.desktop.choose_folder(FolderPurpose::CreateIn) else {
            return Outcome::Cancelled;
        };
        let (root, config) = match workspace::create(&parent, title) {
            Ok(created) => created,
            Err(e) => return Outcome::Refused(format!("{e:#}")),
        };
        if let Some(writer) = &writer {
            self.keep_versions(&root, title, &config.document, writer);
        }
        let listing = Listing {
            id: None,
            name: title.to_owned(),
            document: None,
            // The launcher wrote every file in the folder.
            trusted: true,
        };
        self.launch(&root, &config.document, listing, false)
    }

    /// Remembers the writer and records the first version of a new project. The
    /// project is there already and opens in any case. Without versions, it
    /// offers to start them itself.
    fn keep_versions(&self, root: &Path, name: &str, document: &str, writer: &Writer) {
        let saved = self.change(|settings| {
            let old = settings.writer.replace(writer.clone());
            old.as_ref() != Some(writer)
        });
        if let Err(Error(_, message)) = saved {
            eprintln!("The writer's name could not be saved: {message}");
        }
        let Ok(git) = &*self.git else {
            return;
        };
        let versions = Versions::from_parts(Ok(git.clone()), root);
        if let Err(Problem(_, message)) = versions.start(name, document, writer) {
            eprintln!("The new project has no versions yet: {message}");
        }
    }

    fn open_file(&self) -> Outcome {
        let _work = self.work.lock().unwrap();
        let Some(chosen) = self.desktop.choose_file() else {
            return Outcome::Cancelled;
        };
        let file = dunce::canonicalize(&chosen)
            .ok()
            .filter(|f| f.is_file() && !files::linked(&chosen));
        let parts = file.as_deref().and_then(|f| {
            let name = f.file_name()?.to_str()?;
            files::draft(name).then(|| f.parent().map(Path::to_owned))
        });
        let (Some(file), Some(Some(root))) = (&file, parts) else {
            return Outcome::Refused(
                "Choose an AsciiDoc file (.adoc, .asc, .asciidoc, .ad or .txt).".into(),
            );
        };
        let settings = workspace::load_settings(&self.settings);
        let trusted = settings
            .find_source(&source(&root))
            .is_some_and(|e| e.trusted);
        if !trusted && !self.desktop.confirm_trust(&root) {
            return Outcome::Cancelled;
        }
        // A single file is not a project: no dot file, and not added to the list.
        match self.desktop.open_file(file) {
            Ok(navigate) => Outcome::Opened(navigate),
            Err(message) => Outcome::Refused(message),
        }
    }

    /// Opens a folder: with its dot file, with a remembered document when
    /// `remembered` allows it, or by asking the writer to choose a document.
    fn open_root(&self, root: PathBuf, listing: Listing, remembered: bool) -> Outcome {
        let info = workspace::inspect(&root);
        match info.config {
            Some(Err(message)) => Outcome::Refused(message),
            Some(Ok(dot)) => match config::main_document(&root, &dot) {
                Ok(document) => {
                    // The writer can have named the project since it was listed.
                    let named = dot.name.filter(|name| !name.trim().is_empty());
                    let listing = Listing {
                        document: None,
                        name: named.unwrap_or(listing.name),
                        ..listing
                    };
                    self.launch(&root, &document, listing, false)
                }
                Err(e) => Outcome::Refused(format!("{e:#}")),
            },
            None if info.candidates.is_empty() => Outcome::Refused(NO_DOCUMENTS.into()),
            None => {
                let known = listing
                    .document
                    .clone()
                    .filter(|d| info.candidates.contains(d));
                if remembered && let Some(document) = known {
                    return self.launch(&root, &document, listing, false);
                }
                let suggested = known.or_else(|| project_config::main_document(&info.candidates));
                let token = token();
                let mut pending = self.pending.lock().unwrap();
                // One choice is open at a time; a newer one replaces it.
                pending.clear();
                pending.insert(token.clone(), Pending { root, listing });
                Outcome::Configure {
                    token,
                    candidates: info.candidates,
                    suggested,
                }
            }
        }
    }

    fn configure(&self, token: &str, document: &str, save: bool) -> Outcome {
        let _work = self.work.lock().unwrap();
        let Some(Pending { root, listing }) = self.pending.lock().unwrap().remove(token) else {
            return Outcome::Refused("This choice has expired. Open the folder again.".into());
        };
        let info = workspace::inspect(&root);
        if info.config.is_some() {
            return Outcome::Refused(format!(
                "The folder now has {FILE_NAME}. Open the folder again."
            ));
        }
        if !info.candidates.iter().any(|c| c == document) {
            return Outcome::Refused("Choose one of the folder's AsciiDoc documents.".into());
        }
        let listing = Listing {
            document: (!save).then(|| document.to_owned()),
            ..listing
        };
        self.launch(&root, document, listing, save)
    }

    /// Asks for trust when needed, writes the dot file when `save` is set,
    /// opens the project, and records it in the list.
    fn launch(&self, root: &Path, document: &str, listing: Listing, save: bool) -> Outcome {
        if !listing.trusted && !self.desktop.confirm_trust(root) {
            return Outcome::Cancelled;
        }
        if save
            && let Err(e) =
                workspace::write_config(root, &config::discovered_config(root, document))
        {
            return Outcome::Refused(format!("{e:#}"));
        }
        let navigate = match self.desktop.open_project(root, document) {
            Ok(navigate) => navigate,
            Err(message) => return Outcome::Refused(message),
        };
        let recorded = self.change(|settings| {
            record(settings, root, listing);
            true
        });
        if let Err(Error(_, message)) = recorded {
            eprintln!("The project list could not be saved: {message}");
        }
        Outcome::Opened(navigate)
    }
}

/// Puts the project first in the list and marks it trusted. An entry being
/// updated takes the folder's path, and any other entry for that folder goes.
fn record(settings: &mut UserSettings, root: &Path, listing: Listing) {
    let source = source(root);
    let id = listing.id.unwrap_or_else(|| token()[..16].to_owned());
    if settings.find(&id).is_some() {
        settings
            .projects
            .retain(|p| p.id == id || p.source != source);
        if let Some(entry) = settings.projects.iter_mut().find(|p| p.id == id) {
            entry.source = source.clone();
        }
    }
    let entry = ProjectEntry {
        id,
        name: listing.name,
        source,
        last_opened: String::new(),
        document: listing.document,
        trusted: true,
    };
    settings.touch(entry, &workspace::now());
    settings.projects[0].trusted = true;
}

/// The canonical path of an existing folder.
fn folder(path: &Path) -> std::result::Result<PathBuf, String> {
    dunce::canonicalize(path)
        .ok()
        .filter(|p| p.is_dir())
        .ok_or_else(|| format!("The folder is unavailable: {}", path.display()))
}

fn source(root: &Path) -> Source {
    Source::Folder {
        path: root.to_string_lossy().into_owned(),
    }
}
