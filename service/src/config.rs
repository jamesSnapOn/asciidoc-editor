use crate::files;
use anyhow::{Context, Result, ensure};
use clap::Parser;
use serde::Deserialize;
use std::{
    env,
    path::{Path, PathBuf},
};

#[derive(Parser, Debug)]
#[command(about = "Open a trusted AsciiDoc project on localhost")]
pub struct Config {
    /// Trusted folder containing the manual, topics and assets.
    #[arg(long)]
    pub project_root: PathBuf,
    /// Manual relative to the project root.
    #[arg(long)]
    pub document: String,
    /// Folder containing the compiled web editor.
    #[arg(long, default_value = "dist")]
    pub dist: PathBuf,
    /// Loopback port for the editor and project API.
    #[arg(long, default_value_t = 8081)]
    pub port: u16,
    /// Keep edits in local drafts. Saving existing project documents is the default.
    #[arg(long, conflicts_with = "edit_project_files")]
    pub read_only: bool,
    #[arg(long, hide = true)]
    edit_project_files: bool,
    /// Skip the PDF publisher and its settings.
    #[arg(long)]
    pub no_pdf: bool,
    /// Path to the Asciidoctor PDF command.
    #[arg(long)]
    pub asciidoctor_pdf: Option<PathBuf>,
    /// Also offer draft previews using this locally built Typst adapter.
    #[arg(long, conflicts_with = "no_pdf")]
    pub typst_adapter: Option<PathBuf>,
    /// Ruby executable for a standalone converter script.
    #[arg(long)]
    pub ruby: Option<PathBuf>,
    /// Use one fixed PDF theme.
    #[arg(long)]
    pub theme: Option<String>,
    /// Directory used to locate the fixed theme.
    #[arg(long)]
    pub themes_dir: Option<String>,
    /// Directory containing the PDF fonts.
    #[arg(long)]
    pub fonts_dir: Option<String>,
    /// Asciidoctor safe mode for publishing.
    #[arg(long,default_value="unsafe",value_parser=["unsafe","safe","server","secure"])]
    pub safe_mode: String,
    /// Set a publishing attribute. Repeat for additional attributes.
    #[arg(short = 'a', long)]
    pub attribute: Vec<String>,
    /// Load a publishing extension. Repeat in load order.
    #[arg(short = 'r', long)]
    pub require: Vec<String>,
    /// Run the converter from this folder. Defaults to the project root.
    #[arg(long)]
    pub working_directory: Option<PathBuf>,
    /// JSON file listing available publishing templates.
    #[arg(long)]
    pub templates: Option<PathBuf>,
    /// Add a folder of PDF themes. Repeat for additional folders.
    #[arg(long)]
    pub template_directory: Vec<PathBuf>,
    /// Store customized theme copies in a separate folder.
    #[arg(long)]
    pub writer_templates: Option<PathBuf>,
    /// Use the manual folder, discover project themes and enable template copies.
    #[arg(long)]
    pub discover: bool,
    #[arg(skip)]
    pub(crate) runtime: Option<PathBuf>,
    #[arg(skip)]
    pub(crate) gems: Option<PathBuf>,
}

