//! Operations a workspace supplies to a single editor. Paths are logical,
//! project-relative identities. Targets are relative to the owning document.
//! No URLs, transport responses or publisher settings are used as file IDs.

use crate::versions::Versions;
use std::{future::Future, pin::Pin, rc::Rc};

pub(crate) type Reply<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + 'a>>;

pub(crate) struct IncludedResource {
    pub document: String,
    pub source: String,
    pub revision: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProjectFileChoice {
    pub name: String,
    pub path: String,
    // Folders have no authorable target.
    pub target: Option<String>,
}

#[derive(Clone, Copy, Default)]
pub(crate) enum ProjectFileKind {
    Open,
    #[default]
    Document,
    Source,
    Image,
    Artwork,
    Audio,
    Video,
}

pub(crate) trait Reader {
    fn read<'a>(&'a self, owner: &'a str, target: &'a str) -> Reply<'a, IncludedResource>;
}

pub(crate) trait Catalog {
    fn list<'a>(
        &'a self,
        owner: &'a str,
        folder: &'a str,
        kind: ProjectFileKind,
    ) -> Reply<'a, Vec<ProjectFileChoice>>;
}

pub(crate) trait Navigation {
    fn url(&self, owner: &str, target: &str) -> Option<String>;
}

pub(crate) trait Writer {
    /// Compare against this opaque revision and return the new revision only
    /// after persistence. An error leaves this document's draft pending.
    fn save<'a>(
        &'a self,
        document: &'a str,
        revision: &'a str,
        source: &'a str,
    ) -> Reply<'a, String>;
}

pub(crate) trait Creator {
    /// Write a new document at this project path and return its path. Never
    /// replace a file: reject when the name is taken.
    fn create<'a>(&'a self, document: &'a str, source: &'a str) -> Reply<'a, String>;
}

pub(crate) trait Importer {
    /// Copy a file into a project folder, which may not exist yet, and return
    /// the copy's project path. The name can differ from the file's own.
    fn import<'a>(&'a self, folder: &'a str, file: &'a web_sys::File) -> Reply<'a, String>;
}

#[derive(Clone)]
pub(crate) struct Project {
    pub name: String,
    pub document: String,
    pub revision: Option<String>,
    pub browse_documents: bool,
    pub browse_includes: bool,
    pub compose_on_open: bool,
    pub assets_root: Option<String>,
    pub initial_anchor: Option<String>,
    pub resources: Resources,
}

#[derive(Clone)]
pub(crate) struct Resources {
    pub reader: Rc<dyn Reader>,
    pub catalog: Option<Rc<dyn Catalog>>,
    pub navigation: Option<Rc<dyn Navigation>>,
    pub writer: Option<Rc<dyn Writer>>,
    pub creator: Option<Rc<dyn Creator>>,
    pub importer: Option<Rc<dyn Importer>>,
    /// There when the project can keep versions, also before it does.
    pub versions: Option<Rc<dyn Versions>>,
}

impl Resources {
    /// Only looks at files: nothing can be saved, browsed or opened with it.
    pub fn reading(reader: Rc<dyn Reader>) -> Self {
        Self {
            reader,
            catalog: None,
            navigation: None,
            writer: None,
            creator: None,
            importer: None,
            versions: None,
        }
    }

    pub async fn read(&self, owner: &str, target: &str) -> Result<IncludedResource, String> {
        let mut file = self.reader.read(owner, target).await?;
        // A revision identifies a snapshot. It grants no write permission.
        if self.writer.is_none() {
            file.revision = None;
        }
        Ok(file)
    }

    pub fn url(&self, owner: &str, target: &str) -> Option<String> {
        self.navigation.as_ref()?.url(owner, target)
    }
}

/// An owner is a stable path under a logical root. Authored targets such as
/// "../topics/intro.adoc" are resolved by the reader, never used as owners.
pub(crate) fn valid_path(path: &str) -> bool {
    !path.trim().is_empty()
        && !path.contains([':', '\\'])
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

#[test]
fn owners_are_canonical_project_paths() {
    assert!(valid_path("topics/Översikt 2.adoc"));
    for path in [
        "",
        "/tmp/file",
        "file:",
        "c:\\topic",
        "a//b",
        "a/../b",
        ".",
        "../file",
        "a/.",
        "a/",
        "a\nb",
    ] {
        assert!(!valid_path(path), "{path:?}");
    }
}
