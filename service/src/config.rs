use crate::{
    files,
    project_config::{self, FILE_NAME, ProjectConfig},
};
use anyhow::{Context, Result, ensure};
use clap::{Parser, builder::TypedValueParser};
use serde::Deserialize;
use std::{
    env,
    path::{Path, PathBuf},
};

/// What to do when the web build is missing.
pub(crate) const NO_BUILD: &str =
    "Build the web editor first: trunk build --locked --dist target/preview";
/// The Ruby executable's name on this platform.
const RUBY: &str = if cfg!(windows) { "ruby.exe" } else { "ruby" };

// Shown in **PDF preview**, and translated in assets/sv.tsv.
const NO_RUBY: &str =
    "PDF preview needs Ruby and Asciidoctor PDF. Install Ruby, then start the editor again.";
const NO_PUBLISHER: &str =
    "PDF preview needs Asciidoctor PDF. Install it, then start the editor again.";

/// Open AsciiDoc projects in a browser, on this computer only.
///
/// Without options, the start screen opens and creates projects. To go
/// straight to one document, name its folder and the document.
#[derive(Parser, Debug, Clone, PartialEq)]
pub struct Config {
    /// Open this trusted folder directly, without the start screen.
    #[arg(long, requires = "document", default_value = "", hide_default_value = true,
        value_parser = clap::builder::OsStringValueParser::new().map(PathBuf::from))]
    pub project_root: PathBuf,
    /// Document to open first, relative to the project root.
    #[arg(
        long,
        requires = "project_root",
        default_value = "",
        hide_default_value = true
    )]
    pub document: String,
    /// Settings file with the start screen's project list. Defaults to the
    /// desktop app's file.
    #[arg(long = "settings", conflicts_with = "project_root")]
    pub settings_file: Option<PathBuf>,
    /// Folder containing the compiled web editor.
    #[arg(long, default_value = "target/preview")]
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
    /// Git program for versions. Defaults to the one on PATH.
    #[arg(long)]
    pub git: Option<PathBuf>,
    /// Use one fixed PDF theme.
    #[arg(long, requires = "project_root")]
    pub theme: Option<String>,
    /// Directory used to locate the fixed theme.
    #[arg(long, requires = "project_root")]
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
    #[arg(long, requires = "project_root")]
    pub working_directory: Option<PathBuf>,
    /// JSON file listing available publishing templates.
    #[arg(long, requires = "project_root")]
    pub templates: Option<PathBuf>,
    /// Add a folder of PDF themes. Repeat for additional folders.
    #[arg(long, requires = "project_root")]
    pub template_directory: Vec<PathBuf>,
    /// Store customized theme copies in a separate folder.
    #[arg(long, requires = "project_root")]
    pub writer_templates: Option<PathBuf>,
    /// Use the document's folder, discover project themes and enable template
    /// copies. Projects opened from the start screen always do.
    #[arg(long)]
    pub discover: bool,
    /// Per-user settings file served at `/api/settings`. Desktop only.
    #[arg(skip)]
    pub settings: Option<PathBuf>,
    /// A project folder can keep versions. A single file can't.
    #[arg(skip = true)]
    pub versions: bool,
    #[arg(skip)]
    pub(crate) runtime: Option<PathBuf>,
    #[arg(skip)]
    pub(crate) gems: Option<PathBuf>,
    /// Why PDF preview can't work here. The project opens without it.
    #[arg(skip)]
    pub(crate) pdf_missing: Option<&'static str>,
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

/// The theme folders that discovery offers for `document`: `_themes` and
/// `themes` at the project root and `themes` beside the document, when they
/// exist. `--discover` and a desktop project without a dot file use these.
/// The rule is `project_config::theme_folders`, which the browser shares.
pub(crate) fn discovered_themes(root: &Path, document: &str) -> Vec<PathBuf> {
    let document = if cfg!(windows) {
        document.replace('\\', "/")
    } else {
        document.to_owned()
    };
    project_config::theme_folders(&document)
        .iter()
        .map(|folder| inside(root, folder))
        .filter(|dir| dir.is_dir())
        .collect()
}

/// `root` joined with a relative path that uses `/`.
fn inside(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(root.to_owned(), |path, part| path.join(part))
}

