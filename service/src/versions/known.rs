//! What the service remembers of old versions. A document can include many
//! files, and without this, each of them would need the same questions.
use super::{
    git::Git,
    history::OldEntry,
    names::folded,
    state::{Project, asked},
    *,
};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::Read,
    sync::{Arc, OnceLock, PoisonError},
    time::SystemTime,
};

/// How many versions are remembered. A comparison shows two.
const KEPT: usize = 4;

/// The files that a version has, by name.
pub(super) struct Files {
    entries: HashMap<String, OldEntry>,
    /// The names as `folded` gives them. `None` where that fits several.
    folded: OnceLock<HashMap<String, Option<String>>>,
}

impl Files {
    fn exact(&self, name: &str) -> Option<(&str, &OldEntry)> {
        let (name, entry) = self.entries.get_key_value(name)?;
        Some((name, entry))
    }

    /// The only file whose name differs from `name` just in capital letters or
    /// in how its accents are written.
    fn similar(&self, name: &str) -> Option<(&str, &OldEntry)> {
        let names = self.folded.get_or_init(|| {
            let mut names = HashMap::new();
            for name in self.entries.keys() {
                names
                    .entry(folded(name))
                    .and_modify(|known| *known = None)
                    .or_insert_with(|| Some(name.clone()));
            }
            names
        });
        self.exact(names.get(&folded(name))?.as_ref()?)
    }

    /// For each of `names` the recorded name and what it has. A document can
    /// name a file in other letters, and still works on many computers.
    pub fn find(
        &self,
        project: &Project,
        names: &[String],
    ) -> Result<Vec<Option<(&str, &OldEntry)>>, Problem> {
        let mut found: Vec<_> = names
            .iter()
            .map(|name| self.exact(name).or_else(|| self.similar(name)))
            .collect();
        let missing: Vec<usize> = (0..names.len()).filter(|at| found[*at].is_none()).collect();
        let left: Vec<String> = missing.iter().map(|at| names[*at].clone()).collect();
        for (at, name) in missing.into_iter().zip(project.as_recorded(&left)?) {
            found[at] = self.exact(&name);
        }
        Ok(found)
    }
}

/// Where versions are read from: the folders of the history, and the line.
#[derive(PartialEq)]
struct Source {
    history: PathBuf,
    shared: PathBuf,
    prefix: String,
    line: Line,
}

/// The versions of `source` that have been read. They are only right as long as
/// the history has the same `state`.
pub(super) struct Known {
    source: Source,
    /// `None` when it didn't stay the same while Git was asked. Then this is
    /// used only once.
    state: Option<Vec<Option<State>>>,
    /// Each was on the line when it was added. The last one was used last.
    versions: Vec<(String, Arc<Files>)>,
}

/// The size, the time and the start of a file, or the names in a folder.
#[derive(PartialEq)]
struct State(u64, Option<SystemTime>, Vec<u8>);

impl State {
    fn of(path: &Path) -> Option<Self> {
        if path.is_dir() {
            let names = fs::read_dir(path).ok()?.flatten();
            let mut names: Vec<_> = names.map(|entry| entry.file_name()).collect();
            names.sort();
            let names = names
                .iter()
                .flat_map(|name| [name.as_encoded_bytes(), b"/"].concat());
            return Some(Self(0, None, names.collect()));
        }
        let file = File::open(path).ok()?;
        let meta = file.metadata().ok().filter(|meta| meta.is_file())?;
        let mut start = Vec::new();
        // Some disks keep coarse times, but where a line ends is in here.
        file.take(4096).read_to_end(&mut start).ok()?;
        Some(Self(meta.len(), meta.modified().ok(), start))
    }
}

impl Source {
    fn of(project: Project) -> Result<Self, Problem> {
        Ok(Self {
            line: project.reading_line()?,
            history: project.history,
            shared: project.shared,
            prefix: project.prefix,
        })
    }

    /// Everything that tells which line it is and where it ends. Looking at
    /// these files is much faster than asking Git.
    fn state(&self, root: &Path) -> Vec<Option<State>> {
        let files = [
            self.history.join("HEAD"),
            self.history.join("config.worktree"),
            self.shared.join("config"),
            self.shared.join(self.line.name()),
            self.shared.join("packed-refs"),
            self.shared.join("reftable").join("tables.list"),
            root.join(crate::project_config::FILE_NAME),
        ];
        // The project, and the folders above it as far as the history covers.
        // Any of them can get a history that is nearer than this one.
        let folders = root.ancestors().take(self.prefix.matches('/').count() + 1);
        let nearer = folders.map(|folder| folder.join(".git"));
        // In the history itself, other names come and go all the time.
        let nearer = nearer.filter(|path| *path != self.history);
        let all = files.into_iter().chain(nearer);
        all.map(|path| State::of(&path)).collect()
    }

    fn project<'a>(&self, git: &'a Git, root: &Path) -> Project<'a> {
        let (history, shared) = (self.history.clone(), self.shared.clone());
        Project::new(git.repo(root), history, shared, self.prefix.clone())
    }
}

impl Known {
    /// Another program can go to another line between the question and the look
    /// at the files, so both have to say the same twice.
    fn new(versions: &Versions) -> Result<Self, Problem> {
        let ask = || Source::of(versions.reading()?);
        let mut known = Self {
            source: ask()?,
            state: None,
            versions: Vec::new(),
        };
        for _ in 0..3 {
            let state = known.source.state(&versions.root);
            let before = std::mem::replace(&mut known.source, ask()?);
            if known.source == before && known.source.state(&versions.root) == state {
                known.state = Some(state);
                break;
            }
        }
        Ok(known)
    }

    /// The files of the version `id`, when it's on the line.
    fn files(&mut self, project: &Project, id: &str) -> Result<Arc<Files>, Problem> {
        let known = self.versions.iter().position(|(known, _)| known == id);
        let version = match known {
            Some(at) => self.versions.remove(at),
            None => {
                project.check_version(id, &self.source.line)?;
                let list = ["ls-tree", "-r", "-l", "-z", id];
                let files = Files {
                    entries: history::entries(&asked(&project.repo, &list, b"")?)?,
                    folded: OnceLock::new(),
                };
                (id.to_owned(), Arc::new(files))
            }
        };
        let files = version.1.clone();
        if self.versions.len() == KEPT {
            self.versions.remove(0);
        }
        self.versions.push(version);
        Ok(files)
    }
}

impl Versions {
    /// The project and the files of the version `id`, when that is on the line
    /// to read from.
    pub(super) fn version(&self, id: &str) -> Result<(Project<'_>, Arc<Files>), Problem> {
        let git = self.git.as_ref().map_err(|message| Problem::new(message))?;
        // Others wait here, and then don't need to ask the same.
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.take_if(|known| known.state != Some(known.source.state(&self.root)));
        let known = match &mut *known {
            Some(known) => known,
            none => none.insert(Known::new(self)?),
        };
        let project = known.source.project(git, &self.root);
        let files = known.files(&project, id)?;
        Ok((project, files))
    }
}