pub fn find(name: &Path) -> Option<PathBuf> {
    if name.components().count() > 1 {
        return name
            .is_file()
            .then(|| std::path::absolute(name).ok())
            .flatten();
    }
    env::split_paths(&env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

impl Config {
    pub fn desktop(runtime: &Path, selection: Option<(PathBuf, PathBuf)>) -> Result<Self> {
        let runtime = dunce::canonicalize(runtime)?;
        #[derive(Deserialize)]
        struct Bundled {
            root: String,
            document: String,
            themes: Vec<PathBuf>,
        }
        let (root, document, themes) = if let Some((folder, file)) = selection {
            let root = dunce::canonicalize(&folder)?;
            let document = file
                .strip_prefix(&folder)?
                .to_string_lossy()
                .replace('\\', "/");
            (root, document, None)
        } else {
            let data: Bundled =
                serde_json::from_slice(&std::fs::read(runtime.join("project.json"))?)?;
            let parent = runtime.parent().context("Missing application folder")?;
            let root = dunce::canonicalize(parent.join(data.root))?;
            ensure!(root.starts_with(parent), "Invalid bundled project");
            (root, data.document, Some(data.themes))
        };
        let mut cfg = Self::try_parse_from([
            "editor",
            "--project-root",
            root.to_str().context("Invalid root")?,
            "--document",
            &document,
            "--port",
            "0",
        ])?;
        cfg.dist = runtime.join("web");
        cfg.gems = Some(runtime.join("gems"));
        cfg.asciidoctor_pdf = Some(runtime.join("gems/bin/asciidoctor-pdf"));
        cfg.ruby = Some(if cfg!(windows) {
            runtime.join("ruby/bin/ruby.exe")
        } else {
            find(Path::new("ruby")).context("Ruby is missing")?
        });
        cfg.typst_adapter = env::var_os("ASCIIDOC_TYPST_ADAPTER").map(PathBuf::from);
        cfg.runtime = Some(runtime);
        if let Some(themes) = themes {
            cfg.template_directory = themes.iter().map(|t| root.join(t)).collect();
            cfg.working_directory = Some(
                root.join(&document)
                    .parent()
                    .context("Invalid manual")?
                    .to_owned(),
            );
            if !themes.is_empty() {
                cfg.writer_templates = Some(root.join(".editor-templates"));
            }
        } else {
            cfg.discover = true;
        }
        Ok(cfg)
    }

    pub(crate) fn prepare(&mut self) -> Result<()> {
        self.project_root = dunce::canonicalize(&self.project_root)?;
        let root = &self.project_root;
        #[cfg(windows)]
        {
            self.document = self.document.replace('\\', "/");
        }
        files::document(root, &self.document)
            .context("Choose an existing manual inside the project")?;
        self.dist = dunce::canonicalize(&self.dist)
            .context("Build the web editor with trunk build --locked first")?;
        ensure!(
            self.dist.join("index.html").is_file(),
            "The editor build is missing index.html"
        );
        if self.no_pdf {
            self.asciidoctor_pdf = None;
            self.require.clear();
            self.theme = None;
            self.themes_dir = None;
            self.fonts_dir = None;
            self.safe_mode = "unsafe".into();
            self.attribute.clear();
            self.working_directory = None;
            self.writer_templates = None;
            return Ok(());
        }
        if let Some(adapter) = &mut self.typst_adapter {
            ensure!(
                self.safe_mode == "unsafe",
                "Typst drafts require a trusted project in unsafe mode"
            );
            *adapter = dunce::canonicalize(&adapter).context("Build the Typst adapter first")?;
            ensure!(adapter.is_file(), "Choose the Typst adapter executable");
        }
        let manual = root.join(&self.document);
        let work = manual.parent().unwrap();
        if self.discover {
            self.working_directory
                .get_or_insert_with(|| work.to_owned());
            if self.template_directory.is_empty()
                && self.templates.is_none()
                && self.theme.is_none()
            {
                for dir in [
                    root.join("_themes"),
                    root.join("themes"),
                    work.join("themes"),
                ] {
                    if dir.is_dir() && !self.template_directory.contains(&dir) {
                        self.template_directory.push(dir)
                    }
                }
            }
            if !self.template_directory.is_empty() {
                self.writer_templates
                    .get_or_insert_with(|| root.join(".editor-templates"));
            }
        }
        let cwd = self.working_directory.get_or_insert_with(|| root.clone());
        *cwd = dunce::canonicalize(&cwd)?;
        ensure!(cwd.is_dir(), "Invalid working directory");
        for dir in &mut self.template_directory {
            *dir = dunce::canonicalize(&dir)?;
            ensure!(
                dir.is_dir()
                    && (!(self.discover || self.runtime.is_some()) || dir.starts_with(root)),
                "Invalid template folder"
            );
        }
        if let Some(dir) = &mut self.writer_templates {
            *dir = std::path::absolute(&dir)?;
            ensure!(
                !files::linked(dir)
                    && !dir.starts_with(&self.dist)
                    && !self.template_directory.contains(dir),
                "Use a separate local folder for writer templates"
            );
        }
        let gems = Path::new("target/pdf-gems");
        if self.asciidoctor_pdf.is_none()
            && find(Path::new("asciidoctor-pdf")).is_none()
            && gems.join("bin/asciidoctor-pdf").is_file()
        {
            self.gems = Some(dunce::canonicalize(gems)?);
            self.asciidoctor_pdf = Some(gems.join("bin/asciidoctor-pdf"));
        }
        self.asciidoctor_pdf = Some(
            find(
                self.asciidoctor_pdf
                    .as_deref()
                    .unwrap_or(Path::new("asciidoctor-pdf")),
            )
            .context("Install Asciidoctor PDF or use --no-pdf")?,
        );
        // RubyGems on Windows installs a Ruby script and a .bat launcher.
        // Invoke the script directly so a command shell never parses paths.
        #[cfg(windows)]
        if self.ruby.is_none()
            && self
                .asciidoctor_pdf
                .as_ref()
                .and_then(|p| p.extension())
                .is_none()
        {
            self.ruby = Some(PathBuf::from("ruby.exe"));
        }
        if let Some(ruby) = &mut self.ruby {
            *ruby = find(ruby).context("Ruby executable not found")?;
        }
        Ok(())
    }

    pub fn work(&self) -> &Path {
        self.working_directory
            .as_deref()
            .unwrap_or(&self.project_root)
    }
}