/// A new dot file for `document` that keeps what discovery finds now: the
/// theme folders, and the writer template folder when there are themes. A
/// dot file turns discovery off, so saving one must not lose the themes.
pub(crate) fn discovered_config(root: &Path, document: &str) -> ProjectConfig {
    project_config::discovered(document, |folder| inside(root, folder).is_dir())
}

/// Reads the project dot file. A link is refused, so nothing outside the folder is read.
pub(crate) fn read_dot_file(root: &Path) -> Result<Option<ProjectConfig>> {
    let path = root.join(FILE_NAME);
    match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("Cannot read {FILE_NAME}")),
        Ok(meta) => ensure!(
            meta.is_file() && !files::linked(&path),
            "{FILE_NAME} must be a regular file in the project folder"
        ),
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("Cannot read {FILE_NAME} as UTF-8 text"))?;
    Ok(Some(project_config::parse(&text)?))
}

/// What the project is called: by its dot file, or else by its folder.
pub(crate) fn project_name(root: &Path) -> String {
    let named = read_dot_file(root).ok().flatten();
    let named = named.and_then(|settings| settings.name);
    named
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| folder_name(root))
}

pub(crate) fn folder_name(root: &Path) -> String {
    root.file_name()
        .map_or_else(|| root.to_string_lossy(), |n| n.to_string_lossy())
        .into_owned()
}

/// The dot file's main document, when it is a safe path to an existing AsciiDoc
/// file in `root`. A newer dot file is not validated when it's read, so every
/// caller checks it here before opening anything.
pub(crate) fn main_document(root: &Path, dot: &ProjectConfig) -> Result<String> {
    let document = &dot.document;
    ensure!(
        project_config::safe_relative(document) && project_config::is_document(document),
        "{FILE_NAME} does not name an AsciiDoc main document inside the project folder"
    );
    // The message is shown as is (and translated), so it carries no cause.
    files::document(root, document).map_err(|_| {
        anyhow::anyhow!("{FILE_NAME} names a main document that is missing: {document}")
    })?;
    Ok(document.clone())
}

/// The dot file's template folders and writer template folder, each checked
/// to be inside `root`, a canonical path.
pub(crate) fn dot_templates(
    root: &Path,
    dot: &ProjectConfig,
) -> Result<(Vec<PathBuf>, Option<PathBuf>)> {
    let mut templates = Vec::new();
    for name in &dot.templates {
        let dir = dunce::canonicalize(root.join(name))
            .ok()
            .filter(|dir| dir.is_dir() && dir.starts_with(root))
            .with_context(|| {
                format!("{FILE_NAME} lists a template folder that is not in the project: {name}")
            })?;
        templates.push(dir);
    }
    let writer = match &dot.writer_templates {
        Some(name) => {
            let dir = root.join(name);
            ensure!(
                stays_inside(root, &dir),
                "{FILE_NAME} has a writer template folder that is not in the project: {name}"
            );
            Some(dir)
        }
        None => None,
    };
    Ok((templates, writer))
}

/// True when the deepest existing part of `path` resolves inside `root`.
fn stays_inside(root: &Path, path: &Path) -> bool {
    path.ancestors()
        .find(|p| std::fs::symlink_metadata(p).is_ok())
        .and_then(|p| dunce::canonicalize(p).ok())
        .is_some_and(|p| p.starts_with(root))
}

impl Config {
    pub fn desktop(runtime: &Path, selection: Option<(PathBuf, PathBuf)>) -> Result<Self> {
        if let Some((folder, file)) = selection {
            let document = file
                .strip_prefix(&folder)?
                .to_string_lossy()
                .replace('\\', "/");
            return Self::for_project(runtime, &folder, Some(&document), None);
        }
        let runtime = dunce::canonicalize(runtime)?;
        #[derive(Deserialize)]
        struct Bundled {
            root: String,
            document: String,
            themes: Vec<PathBuf>,
        }
        let data: Bundled = serde_json::from_slice(&std::fs::read(runtime.join("project.json"))?)?;
        let parent = runtime.parent().context("Missing application folder")?;
        let root = dunce::canonicalize(parent.join(data.root))?;
        ensure!(root.starts_with(parent), "Invalid bundled project");
        let (document, themes) = (data.document, data.themes);
        let mut cfg = Self::desktop_base(&runtime)?.open(&root, &document);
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
        Ok(cfg)
    }

