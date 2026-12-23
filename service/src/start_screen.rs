//! The start screen for a browser: `cargo project` without a project.
//!
//! The page and its API are the launcher's, as in the desktop app. Projects
//! open in the same browser tab, each with its own service on a free port.
use crate::{Config, Desktop, FolderPurpose, Launcher, Service, dialogs, workspace};
use anyhow::{Context, Result};
use std::{
    env,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
};

/// The desktop app's identifier, which names its settings folder.
const APP: &str = "io.github.jamessnapon.asciidoc-editor.review";

type Job = Box<dyn FnOnce() + Send>;

/// A running start screen.
pub struct StartScreen {
    launcher: Launcher,
    dialogs: Receiver<Job>,
}

impl StartScreen {
    /// Serves the start screen on the configured port. Every project it opens
    /// uses the configured web build and publisher.
    pub fn start(config: Config) -> Result<Self> {
        let settings = match &config.settings_file {
            Some(file) => std::path::absolute(file)?,
            None => default_settings().context("Choose a settings file with --settings")?,
        };
        let (dist, port) = (config.dist.clone(), config.port);
        let swedish = workspace::load_settings(&settings).language == "sv";
        let (ask, dialogs) = channel();
        let host = Host {
            config,
            settings: settings.clone(),
            swedish: Arc::new(AtomicBool::new(swedish)),
            ask: Mutex::new(ask),
            open: Mutex::new(Vec::new()),
        };
        let launcher = Launcher::serve(dist, settings, Arc::new(host), port)?;
        Ok(Self { launcher, dialogs })
    }

    pub fn url(&self) -> &str {
        self.launcher.url()
    }

    /// Shows native dialogs when the page asks for them. It never returns, and
    /// it must run on the main thread: macOS shows dialogs nowhere else.
    pub fn run(self) {
        for show in &self.dialogs {
            show();
        }
    }
}

struct Host {
    config: Config,
    settings: PathBuf,
    swedish: Arc<AtomicBool>,
    ask: Mutex<Sender<Job>>,
    /// The projects and files opened so far. They stay open until the program
    /// stops, so a browser tab that shows one keeps working.
    open: Mutex<Vec<(Config, Service)>>,
}

impl Host {
    /// Runs a dialog on the main thread and waits for the answer.
    fn dialog<T: Send + 'static>(
        &self,
        show: impl FnOnce(bool) -> T + Send + 'static,
    ) -> Option<T> {
        let swedish = self.swedish.load(Ordering::Relaxed);
        let (answer, answered) = channel();
        let job = Box::new(move || {
            let _ = answer.send(show(swedish));
        });
        self.ask.lock().unwrap().send(job).ok()?;
        answered.recv().ok()
    }

    /// The URL of the service for `config`, started if it isn't running yet.
    fn serve(&self, config: Result<Config>) -> Result<Option<String>, String> {
        let start = || -> Result<String> {
            let config = config?;
            let mut open = self.open.lock().unwrap();
            if let Some((_, service)) = open.iter().find(|(c, _)| *c == config) {
                return Ok(service.url().to_owned());
            }
            let swedish = self.swedish.clone();
            let service = Service::start(config.clone(), move |sv| {
                swedish.store(sv, Ordering::Relaxed);
            })?;
            let url = service.url().to_owned();
            open.push((config, service));
            Ok(url)
        };
        start().map(Some).map_err(|e| format!("{e:#}"))
    }
}

impl Desktop for Host {
    fn choose_folder(&self, purpose: FolderPurpose) -> Option<PathBuf> {
        self.dialog(move |sv| dialogs::choose_folder(purpose, sv))?
    }

    fn choose_file(&self) -> Option<PathBuf> {
        self.dialog(dialogs::choose_file)?
    }

    fn confirm_trust(&self, root: &Path) -> bool {
        let root = root.to_owned();
        self.dialog(move |sv| dialogs::confirm_trust(&root, sv)) == Some(true)
    }

    fn open_project(&self, root: &Path, document: &str) -> Result<Option<String>, String> {
        let settings = Some(self.settings.clone());
        self.serve(self.config.project(root, Some(document), settings))
    }

    fn open_file(&self, file: &Path) -> Result<Option<String>, String> {
        self.serve(self.config.file(file, Some(self.settings.clone())))
    }

    fn language(&self, swedish: bool) {
        self.swedish.store(swedish, Ordering::Relaxed);
    }
}

/// The settings file the desktop app uses, so both show the same projects.
fn default_settings() -> Option<PathBuf> {
    let folder = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base = if cfg!(windows) {
        folder("APPDATA")
    } else if cfg!(target_os = "macos") {
        folder("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        folder("XDG_CONFIG_HOME").or_else(|| folder("HOME").map(|home| home.join(".config")))
    };
    Some(base?.join(APP).join("settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_folder_is_the_desktop_apps() {
        let app: serde_json::Value =
            serde_json::from_str(include_str!("../../src-tauri/tauri.conf.json")).unwrap();
        assert_eq!(app["identifier"], APP);
        let file = default_settings().unwrap();
        assert!(file.ends_with(Path::new(APP).join("settings.json")));
    }
}
