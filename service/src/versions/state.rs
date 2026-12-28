//! How a project stands: whether it keeps versions, and what has changed.
//! Everything is read again each time, because other programs can work with
//! the same folder.
use super::{
    api::is_document,
    locks::{locks, tidy, untidy},
    model::{Availability, Change, FileKind, Status, What},
    sections,
    start::{STARTING, begun},
    store::Store,
    *,
};
use crate::{
    config,
    files::{self, TEMPORARY},
    project_config::FILE_NAME,
    versions::git::Repo,
};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::Read,
};

/// Texts longer than this are listed without a title or sections.
const LONGEST_TEXT: u64 = 4 << 20;
/// The files that Git keeps while something is unfinished.
const HALFWAY: [&str; 7] = [
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "rebase-merge",
    "rebase-apply",
    "sequencer",
    "BISECT_LOG",
];

/// Where the history of a project folder is.
pub(super) enum Place<'a> {
    Nowhere,
    /// Its settings point to another folder. Nothing may be read or changed.
    Elsewhere,
    Here(Box<Project<'a>>),
}

impl<'a> Place<'a> {
    /// The project, when it has a history of its own.
    pub fn project(self) -> Result<Project<'a>, Problem> {
        match self {
            Place::Here(project) => Ok(*project),
            Place::Elsewhere => Err(Problem::new(OTHER_FOLDER)),
            Place::Nowhere => Err(Problem::new(NOT_ON)),
        }
    }
}

/// A project with a history, as it was when it was read.
pub(super) struct Project<'a> {
    pub repo: Repo<'a>,
    /// The folder of the history, and the one it shares with other folders
    /// that have the same history.
    pub history: PathBuf,
    pub shared: PathBuf,
    /// The project folder as the history names it, `docs/` for example.
    pub prefix: String,
    /// The current branch and its last version.
    pub branch: Option<String>,
    pub last: Option<String>,
    /// The project's own branch, from its history or else from its settings file.
    pub own: Option<String>,
    /// True when the history itself names it: the writer chose to use it.
    pub chosen: bool,
    pub unfinished: bool,
    address: Option<String>,
    /// What a version can record, by name.
    pub entries: Vec<Entry>,
    /// Nothing at all differs, also not what a version can't record.
    clean: bool,
    /// Where Git LFS keeps its files, once somebody has asked.
    pub store: OnceCell<Store>,
}

/// A file that differs from the last version.
#[derive(Debug)]
pub(super) struct Entry {
    /// Relative to the project folder.
    pub path: String,
    pub what: What,
    /// The recorded content, if there is any.
    old: Option<String>,
}

impl Entry {
    /// A file that the editor itself has written.
    pub fn written(path: &str) -> Self {
        Self {
            path: path.to_owned(),
            what: What::Changed,
            old: None,
        }
    }
}

/// What `status` says about the project folder.
#[derive(Default)]
struct Listing {
    branch: Option<String>,
    last: Option<String>,
    conflict: bool,
    clean: bool,
    entries: Vec<Entry>,
    /// Staged by another program and then changed again, or no longer known.
    /// Only their content tells whether they differ from the last version.
    doubtful: Vec<String>,
}

#[derive(PartialEq)]
pub(super) enum OnDisk {
    File,
    Nothing,
    /// A link, for example. Versions leave it alone.
    Other,
}

impl Line {
    pub(super) fn of(branch: &str) -> Self {
        Self(format!("refs/heads/{branch}"))
    }

    /// The full name. It can't be taken for an option or another kind of name.
    pub(super) fn name(&self) -> &str {
        &self.0
    }
}

impl Versions {
    pub fn new(cfg: &Config) -> Self {
        let git = Git::find(cfg.git.as_deref(), cfg.runtime.as_deref());
        Self::from_parts(git, &cfg.project_root)
    }

    /// The versions of the project in `root`, kept with what `Git::find` gave.
    pub fn from_parts(git: Result<Git, &'static str>, root: &Path) -> Self {
        Self {
            git,
            root: dunce::canonicalize(root).unwrap_or_else(|_| root.to_owned()),
            known: Mutex::new(None),
            played: Mutex::new(None),
        }
    }