    /// Configures a desktop project window for the folder `root`.
    ///
    /// When the folder has a `.asciidoc-editor.json` dot file, its main
    /// document, template folders and writer template folder are used and
    /// `document` is ignored. Without one, `document` is required and project
    /// themes are discovered. A dot file from a newer editor opens read-only.
    pub fn for_project(
        runtime: &Path,
        root: &Path,
        document: Option<&str>,
        settings: Option<PathBuf>,
    ) -> Result<Self> {
        Self::desktop_base(runtime)?.project(root, document, settings)
    }

    /// Configures the project in `root` with this configuration's publisher and
    /// web build, on a free port. See [`Config::for_project`].
    pub(crate) fn project(
        &self,
        root: &Path,
        document: Option<&str>,
        settings: Option<PathBuf>,
    ) -> Result<Self> {
        let root = dunce::canonicalize(root)?;
        let mut cfg = match read_dot_file(&root)? {
            Some(dot) => {
                main_document(&root, &dot)?;
                let mut cfg = self.open(&root, &dot.document);
                if dot.is_newer() {
                    // A newer editor wrote this file. Open it, but change nothing.
                    cfg.read_only = true;
                } else {
                    (cfg.template_directory, cfg.writer_templates) = dot_templates(&root, &dot)?;
                }
                cfg.working_directory = Some(
                    root.join(&dot.document)
                        .parent()
                        .context("Invalid manual")?
                        .to_owned(),
                );
                cfg
            }
            None => {
                let document = document.context("Choose the main document for this project")?;
                let mut cfg = self.open(&root, document);
                cfg.discover = true;
                cfg
            }
        };
        cfg.settings = settings;
        Ok(cfg)
    }

    /// Configures a desktop window for one AsciiDoc file, not a project. The
    /// file's folder is the root, but a `.asciidoc-editor.json` there is ignored:
    /// no project themes, writer templates or discovery. The file stays editable.
    pub fn for_file(runtime: &Path, file: &Path, settings: Option<PathBuf>) -> Result<Self> {
        Self::desktop_base(runtime)?.file(file, settings)
    }

