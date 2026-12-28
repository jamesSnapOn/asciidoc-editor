//! Run the launcher with scripted dialogs, for tests and CI.
//!
//! Arguments: `<dist> <settings.json>`. The file named by `LAUNCHER_ANSWERS`
//! holds one answer per dialog, in order: a path, or `cancel`, for a folder or
//! file dialog, and `yes` or `no` for the trust question. It is read again at
//! each dialog, so a test can add answers as it goes. A dialog with no answer
//! left is cancelled. Opening a project or a single file starts a project
//! service without the PDF publisher, run from the current folder as the
//! desktop runtime. The launcher URL is printed first. Closing stdin stops
//! everything.
use anyhow::Context;
use asciidoc_project::{Config, Desktop, FolderPurpose, Launcher, Service};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

struct Script {
    answers: PathBuf,
    used: Mutex<usize>,
    runtime: PathBuf,
    dist: PathBuf,
    settings: PathBuf,
    services: Mutex<Vec<Service>>,
}

impl Script {
    fn next(&self, question: &str) -> Option<String> {
        let mut used = self.used.lock().unwrap();
        let text = fs::read_to_string(&self.answers).unwrap_or_default();
        let answer = text.lines().nth(*used).map(str::to_owned);
        match &answer {
            Some(_) => *used += 1,
            None => eprintln!("No answer for {question}"),
        }
        answer
    }

    /// Starts a service without the PDF publisher, keeps it, and returns its URL.
    fn serve(&self, cfg: anyhow::Result<Config>) -> Result<Option<String>, String> {
        let start = || -> anyhow::Result<Service> {
            let mut cfg = cfg?;
            cfg.dist = self.dist.clone();
            cfg.no_pdf = true;
            cfg.typst_adapter = None;
            Service::start(cfg, |sv| {
                println!("language {}", if sv { "sv" } else { "en" })
            })
        };
        let service = start().map_err(|e| format!("{e:#}"))?;
        let url = service.url().to_owned();
        self.services.lock().unwrap().push(service);
        Ok(Some(url))
    }

    fn path(&self, question: &str) -> Option<PathBuf> {
        self.next(question)
            .filter(|a| a != "cancel")
            .map(PathBuf::from)
    }
}

impl Desktop for Script {
    fn choose_folder(&self, purpose: FolderPurpose) -> Option<PathBuf> {
        self.path(&format!("{purpose:?} folder"))
    }

    fn choose_file(&self) -> Option<PathBuf> {
        self.path("file")
    }

    fn confirm_trust(&self, root: &Path) -> bool {
        self.next(&format!("trust {}", root.display())).as_deref() == Some("yes")
    }

    fn open_project(&self, root: &Path, document: &str) -> Result<Option<String>, String> {
        let settings = Some(self.settings.clone());
        self.serve(Config::for_project(
            &self.runtime,
            root,
            Some(document),
            settings,
        ))
    }

    fn open_file(&self, file: &Path) -> Result<Option<String>, String> {
        self.serve(Config::for_file(
            &self.runtime,
            file,
            Some(self.settings.clone()),
        ))
    }

    fn language(&self, swedish: bool) {
        println!("language {}", if swedish { "sv" } else { "en" });
    }
}

fn main() -> anyhow::Result<()> {
    let mut args = env::args_os().skip(1);
    let (Some(dist), Some(settings), None) = (args.next(), args.next(), args.next()) else {
        anyhow::bail!("Usage: launcher_check <dist> <settings.json>");
    };
    let runtime = env::current_dir()?;
    let script = Script {
        answers: env::var_os("LAUNCHER_ANSWERS")
            .context("Set LAUNCHER_ANSWERS to the file of dialog answers")?
            .into(),
        used: Mutex::new(0),
        runtime: runtime.clone(),
        dist: PathBuf::from(&dist),
        settings: PathBuf::from(&settings),
        services: Mutex::new(Vec::new()),
    };
    let launcher = Launcher::start(dist.into(), settings.into(), runtime, Arc::new(script))?;
    println!("{}", launcher.url());
    io::stdin().read_line(&mut String::new())?;
    Ok(())
}