    /// How the project stands, and whether something is left for `repair`. That
    /// makes no difference to the answer. This changes nothing, so it can run
    /// beside anything else.
    pub fn status(&self) -> Result<(Status, bool), Problem> {
        let mut left = self.asides().next().is_some();
        let (mut changes, mut last) = (Vec::new(), None);
        let availability = match (&self.git, self.place(false)) {
            (Err(message), _) => Availability::NoGit {
                message: (*message).into(),
            },
            (_, Ok(Place::Nowhere)) => Availability::Off {
                project_name: config::project_name(&self.root),
            },
            (_, Ok(Place::Elsewhere)) => Availability::Paused {
                message: OTHER_FOLDER.into(),
                can_return: false,
            },
            (_, Ok(Place::Here(project))) => {
                left |= project.needs_repair();
                changes = self.changes(&project)?;
                last.clone_from(&project.last);
                match project.pause() {
                    Some(message) => {
                        let refused = project.no_return(message)?;
                        Availability::Paused {
                            message: refused.unwrap_or(message).into(),
                            can_return: refused.is_none(),
                        }
                    }
                    None if project.chosen => Availability::On,
                    None => Availability::Found {
                        connection: project.address.as_deref().and_then(address::connection),
                    },
                }
            }
            (_, Err(problem)) => return Err(problem),
        };
        let status = Status {
            availability,
            writer: None,
            changes,
            last,
        };
        Ok((status, left))
    }

    /// Finishes what an earlier change didn't come to. Nothing else may change
    /// the project meanwhile.
    pub fn repair(&self) {
        self.clear_aside();
        if let Err(Problem(_, message)) = self.place(true) {
            eprintln!("Versions: nothing was put right: {message}");
        }
    }

    /// The line that new versions go on. Only when versions are on.
    pub fn line(&self) -> Result<Line, Problem> {
        self.here()?.line()
    }

    /// The line to read versions from, also when none can be added.
    pub fn reading_line(&self) -> Result<Line, Problem> {
        self.reading()?.reading_line()
    }