    /// Configures one AsciiDoc file with this configuration's publisher and web
    /// build, on a free port. See [`Config::for_file`].
    pub(crate) fn file(&self, file: &Path, settings: Option<PathBuf>) -> Result<Self> {
        ensure!(
            !files::linked(file),
            "Choose the file itself, not a link to it: {}",
            file.display()
        );
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| files::draft(n))
            .with_context(|| {
                format!(
                    "Choose an AsciiDoc file (.adoc, .asc, .asciidoc, .ad or .txt): {}",
                    file.display()
                )
            })?;
        let file = dunce::canonicalize(file)
            .with_context(|| format!("Cannot open the file {}", file.display()))?;
        ensure!(file.is_file(), "Choose a file: {}", file.display());
        let root = file.parent().context("Invalid file")?;
        let mut cfg = self.open(root, name);
        cfg.settings = settings;
        cfg.versions = false;
        Ok(cfg)
    }

    /// The desktop app's configuration before a project is chosen. It uses the
    /// web build and the publisher in the runtime folder. A checkout may have
    /// no publisher there. Then `prepare` looks for one on this computer.
    fn desktop_base(runtime: &Path) -> Result<Self> {
        let runtime = dunce::canonicalize(runtime)?;
        let mut cfg = Self::try_parse_from(["editor"])?;
        cfg.dist = runtime.join("web");
        let converter = runtime.join("gems/bin/asciidoctor-pdf");
        if converter.is_file() {
            cfg.gems = Some(runtime.join("gems"));
            cfg.asciidoctor_pdf = Some(converter);
            // An app without its own Ruby uses the one on `PATH`.
            let ruby = runtime.join("ruby/bin").join(RUBY);
            cfg.ruby = Some(if ruby.is_file() { ruby } else { RUBY.into() });
        }
        cfg.typst_adapter = env::var_os("ASCIIDOC_TYPST_ADAPTER").map(PathBuf::from);
        cfg.runtime = Some(runtime);
        Ok(cfg)
    }

    /// This configuration for one document, on a free port.
    fn open(&self, root: &Path, document: &str) -> Self {
        Self {
            project_root: root.to_owned(),
            document: document.to_owned(),
            port: 0,
            ..self.clone()
        }
    }

    /// True when no project was named, so the start screen should open.
    pub fn start_screen(&self) -> bool {
        self.project_root.as_os_str().is_empty()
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
        self.dist = dunce::canonicalize(&self.dist).context(NO_BUILD)?;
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
                self.template_directory = discovered_themes(root, &self.document);
            }
            if !self.template_directory.is_empty() {
                self.writer_templates
                    .get_or_insert_with(|| root.join(project_config::WRITER_TEMPLATES));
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
        self.publisher(find, Path::new("target/pdf-gems"))
    }

    /// Finds the publisher with `find`, or in the `local` gem folder. When there
    /// is none, the project still opens and `pdf_missing` says what to install.
    /// A converter or Ruby named on the command line must exist.
    fn publisher(&mut self, find: impl Fn(&Path) -> Option<PathBuf>, local: &Path) -> Result<()> {
        let find = |name: &Path| {
            if name.components().count() > 1 {
                self::find(name)
            } else {
                find(name)
            }
        };
        if self.asciidoctor_pdf.is_none() {
            let installed = find(Path::new("asciidoctor-pdf"));
            if installed.is_none() && local.join("bin/asciidoctor-pdf").is_file() {
                self.gems = Some(dunce::canonicalize(local)?);
                self.asciidoctor_pdf = Some(local.join("bin/asciidoctor-pdf"));
            } else if installed.is_none() {
                self.pdf_missing = Some(NO_PUBLISHER);
                return Ok(());
            } else {
                self.asciidoctor_pdf = installed;
            }
        }
        self.asciidoctor_pdf = Some(
            self.asciidoctor_pdf
                .as_deref()
                .and_then(find)
                .context("The Asciidoctor PDF command wasn't found")?,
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
            self.ruby = Some(RUBY.into());
        }
        if let Some(ruby) = &self.ruby {
            match find(ruby) {
                Some(path) => self.ruby = Some(path),
                None if ruby == Path::new(RUBY) => {
                    self.ruby = None;
                    self.pdf_missing = Some(NO_RUBY);
                }
                None => anyhow::bail!("Ruby executable not found: {}", ruby.display()),
            }
        }
        Ok(())
    }

    pub fn work(&self) -> &Path {
        self.working_directory
            .as_deref()
            .unwrap_or(&self.project_root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_config::FILE_NAME;
    use std::fs;

    struct Fixture {
        _dir: tempfile::TempDir,
        runtime: PathBuf,
        root: PathBuf,
    }

    // Builds an editor runtime and a project with `notes/index.adoc`.
    fn fixture(dot_file: Option<&str>) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let runtime = dir.path().join("Editor runtime");
        for folder in ["web", "ruby/bin", "gems/bin"] {
            fs::create_dir_all(runtime.join(folder)).unwrap();
        }
        fs::write(runtime.join("web/index.html"), "<head></head>").unwrap();
        let root = dir.path().join("Field notes");
        fs::create_dir_all(root.join("notes")).unwrap();
        fs::write(root.join("notes/index.adoc"), "= Notes\n").unwrap();
        if let Some(text) = dot_file {
            fs::write(root.join(FILE_NAME), text).unwrap();
        }
        Fixture {
            _dir: dir,
            runtime,
            root,
        }
    }

    #[test]
    fn dot_file_chooses_document_and_templates() {
        let f = fixture(Some(
            r#"{"version":1,"document":"notes/index.adoc","templates":["styles"]}"#,
        ));
        fs::create_dir(f.root.join("styles")).unwrap();
        let cfg = Config::for_project(&f.runtime, &f.root, None, None).unwrap();
        let root = dunce::canonicalize(&f.root).unwrap();
        assert_eq!(cfg.document, "notes/index.adoc");
        assert_eq!(cfg.template_directory, vec![root.join("styles")]);
        assert!(!cfg.discover);
        assert!(!cfg.read_only);
        assert_eq!(cfg.writer_templates, None);
    }

    #[test]
    fn dot_file_wins_over_the_chosen_document() {
        let f = fixture(Some(
            r#"{"version":1,"document":"notes/index.adoc","writerTemplates":"local/copies"}"#,
        ));
        fs::write(f.root.join("other.asciidoc"), "= Other\n").unwrap();
        let cfg = Config::for_project(&f.runtime, &f.root, Some("other.asciidoc"), None).unwrap();
        let root = dunce::canonicalize(&f.root).unwrap();
        assert_eq!(cfg.document, "notes/index.adoc");
        assert_eq!(cfg.writer_templates, Some(root.join("local/copies")));
    }

    #[cfg(unix)]
    #[test]
    fn dot_file_with_linked_writer_folder_is_refused() {
        let f = fixture(Some(
            r#"{"version":1,"document":"notes/index.adoc","writerTemplates":"out/copies"}"#,
        ));
        let outside = f.root.parent().unwrap().join("Elsewhere");
        fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, f.root.join("out")).unwrap();
        let error = Config::for_project(&f.runtime, &f.root, None, None).unwrap_err();
        assert!(format!("{error:#}").contains(FILE_NAME), "{error:#}");
    }

    #[test]
    fn no_dot_file_discovers() {
        let f = fixture(None);
        let settings = f.root.parent().unwrap().join("settings.json");
        let cfg = Config::for_project(
            &f.runtime,
            &f.root,
            Some("notes/index.adoc"),
            Some(settings.clone()),
        )
        .unwrap();
        assert!(cfg.discover);
        assert_eq!(cfg.document, "notes/index.adoc");
        assert_eq!(cfg.settings, Some(settings));
        assert!(cfg.runtime.is_some());
    }

    #[test]
    fn saved_settings_keep_the_discovered_themes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Handbook");
        for folder in ["themes", "docs/themes", "other"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        fs::write(root.join("docs/guide.adoc"), "= Guide\n").unwrap();
        let config = discovered_config(&root, "docs/guide.adoc");
        assert_eq!(config.document, "docs/guide.adoc");
        assert_eq!(config.templates, ["themes", "docs/themes"]);
        assert_eq!(
            config.writer_templates.as_deref(),
            Some(".editor-templates")
        );
        // A document at the root finds `themes` once.
        fs::write(root.join("index.adoc"), "= Index\n").unwrap();
        assert_eq!(discovered_config(&root, "index.adoc").templates, ["themes"]);
        // Without theme folders, nothing is added.
        let plain = dir.path().join("Plain");
        fs::create_dir_all(&plain).unwrap();
        let config = discovered_config(&plain, "a.adoc");
        assert!(config.templates.is_empty());
        assert_eq!(config.writer_templates, None);
    }

    #[test]
    fn a_saved_dot_file_opens_with_the_themes_discovery_found() {
        let f = fixture(None);
        fs::create_dir_all(f.root.join("_themes")).unwrap();
        fs::create_dir_all(f.root.join("notes/themes")).unwrap();
        let root = dunce::canonicalize(&f.root).unwrap();
        let config = discovered_config(&root, "notes/index.adoc");
        fs::write(root.join(FILE_NAME), config.to_json()).unwrap();
        let cfg = Config::for_project(&f.runtime, &f.root, None, None).unwrap();
        assert_eq!(
            cfg.template_directory,
            discovered_themes(&root, "notes/index.adoc")
        );
        assert_eq!(
            cfg.template_directory,
            [root.join("_themes"), root.join("notes/themes")]
        );
        assert_eq!(cfg.writer_templates, Some(root.join(".editor-templates")));
    }

    #[test]
    fn no_dot_file_needs_a_document() {
        let f = fixture(None);
        assert!(Config::for_project(&f.runtime, &f.root, None, None).is_err());
    }

    #[test]
    fn single_file_ignores_the_dot_file() {
        let f = fixture(Some(
            r#"{"version":1,"document":"notes/index.adoc","templates":["styles"],"writerTemplates":"copies"}"#,
        ));
        fs::create_dir(f.root.join("styles")).unwrap();
        fs::write(f.root.join("notes/aside.asc"), "= Aside\n").unwrap();
        fs::write(
            f.root.join("notes").join(FILE_NAME),
            r#"{"version":1,"document":"index.adoc"}"#,
        )
        .unwrap();
        let settings = f.root.parent().unwrap().join("settings.json");
        let cfg = Config::for_file(
            &f.runtime,
            &f.root.join("notes/aside.asc"),
            Some(settings.clone()),
        )
        .unwrap();
        let root = dunce::canonicalize(f.root.join("notes")).unwrap();
        assert_eq!(
            (cfg.project_root, cfg.document.as_str()),
            (root, "aside.asc")
        );
        assert!(!cfg.discover && !cfg.read_only);
        assert!(cfg.template_directory.is_empty());
        assert_eq!(cfg.writer_templates, None);
        assert_eq!(cfg.settings, Some(settings));
        assert!(cfg.runtime.is_some());
    }

    #[test]
    fn single_file_must_be_an_asciidoc_file() {
        let f = fixture(None);
        fs::write(f.root.join("notes/readme.md"), "# Readme\n").unwrap();
        let error =
            Config::for_file(&f.runtime, &f.root.join("notes/readme.md"), None).unwrap_err();
        assert!(format!("{error:#}").contains("AsciiDoc"), "{error:#}");
        assert!(Config::for_file(&f.runtime, &f.root.join("notes/gone.adoc"), None).is_err());
        assert!(Config::for_file(&f.runtime, &f.root.join("notes"), None).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(f.root.join("notes/index.adoc"), f.root.join("link.adoc"))
                .unwrap();
            let error = Config::for_file(&f.runtime, &f.root.join("link.adoc"), None).unwrap_err();
            assert!(format!("{error:#}").contains("link"), "{error:#}");
        }
    }

    #[test]
    fn dot_file_with_escaping_template_is_refused() {
        let f = fixture(Some(
            r#"{"version":1,"document":"notes/index.adoc","templates":["../x"]}"#,
        ));
        let error = Config::for_project(&f.runtime, &f.root, None, None).unwrap_err();
        assert!(format!("{error:#}").contains(FILE_NAME), "{error:#}");
    }

    #[test]
    fn dot_file_with_missing_template_folder_is_refused() {
        let f = fixture(Some(
            r#"{"version":1,"document":"notes/index.adoc","templates":["pdf"]}"#,
        ));
        let error = Config::for_project(&f.runtime, &f.root, None, None).unwrap_err();
        assert!(format!("{error:#}").contains(FILE_NAME), "{error:#}");
    }

    #[test]
    fn broken_dot_file_is_refused() {
        let f = fixture(Some("{not json"));
        let error =
            Config::for_project(&f.runtime, &f.root, Some("notes/index.adoc"), None).unwrap_err();
        assert!(format!("{error:#}").contains(FILE_NAME), "{error:#}");
    }

    #[test]
    fn newer_dot_file_opens_read_only() {
        let f = fixture(Some(
            r#"{"version":2,"document":"notes/index.adoc","templates":{"new":"shape"}}"#,
        ));
        let cfg = Config::for_project(&f.runtime, &f.root, None, None).unwrap();
        assert!(cfg.read_only);
        assert_eq!(cfg.document, "notes/index.adoc");
        assert!(cfg.template_directory.is_empty());
        assert_eq!(cfg.writer_templates, None);
    }

    #[test]
    fn dot_file_with_missing_document_is_refused() {
        for version in [1, 2] {
            let f = fixture(Some(&format!(
                r#"{{"version":{version},"document":"chapters/gone.asc"}}"#
            )));
            let error = Config::for_project(&f.runtime, &f.root, None, None).unwrap_err();
            let message = format!("{error:#}");
            assert!(message.contains(FILE_NAME), "version {version}: {message}");
            assert!(
                message.contains("chapters/gone.asc"),
                "version {version}: {message}"
            );
        }
    }

    #[test]
    fn newer_dot_file_with_unsafe_document_is_refused() {
        for document in [
            r#""../x.adoc""#,
            r#""""#,
            r#"{"x":1}"#,
            r#""notes/index.pdf""#,
        ] {
            let f = fixture(Some(&format!(r#"{{"version":2,"document":{document}}}"#)));
            let error = Config::for_project(&f.runtime, &f.root, None, None).unwrap_err();
            assert!(
                format!("{error:#}").contains(FILE_NAME),
                "{document}: {error:#}"
            );
        }
    }

    #[test]
    fn a_project_opens_without_a_publisher() {
        let f = fixture(None);
        fs::create_dir(f.root.join("themes")).unwrap();
        let mut cfg =
            Config::for_project(&f.runtime, &f.root, Some("notes/index.adoc"), None).unwrap();
        // Neither the desktop runtime nor the computer has the publisher.
        cfg.publisher(|_| None, Path::new("no/such/gems")).unwrap();
        assert!(cfg.pdf_missing.is_some());
        assert!(!cfg.no_pdf);
        cfg.prepare().unwrap();
        // The project keeps its themes for the day the publisher is installed.
        assert_eq!(cfg.template_directory.len(), 1);
    }

    #[test]
    fn a_publisher_named_on_the_command_line_must_exist() {
        let f = fixture(None);
        let mut cfg =
            Config::for_project(&f.runtime, &f.root, Some("notes/index.adoc"), None).unwrap();
        cfg.asciidoctor_pdf = Some(f.root.join("gone"));
        assert!(cfg.publisher(|_| None, Path::new("no/such/gems")).is_err());
    }

    #[test]
    fn the_desktop_runtime_uses_its_own_ruby() {
        let f = fixture(None);
        let ruby = f.runtime.join("ruby/bin").join(RUBY);
        fs::write(&ruby, "").unwrap();
        fs::write(f.runtime.join("gems/bin/asciidoctor-pdf"), "").unwrap();
        let mut cfg =
            Config::for_project(&f.runtime, &f.root, Some("notes/index.adoc"), None).unwrap();
        cfg.publisher(|_| None, Path::new("no/such/gems")).unwrap();
        assert_eq!(cfg.pdf_missing, None);
        assert_eq!(cfg.ruby, Some(dunce::canonicalize(ruby).unwrap()));
    }

    #[test]
    fn gems_without_ruby_are_a_missing_publisher() {
        let f = fixture(None);
        fs::write(f.runtime.join("gems/bin/asciidoctor-pdf"), "").unwrap();
        let mut cfg =
            Config::for_project(&f.runtime, &f.root, Some("notes/index.adoc"), None).unwrap();
        cfg.publisher(|_| None, Path::new("no/such/gems")).unwrap();
        assert_eq!(cfg.pdf_missing, Some(NO_RUBY));
    }

    #[test]
    fn a_project_on_the_command_line_needs_both_options() {
        for args in [
            vec!["editor", "--project-root", "notes"],
            vec!["editor", "--document", "a.adoc"],
            vec!["editor", "--working-directory", "notes"],
        ] {
            assert!(Config::try_parse_from(&args).is_err(), "{args:?}");
        }
        let start = Config::try_parse_from(["editor", "--discover"]).unwrap();
        assert!(start.start_screen());
        let project =
            Config::try_parse_from(["editor", "--project-root", "n", "--document", "a.adoc"])
                .unwrap();
        assert!(!project.start_screen());
    }

    #[test]
    fn the_start_screen_passes_its_options_to_each_project() {
        let f = fixture(Some(r#"{"version":1,"document":"notes/index.adoc"}"#));
        let start = Config::try_parse_from(["editor", "--no-pdf", "--read-only", "--port", "9000"])
            .unwrap();
        let settings = f.root.parent().unwrap().join("settings.json");
        let cfg = start
            .project(&f.root, None, Some(settings.clone()))
            .unwrap();
        assert!(cfg.versions);
        assert!(cfg.no_pdf && cfg.read_only && !cfg.start_screen());
        assert_eq!((cfg.port, cfg.document.as_str()), (0, "notes/index.adoc"));
        assert_eq!(cfg.settings, Some(settings));
        assert!(cfg.runtime.is_none());
        let file = start.file(&f.root.join("notes/index.adoc"), None).unwrap();
        assert_eq!((file.port, file.document.as_str()), (0, "index.adoc"));
        assert!(!file.versions);
    }

    #[test]
    fn a_project_opens_without_git() {
        let f = fixture(None);
        let mut cfg =
            Config::for_project(&f.runtime, &f.root, Some("notes/index.adoc"), None).unwrap();
        cfg.no_pdf = true;
        cfg.git = Some(f.root.join("gone"));
        cfg.prepare().unwrap();
        assert!(cfg.versions);
    }
}