    /// The project as far as reading old versions needs it. It changes nothing,
    /// so it can run beside anything else.
    pub(super) fn reading(&self) -> Result<Project<'_>, Problem> {
        let mut project = self.find()?.project()?;
        if project.own.is_none() {
            let head = ["symbolic-ref", "--quiet", "HEAD"];
            let head = project.repo.expecting(&[1]).run(&head, b"")?;
            let head = String::from_utf8_lossy(&head.stdout);
            let branch = head.trim_end().strip_prefix("refs/heads/");
            project.branch = branch.map(str::to_owned);
        }
        Ok(project)
    }

    /// The project, when it has a history of its own. For a change to it.
    pub(super) fn here(&self) -> Result<Project<'_>, Problem> {
        self.place(true)?.project()
    }

    /// Where the history is. One that a start of ours has begun, but that has
    /// no version yet, counts as none. With `repair`, it also finishes what an
    /// earlier change didn't come to.
    pub(super) fn place(&self, repair: bool) -> Result<Place<'_>, Problem> {
        let place = self.look(repair)?;
        if let Place::Here(project) = &place {
            let starting = project.history.join(STARTING);
            if starting.exists() {
                let any = ["for-each-ref", "--count=1"];
                if project.last.is_none() && asked(&project.repo, &any, b"")?.is_empty() {
                    return Ok(Place::Nowhere);
                }
                // The start only didn't come to its last step.
                if repair {
                    let _ = fs::remove_file(starting);
                }
            }
            if repair {
                tidy(&project.history, project.locks());
            }
        }
        Ok(place)
    }

    /// The same, also for a history that a start has begun.
    pub(super) fn look(&self, repair: bool) -> Result<Place<'_>, Problem> {
        let mut place = self.find()?;
        if let Place::Here(project) = &mut place {
            let mut listing = self.listing(project)?;
            if repair && project.mend(listing.last.as_deref()) {
                listing = self.listing(project)?;
            }
            let halfway = HALFWAY.map(|name| project.history.join(name));
            project.unfinished = listing.conflict || halfway.iter().any(|path| path.exists());
            project.settle(&mut listing)?;
            project.branch = listing.branch;
            project.last = listing.last;
            project.entries = listing.entries;
            project.clean = listing.clean;
        }
        Ok(place)
    }

    /// The same, without what only the files in the folder tell: `branch`,
    /// `last`, `unfinished`, `entries` and `clean` aren't filled in. Enough for
    /// reading old versions, and much faster.
    pub(super) fn find(&self) -> Result<Place<'_>, Problem> {
        let git = self.git.as_ref().map_err(|message| Problem::new(message))?;
        let repo = git.at(&self.root)?;
        // Before anything else: a setting can point Git at another folder.
        let question = [
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--show-prefix",
            "--git-dir",
            "--git-common-dir",
        ];
        let out = repo.expecting(&[128]).run(&question, b"")?;
        if out.code != 0 {
            // An unreadable history isn't the same as none.
            let begun = begun(&self.root.join(".git"));
            return if !begun && self.unreadable() {
                git::log(question[0], out.code, &out.errors);
                Err(Problem::failed())
            } else {
                Ok(Place::Nowhere)
            };
        }
        let text = String::from_utf8(out.stdout).map_err(|_| Problem::failed())?;
        let lines: Vec<&str> = text.lines().collect();
        let &[top, prefix, history, shared] = &lines[..] else {
            return Err(Problem::failed());
        };
        // Both are real paths: links resolved, and letters as the disk has them.
        let real = dunce::canonicalize(top).map_err(|_| Problem::failed())?;
        if !self.root.starts_with(&real) {
            return Ok(Place::Elsewhere);
        }
        if !prefix.is_empty() {
            let question = ["check-ignore", "-q", "--", "."];
            let out = repo.expecting(&[1]).run(&question, b"")?;
            match out.code {
                0 => return Ok(Place::Nowhere),
                1 => (),
                _ => return Err(Problem::failed()),
            }
        }
        let (branch, address) = own_settings(&repo)?;
        let branch = branch.filter(|name| is_branch(name));
        let chosen = branch.is_some();
        let own = branch.or_else(|| {
            let settings = config::read_dot_file(&self.root).ok().flatten()?;
            settings.versions_branch.filter(|name| is_branch(name))
        });
        let prefix = prefix.to_owned();
        Ok(Place::Here(Box::new(Project {
            own,
            chosen,
            address,
            ..Project::new(repo, history.into(), shared.into(), prefix)
        })))
    }

    /// True when a folder on the way up has a history that Git didn't accept.
    /// An empty `.git` folder above the project is none.
    fn unreadable(&self) -> bool {
        fs::symlink_metadata(self.root.join(".git")).is_ok()
            || self.root.ancestors().skip(1).any(|folder| {
                let history = folder.join(".git");
                history.is_file() || history.join("HEAD").exists()
            })
    }

    fn listing(&self, project: &Project) -> Result<Listing, Problem> {
        let status = [
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "-uall",
            "--no-renames",
            "--",
            ".",
        ];
        let out = asked(&project.repo, &status, b"")?;
        self.parse(&out, &project.prefix)
    }

    fn parse(&self, out: &[u8], prefix: &str) -> Result<Listing, Problem> {
        let mut listing = Listing {
            clean: true,
            ..Listing::default()
        };
        let regular = |mode: &str| matches!(mode, "100644" | "100755");
        const NOTHING: &str = "000000";
        let mut found: BTreeMap<String, Entry> = BTreeMap::new();
        // Known to the version but no longer to Git, so `?` may name them again.
        let mut dropped = HashSet::new();
        // Recorded links and projects. They stay, so nothing can take their place.
        let mut kept: Vec<String> = Vec::new();
        for record in out.split(|b| *b == 0).filter(|record| !record.is_empty()) {
            let Ok(record) = std::str::from_utf8(record) else {
                // The editor can't name this file, so it can't offer it.
                listing.clean = false;
                continue;
            };
            let own = |path: &str| {
                let path = path.strip_prefix(prefix).ok_or_else(Problem::failed)?;
                Ok::<_, Problem>(path.to_owned())
            };
            match record.split_once(' ').unwrap_or_default() {
                ("#", header) => match header.split_once(' ').unwrap_or_default() {
                    ("branch.oid", id) if id != "(initial)" => listing.last = Some(id.into()),
                    ("branch.head", name) if is_branch(name) => listing.branch = Some(name.into()),
                    _ => (),
                },
                ("1", rest) => {
                    let fields: Vec<&str> = rest.splitn(8, ' ').collect();
                    let &[state, _, before, _, now, old, _, path] = &fields[..] else {
                        return Err(Problem::failed());
                    };
                    let path = own(path)?;
                    // The editor writes in it when versions are turned on. Git
                    // takes that along, or doesn't go back.
                    listing.clean &= state == ".M" && path == FILE_NAME;
                    let recorded = before != NOTHING;
                    let disk = if state.starts_with('D') {
                        dropped.insert(path.clone());
                        self.on_disk(&path)
                    } else if now == NOTHING {
                        OnDisk::Nothing
                    } else if regular(now) {
                        OnDisk::File
                    } else {
                        OnDisk::Other
                    };
                    if recorded && !regular(before) {
                        kept.push(path);
                        continue;
                    }
                    let what = match (recorded, disk) {
                        (_, OnDisk::Other) | (false, OnDisk::Nothing) => continue,
                        (true, OnDisk::Nothing) => What::Removed,
                        (true, OnDisk::File) => What::Changed,
                        (false, OnDisk::File) => What::Added,
                    };
                    let twice = !state.contains('.') || state.starts_with('D');
                    if what == What::Changed && twice {
                        listing.doubtful.push(path.clone());
                    }
                    let old = recorded.then(|| old.to_owned());
                    found.insert(path.clone(), Entry { path, what, old });
                }
                ("?", path) => {
                    // A project inside this one keeps its own versions.
                    if path.ends_with('/') {
                        continue;
                    }
                    let path = own(path)?;
                    // The service's own temporary files and folders.
                    let ours = path.split('/').any(|name| name.starts_with(TEMPORARY));
                    // Going back leaves files alone that no version has, so
                    // the editor's own ones don't have to be gone first.
                    listing.clean &= ours || path == FILE_NAME;
                    if !ours && !dropped.contains(&path) && self.on_disk(&path) == OnDisk::File {
                        let (what, old) = (What::Added, None);
                        found.insert(path.clone(), Entry { path, what, old });
                    }
                }
                ("u", _) => {
                    listing.conflict = true;
                    listing.clean = false;
                }
                // Nothing else was asked for.
                _ => return Err(Problem::failed()),
            }
        }
        let kept: HashSet<&str> = kept.iter().map(String::as_str).collect();
        let parents: HashSet<&str> = kept.iter().flat_map(|path| above(path)).collect();
        found.retain(|path, _| {
            !parents.contains(path.as_str()) && !above(path).any(|folder| kept.contains(folder))
        });
        listing.entries = found.into_values().collect();
        Ok(listing)
    }

    pub(super) fn on_disk(&self, path: &str) -> OnDisk {
        // What a linked folder holds isn't in the project.
        if above(path).any(|folder| files::linked(&self.root.join(folder))) {
            return OnDisk::Nothing;
        }
        let file = self.root.join(path);
        match fs::symlink_metadata(&file) {
            Ok(meta) if meta.is_file() && !files::linked(&file) => OnDisk::File,
            Ok(meta) if !meta.is_dir() || files::linked(&file) => OnDisk::Other,
            _ => OnDisk::Nothing,
        }
    }

    /// The changes as the writer sees them, with the titles of documents.
    fn changes(&self, project: &Project) -> Result<Vec<Change>, Problem> {
        let mut now: HashMap<&str, String> = HashMap::new();
        let mut ids: Vec<&str> = Vec::new();
        for entry in &project.entries {
            if kind(&entry.path) != FileKind::Text {
                continue;
            }
            if entry.what != What::Removed {
                let Some(text) = self.text(&entry.path) else {
                    continue;
                };
                now.insert(&entry.path, text);
            }
            if let Some(id) = &entry.old {
                ids.push(id);
            }
        }
        let old = project.texts(&ids)?;
        let change = |entry: &Entry| {
            let old = entry.old.as_ref().and_then(|id| old.get(id));
            let now = now.get(entry.path.as_str());
            let sections = match (old, now) {
                (Some(old), Some(now)) => sections::changed(old, now),
                _ => Vec::new(),
            };
            Change {
                path: entry.path.clone(),
                kind: kind(&entry.path),
                what: entry.what.clone(),
                title: now.or(old).and_then(|text| sections::title(text)),
                sections,
            }
        };
        Ok(project.entries.iter().map(change).collect())
    }

    /// The title of each document in the folder, or `None` for one that has no
    /// title or can't be read.
    pub fn titles(&self, paths: &[String]) -> BTreeMap<String, Option<String>> {
        let title = |path: &String| sections::title(&self.text(path)?);
        let text = paths.iter().filter(|path| is_document(path));
        text.map(|path| (path.clone(), title(path))).collect()
    }

    /// The text in the folder, never through a link.
    fn text(&self, path: &str) -> Option<String> {
        let mut bytes = Vec::new();
        let file = files::open(&self.root, path).ok()?;
        file.take(LONGEST_TEXT + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= LONGEST_TEXT).then(|| String::from_utf8_lossy(&bytes).into_owned())
    }
}

impl<'a> Project<'a> {
    /// Only where the history is.
    pub fn new(repo: Repo<'a>, history: PathBuf, shared: PathBuf, prefix: String) -> Self {
        Self {
            repo,
            history,
            shared,
            prefix,
            branch: None,
            last: None,
            own: None,
            chosen: false,
            unfinished: false,
            address: None,
            entries: Vec::new(),
            clean: false,
            store: OnceCell::new(),
        }
    }
}

impl Project<'_> {
    /// Why nothing can be saved in a project that has a branch of its own.
    pub fn pause(&self) -> Option<&'static str> {
        self.own.as_ref()?;
        if self.chosen && self.unfinished {
            Some(UNFINISHED)
        } else if self.own != self.branch {
            Some(OTHER_TOOL)
        } else {
            None
        }
    }

    pub fn line(&self) -> Result<Line, Problem> {
        match (self.pause(), &self.own) {
            (Some(message), _) => Err(Problem::new(message)),
            (None, Some(own)) if self.chosen => Ok(Line::of(own)),
            _ => Err(Problem::new(NOT_ON)),
        }
    }

    /// The project's own line, or else the current one: a history that the
    /// writer hasn't chosen to use can be read too.
    pub fn reading_line(&self) -> Result<Line, Problem> {
        let branch = self.own.as_ref().or(self.branch.as_ref());
        let branch = branch.ok_or_else(|| Problem::new(OTHER_TOOL))?;
        Ok(Line::of(branch))
    }

    /// Why a paused project can't go back to its own branch. `None` when it can.
    /// What `pause` said is the answer unless the writer can do something here.
    pub fn no_return(&self, pause: &'static str) -> Result<Option<&'static str>, Problem> {
        Ok(match (self.has_way_back()?, self.clean) {
            (true, true) => None,
            (true, false) => Some(CHANGED_SINCE),
            (false, _) => Some(pause),
        })
    }

    /// True when going back would lose nothing that is saved. Files with
    /// changes that aren't saved can still be in the way.
    fn has_way_back(&self) -> Result<bool, Problem> {
        let (Some(own), Some(last)) = (&self.own, &self.last) else {
            return Ok(false);
        };
        // In a subfolder, it would also change files outside the project.
        if self.unfinished || !self.prefix.is_empty() {
            return Ok(false);
        }
        if self.version_at(Line::of(own).name())?.is_none() {
            return Ok(false);
        }
        if self.branch.is_none() {
            // Nothing else may lead to the current version.
            let holds = format!("--contains={last}");
            let holders = [
                "for-each-ref",
                "--count=1",
                &holds,
                "refs/heads",
                "refs/remotes",
                "refs/tags",
            ];
            if asked(&self.repo, &holders, b"")?.is_empty() {
                return Ok(false);
            }
        }
        // These programs would change the files on their way to the folder.
        Ok(self.filters()?.is_empty())
    }

    /// The names of the filters that any settings define, without LFS.
    pub fn filters(&self) -> Result<Vec<String>, Problem> {
        let filters = [
            "config",
            "--null",
            "--name-only",
            "--get-regexp",
            r"^filter\.",
        ];
        let out = self.repo.expecting(&[1]).run(&filters, b"")?;
        // 1 means that there are none.
        if !matches!(out.code, 0 | 1) {
            return Err(Problem::failed());
        }
        let names = String::from_utf8_lossy(&out.stdout);
        let names = names.split('\0').filter_map(|name| {
            let (name, _) = name.strip_prefix("filter.")?.rsplit_once('.')?;
            (name != "lfs").then(|| name.to_owned())
        });
        Ok(names.collect())
    }

    /// True when `Versions::repair` has something to do here.
    fn needs_repair(&self) -> bool {
        let unlocked = !self.history.join("index.lock").exists();
        self.history.join(STARTING).exists()
            || unlocked && self.pending().exists()
            || untidy(&self.history, &self.locks())
    }

    pub fn locks(&self) -> Vec<PathBuf> {
        locks(&self.history, &self.shared, self.own.as_deref())
    }

    /// How long the recorded contents in `ids` are.
    pub fn sizes(&self, ids: &[&str]) -> Result<HashMap<String, u64>, Problem> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = ids.join("\n") + "\n";
        let out = self
            .repo
            .read(&["cat-file", "--batch-check"], ids.as_bytes())?;
        // An id that has no content here has another kind of line.
        let sizes = String::from_utf8_lossy(&out.stdout);
        let size = |line: &str| {
            let mut fields = line.split(' ');
            let id = fields.next()?.to_owned();
            Some((id, fields.nth(1)?.parse().ok()?))
        };
        Ok(sizes.lines().filter_map(size).collect())
    }

    /// The recorded texts in `ids`, except the longest ones.
    pub(super) fn texts(&self, ids: &[&str]) -> Result<HashMap<String, String>, Problem> {
        let sizes = self.sizes(ids)?;
        let short = sizes.iter().filter(|(_, size)| **size <= LONGEST_TEXT);
        let ids: String = short.map(|(id, _)| format!("{id}\n")).collect();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let out = self.repo.read(&["cat-file", "--batch"], ids.as_bytes())?;
        Ok(objects(&out.stdout))
    }

    /// The last version on a line, given by its full name.
    pub fn version_at(&self, line: &str) -> Result<Option<String>, Problem> {
        let version = format!("{line}^{{commit}}");
        let question = ["rev-parse", "--verify", "--quiet", &version];
        let out = self.repo.expecting(&[1]).run(&question, b"")?;
        let id = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Ok((out.code == 0 && !id.is_empty()).then_some(id))
    }

    /// The names in what `diff --raw -z` printed, within the project folder.
    pub fn changed_names(&self, out: &[u8]) -> HashSet<String> {
        // Each file has two fields, and the name is the second.
        let names = out.split(|b| *b == 0).skip(1).step_by(2);
        let names = names.filter_map(|name| {
            let name = String::from_utf8_lossy(name);
            name.strip_prefix(&self.prefix).map(str::to_owned)
        });
        names.collect()
    }

    /// Leaves out the doubtful files whose content is as in the last version.
    fn settle(&self, listing: &mut Listing) -> Result<(), Problem> {
        let (Some(last), false) = (&listing.last, listing.doubtful.is_empty()) else {
            return Ok(());
        };
        // Compared with a list made from the last version, so that what the
        // other program staged stays as it is.
        let dir = tempfile::tempdir()?;
        let apart = self.repo.with_index(&dir.path().join("index"));
        asked(&apart, &["read-tree", last], b"")?;
        let mut differ = HashSet::new();
        // Windows limits how long a command can be.
        for part in listing.doubtful.chunks(50) {
            let mut diff = vec!["diff", "--raw", "-z", "--no-renames", "--no-abbrev", "--"];
            diff.extend(part.iter().map(String::as_str));
            let out = asked(&apart, &diff, b"")?;
            differ.extend(self.changed_names(&out));
        }
        let doubtful: HashSet<&String> = listing.doubtful.iter().collect();
        listing
            .entries
            .retain(|entry| !doubtful.contains(&entry.path) || differ.contains(&entry.path));
        Ok(())
    }
}

/// What a command printed, or a problem when it failed.
pub(super) fn asked(repo: &Repo, args: &[&str], stdin: &[u8]) -> Result<Vec<u8>, Problem> {
    let out = repo.run(args, stdin)?;
    if out.code == 0 {
        Ok(out.stdout)
    } else {
        Err(Problem::failed())
    }
}

/// The folders that `path` is in, the nearest first.
pub(super) fn above(path: &str) -> impl Iterator<Item = &str> {
    path.rmatch_indices('/').map(|(end, _)| &path[..end])
}

pub(super) fn kind(path: &str) -> FileKind {
    let name = path.rsplit('/').next().unwrap_or_default();
    if files::draft(name) {
        FileKind::Text
    } else if files::mime(name).is_some_and(|mime| mime.starts_with("image/")) {
        FileKind::Picture
    } else {
        FileKind::Other
    }
}

/// The project's branch and the address of its service, from the settings of
/// the history itself. What applies to the whole computer doesn't count.
fn own_settings(repo: &Repo) -> Result<(Option<String>, Option<String>), Problem> {
    const BRANCH: &str = "asciidoc-editor.branch";
    const ADDRESS: &str = "remote.origin.url";
    let names = r"^(asciidoc-editor\.branch|remote\.origin\.url)$";
    let question = ["config", "--local", "--null", "--get-regexp", names];
    let out = repo.expecting(&[1]).run(&question, b"")?;
    // 1 means that there are none.
    if out.code > 1 || out.code < 0 {
        return Err(Problem::failed());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let last = |name| {
        let mut settings = text.rsplit('\0').filter_map(|s| s.split_once('\n'));
        settings.find(|s| s.0 == name).map(|s| s.1.to_owned())
    };
    Ok((last(BRANCH), last(ADDRESS)))
}

/// True when a branch can have this name. It can come from a file that anyone
/// wrote, so it's checked as Git does before it goes into a command.
fn is_branch(name: &str) -> bool {
    let refused = |c: char| c.is_ascii_control() || " ~^:?*[\\\u{fffd}".contains(c);
    !name.starts_with('-')
        && !matches!(name, "HEAD" | "@" | "(detached)")
        && !name.contains(refused)
        && !name.contains("..")
        && !name.contains("@{")
        && !name.ends_with('.')
        && name
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

/// Texts by id, from what `cat-file --batch` printed.
fn objects(mut out: &[u8]) -> HashMap<String, String> {
    let mut found = HashMap::new();
    while let Some(end) = out.iter().position(|b| *b == b'\n') {
        let header = String::from_utf8_lossy(&out[..end]).into_owned();
        out = &out[end + 1..];
        let mut fields = header.split(' ');
        let (id, size) = (fields.next(), fields.nth(1));
        // A missing one has only two fields, and nothing follows it.
        let (Some(id), Some(size)) = (id, size.and_then(|size| size.parse::<usize>().ok())) else {
            continue;
        };
        let Some(text) = out.get(..size) else { break };
        found.insert(id.to_owned(), String::from_utf8_lossy(text).into_owned());
        out = out.get(size + 1..).unwrap_or_default();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_branches_are_checked() {
        for name in ["main", "notes/2026", "Översikt", "a-b", "a.b", "#1"] {
            assert!(is_branch(name), "{name}");
        }
        for name in [
            "", "-", "-x", "a b", "a..b", "a//b", "/a", "a/", ".a", "a/.b", "a.", "a.lock",
            "a.lock/b", "a~1", "a^", "a:b", "a?", "a*", "a[", "a\\b", "a@{1}", "@", "HEAD", "a\nb",
            "a\u{7f}", "a\0",
        ] {
            assert!(!is_branch(name), "{name:?}");
        }
    }

    #[test]
    fn old_texts_are_read_by_size() {
        let out = b"aa blob 4\n1\n2\n\nbb missing\ncc blob 0\n\ndd blob 1\nx\n";
        let texts = objects(out);
        assert_eq!(texts.len(), 3);
        assert_eq!(
            (&*texts["aa"], &*texts["cc"], &*texts["dd"]),
            ("1\n2\n", "", "x")
        );
        assert!(objects(b"aa blob 9\nshort").is_empty());
    }
}
