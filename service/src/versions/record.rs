//! Everything that changes a project's history. A version is only ever added
//! after the last one, and only what the writer chose goes into it.
use super::{
    content::{self, Pointer},
    history::OldEntry,
    locks::{MARKER, Marker, PAUSE, unlock},
    model::{VersionKind, What},
    state::{Entry, OnDisk, Project, above, asked},
    *,
};
use crate::{files, versions::git::Repo, workspace};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    thread,
};

/// In the folder of the history: a version, the project folder and the files,
/// until Git's list of files is right. Several projects can share a history,
/// so the name goes on with a code for the project folder.
pub(super) const PENDING: &str = "asciidoc-editor-unfinished";
/// Stands before the kind of a version, on the last line of its message.
pub(super) const KIND: &str = "AsciiDoc-Editor-Kind: ";
/// How many files a message names.
const NAMED: usize = 10;

/// The names for `update-index`, each followed by a NUL byte.
#[derive(Default)]
struct Names {
    /// Asked to look at these, Git refuses when their folder is a link now.
    gone: String,
    present: String,
}

impl Names {
    fn of(files: &[&Entry]) -> Self {
        let mut names = Self::default();
        for file in files {
            names.add(file.what == What::Removed, &file.path);
        }
        names
    }

    fn add(&mut self, gone: bool, path: &str) {
        let names = if gone {
            &mut self.gone
        } else {
            &mut self.present
        };
        names.push_str(path);
        names.push('\0');
    }

    /// Puts the files in Git's list. False when Git refuses. What is gone goes
    /// first, because it can be in the way of what is new.
    fn put(&self, repo: &Repo) -> anyhow::Result<bool> {
        let gone = ["update-index", "--force-remove", "-z", "--stdin"];
        let present = ["update-index", "--add", "--remove", "-z", "--stdin"];
        for (args, names) in [(&gone[..], &self.gone), (&present, &self.present)] {
            if !names.is_empty() && repo.run(args, names.as_bytes())?.code != 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// One text, for `PENDING`.
    fn write(&self) -> String {
        let marked = |mark: char, names: &str| -> String {
            let names = names.split_terminator('\0');
            names.map(|name| format!("{mark}{name}\0")).collect()
        };
        marked('-', &self.gone) + &marked('+', &self.present)
    }

    /// Reads what `write` gave, without the names in `skipped`.
    fn read(text: &str, skipped: &HashSet<String>) -> Self {
        let mut names = Self::default();
        for name in text.split_terminator('\0') {
            let (gone, path) = match (name.strip_prefix('-'), name.strip_prefix('+')) {
                (Some(path), _) => (true, path),
                (_, Some(path)) => (false, path),
                _ => continue,
            };
            if !skipped.contains(path) {
                names.add(gone, path);
            }
        }
        names
    }
}

impl Versions {
    /// Records those of `files` that still differ from the last version.
    pub fn save(
        &self,
        line: &Line,
        writer: &Writer,
        note: &str,
        files: &[String],
        kind: VersionKind,
    ) -> Result<Version, Problem> {
        let note = note.trim();
        // The editor's own notes can hold a whole note of the writer's.
        let long = kind == VersionKind::Saved && note.chars().count() > 200;
        if note.is_empty() || !one_line(note) || long {
            return Err(Problem(400, BAD_NOTE.into()));
        }
        check_writer(writer)?;
        let project = self.here()?;
        if project.line()? != *line {
            return Err(Problem::new(OTHER_TOOL));
        }
        self.record(
            &project,
            &chosen(&project.entries, files),
            writer,
            note,
            kind,
        )
    }

    /// Adds a version with `files` after the one that `project` was read at.
    pub(super) fn record(
        &self,
        project: &Project,
        files: &[&Entry],
        writer: &Writer,
        note: &str,
        kind: VersionKind,
    ) -> Result<Version, Problem> {
        if files.is_empty() {
            return Err(Problem::new(NOTHING_CHANGED));
        }
        let way_on = match kind {
            VersionKind::First => "",
            VersionKind::Saved => SAVE_REST,
            VersionKind::BeforeRestoring => UNDO_FIRST,
            VersionKind::Restored => RESTORE_REST,
        };
        // Whoever turned versions on, and with whatever note.
        let kind = if project.last.is_none() {
            VersionKind::First
        } else {
            kind
        };
        self.check_programs(project, files, way_on)?;
        unlock(&project.history, project.locks())?;
        project.mend(project.last.as_deref());
        let mut marker = Marker::new(&project.history)?;
        let message = message(note, &kind);
        let new = self.add(project, files, writer, &message, way_on, &mut marker)?;
        // The version is there now, so nothing from here on is a failure.
        let (author, time, files) = details(project, &new).unwrap_or_else(|| {
            let author = writer.name.trim().to_owned();
            (author, workspace::now(), files.len())
        });
        Ok(Version {
            id: new,
            note: note.to_owned(),
            kind,
            author,
            time,
            files,
            // Nobody asked about one document.
            other_documents: 0,
        })
    }

    /// The steps that make a version. It is made beside the project's own list
    /// of files, so what another program staged stays out of it.
    fn add(
        &self,
        project: &Project,
        files: &[&Entry],
        writer: &Writer,
        message: &str,
        way_on: &str,
        marker: &mut Marker,
    ) -> Result<String, Problem> {
        let line = project.line()?;
        let repo = project.repo.clone().recording();
        let dir = tempfile::tempdir()?;
        let apart = repo.with_index(&dir.path().join("index"));
        if let Some(last) = &project.last {
            asked(&apart, &["read-tree", last], b"")?;
        }
        let names = Names::of(files);
        if !names.put(&apart)? {
            return Err(Problem::failed());
        }
        self.check_content(project, &project.staged(&apart, files)?, way_on)?;
        let tree = id(&asked(&apart, &["write-tree"], b"")?)?;
        let mut commit = vec!["commit-tree", &tree];
        if let Some(last) = &project.last {
            let before = format!("{last}^{{tree}}");
            if id(&asked(&repo, &["rev-parse", "--verify", &before], b"")?)? == tree {
                return Err(Problem::new(NOTHING_CHANGED));
            }
            commit.extend(["-p", last]);
        }
        let signed = repo.with_writer(&writer.name, &writer.email);
        let new = id(&asked(&signed, &commit, message.as_bytes())?)?;

        // Reading large files takes time. Meanwhile, another program can have
        // taken a lock, or put the files of another branch in the folder.
        unlock(&project.history, project.locks())?;
        let current = repo
            .expecting(&[1])
            .run(&["symbolic-ref", "--quiet", "HEAD"], b"")?
            .stdout;
        if String::from_utf8_lossy(&current).trim_end() != line.name() {
            return Err(Problem::new(OTHER_TOOL));
        }
        let pending = project.pending();
        let text = format!("{new}\0{}\0{}", project.prefix, names.write());
        fs::write(&pending, text)?;
        marker.renew();
        // The line only moves from the version that this one follows.
        let zeros = "0".repeat(new.len());
        let last = project.last.as_ref().unwrap_or(&zeros);
        let update = ["update-ref", "-m", "Version", line.name(), &new, last];
        let moved = signed.run(&update, b"");
        marker.keep |= moved.is_err();
        if !matches!(&moved, Ok(out) if out.code == 0) {
            // Also a call that was stopped can have moved it.
            let now = project.version_at(line.name())?;
            if now.as_ref() != Some(&new) {
                let _ = fs::remove_file(&pending);
                moved?;
                let taken = now != project.last || project.locks().iter().any(|lock| lock.exists());
                return Err(if taken {
                    Problem::new(BUSY)
                } else {
                    Problem::failed()
                });
            }
        }
        marker.renew();
        for attempt in 0..4 {
            if attempt > 0 {
                thread::sleep(PAUSE);
            }
            match names.put(&repo) {
                Ok(true) => {
                    let _ = fs::remove_file(&pending);
                    break;
                }
                // The next look at the project tries again.
                Ok(false) => (),
                Err(error) => {
                    eprintln!("Versions: {error:#}");
                    marker.keep = true;
                    break;
                }
            }
        }
        Ok(new)
    }

    /// What a version would have of `files` as they are now. Nothing is added.
    pub(super) fn tried(
        &self,
        project: &Project,
        files: &[&Entry],
    ) -> Result<HashMap<String, OldEntry>, Problem> {
        if files.is_empty() {
            return Ok(HashMap::new());
        }
        let repo = project.repo.clone().recording();
        let dir = tempfile::tempdir()?;
        let apart = repo.with_index(&dir.path().join("index"));
        if let Some(last) = &project.last {
            asked(&apart, &["read-tree", last], b"")?;
        }
        if !Names::of(files).put(&apart)? {
            return Err(Problem::failed());
        }
        project.staged(&apart, files)
    }

    /// Refuses files that aren't text, but that lost something on their way to
    /// the version. A rule of the project can change line endings in pictures
    /// too, and then no version has the picture.
    pub(super) fn check_content(
        &self,
        project: &Project,
        staged: &HashMap<String, OldEntry>,
        way_on: &str,
    ) -> Result<(), Problem> {
        let encoded = project.encoded(staged.keys())?;
        // A shorter file tells that something changed, without reading it.
        let mut suspects = Vec::new();
        for (name, entry) in staged.iter().filter(|(_, entry)| entry.is_file()) {
            let Some(file) = self.opened(name) else {
                continue;
            };
            let encoded = encoded.contains(name);
            let as_it_was = entry.size == Some(file.metadata()?.len()) && !encoded;
            if !as_it_was && !content::has_text(name, file)? {
                suspects.push((name.as_str(), entry, encoded));
            }
        }
        let short = |entry: &OldEntry| entry.size <= Some(content::LONGEST_POINTER);
        let mut damaged = Vec::new();
        for (name, entry, encoded) in suspects {
            if short(entry) && Pointer::read(&project.as_it_is(entry)?).is_some() {
                continue;
            }
            // Every byte of a text in another encoding can come back.
            let whole = || -> Result<bool, Problem> {
                let mut now = Vec::new();
                let Some(mut file) = self.opened(name) else {
                    return Ok(false);
                };
                file.read_to_end(&mut now)?;
                Ok(project.original(name, entry, name)? == now)
            };
            if !encoded || content::is_picture(name) || !whole()? {
                damaged.push(name);
            }
        }
        damaged.sort();
        refuse(&format!("{CHANGED_BY_RULES}{way_on}"), &damaged)
    }

    /// A file to look at. A version can also have names that the editor doesn't
    /// open, such as those that start with a full stop.
    fn opened(&self, name: &str) -> Option<fs::File> {
        files::open(&self.root, name).ok().or_else(|| {
            let real = self.on_disk(name) == OnDisk::File;
            real.then(|| fs::File::open(self.root.join(name)).ok())?
        })
    }

    /// Refuses files that need a program which can't or mustn't run. Without
    /// it, a file that should be encrypted would be recorded as it is.
    pub(super) fn check_programs(
        &self,
        project: &Project,
        files: &[&Entry],
        way_on: &str,
    ) -> Result<(), Problem> {
        let present: Vec<&Entry> = files
            .iter()
            .copied()
            .filter(|entry| entry.what != What::Removed)
            .collect();
        if present.is_empty() {
            return Ok(());
        }
        let question = ["check-attr", "-z", "--stdin", "filter"];
        let names: String = present.iter().map(|e| format!("{}\0", e.path)).collect();
        let out = asked(&project.repo, &question, names.as_bytes())?;
        let out = String::from_utf8(out).map_err(|_| Problem::failed())?;
        let fields: Vec<&str> = out.split('\0').collect();
        let (answers, _) = fields.as_chunks::<3>();
        if answers.len() != present.len() {
            return Err(Problem::failed());
        }
        let lfs = self.git.as_ref().is_ok_and(|git| git.has_lfs());
        let filters = project.filters()?;
        let (mut pictures, mut others) = (Vec::new(), Vec::new());
        for &[path, _, filter] in answers {
            match filter {
                // Git says this when there is none, but also when there is one
                // with this name. `set` can always be a name.
                "unspecified" | "unset" if !filters.iter().any(|name| name == filter) => (),
                "lfs" if lfs => (),
                "lfs" => pictures.push(path),
                _ => others.push(path),
            }
        }
        refuse(&format!("{NEEDS_PROGRAM}{way_on}"), &others)?;
        refuse(NEEDS_LFS, &pictures)
    }
}

impl Project<'_> {
    /// What the list of files in `apart` has for `files`.
    fn staged(&self, apart: &Repo, files: &[&Entry]) -> Result<HashMap<String, OldEntry>, Problem> {
        let wanted: HashSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
        let out = asked(apart, &["ls-files", "--stage", "-z"], b"")?;
        let mut staged = HashMap::new();
        for line in String::from_utf8_lossy(&out).split_terminator('\0') {
            let (entry, name) = line.split_once('\t').ok_or_else(Problem::failed)?;
            let mut fields = entry.split(' ');
            let (Some(mode), Some(id)) = (fields.next(), fields.next()) else {
                return Err(Problem::failed());
            };
            if wanted.contains(name) {
                let entry = OldEntry {
                    mode: mode.into(),
                    id: id.into(),
                    size: None,
                };
                staged.insert(name.to_owned(), entry);
            }
        }
        let ids: Vec<&str> = staged.values().map(|entry| entry.id.as_str()).collect();
        let sizes = self.sizes(&ids)?;
        for entry in staged.values_mut() {
            entry.size = sizes.get(&entry.id).copied();
        }
        Ok(staged)
    }

    /// Those of `names` that a rule turns into another encoding.
    fn encoded<'n>(
        &self,
        names: impl Iterator<Item = &'n String>,
    ) -> Result<HashSet<String>, Problem> {
        let rules = self.rules(names, &["working-tree-encoding"])?;
        let encoded = rules.into_iter().filter(|(_, rule)| {
            let rule = rule[0].as_str();
            !matches!(rule, "unspecified" | "unset" | "set")
        });
        Ok(encoded.map(|(name, _)| name).collect())
    }

    /// Those of `names` whose line endings change on their way to a version.
    pub fn converted<'n>(
        &self,
        names: impl Iterator<Item = &'n String>,
    ) -> Result<HashSet<String>, Problem> {
        let rules = self.rules(names, &["text", "crlf", "eol"])?;
        let question = ["config", "--get", "core.autocrlf"];
        let out = self.repo.expecting(&[1]).run(&question, b"")?;
        let setting = String::from_utf8_lossy(&out.stdout).trim().to_lowercase();
        let always = out.code == 0 && !matches!(&*setting, "false" | "no" | "off" | "0");
        let converted = rules.into_iter().filter(|(_, rule)| {
            // `crlf` is the old name of `text`.
            let text = if rule[0] == "unspecified" {
                &rule[1]
            } else {
                &rule[0]
            };
            match text.as_str() {
                "unset" => false,
                "unspecified" => always || matches!(rule[2].as_str(), "lf" | "crlf"),
                _ => true,
            }
        });
        Ok(converted.map(|(name, _)| name).collect())
    }

    /// The values of `attributes` for each of `names`, in the same order.
    fn rules<'n>(
        &self,
        names: impl Iterator<Item = &'n String>,
        attributes: &[&str],
    ) -> Result<HashMap<String, Vec<String>>, Problem> {
        rules(&self.repo, &[], names, attributes)
    }

    pub(super) fn pending(&self) -> PathBuf {
        let name = if self.prefix.is_empty() {
            PENDING.to_owned()
        } else {
            format!("{PENDING}-{}", &crate::hash(&self.prefix)[..16])
        };
        self.history.join(name)
    }

    /// Finishes the last step of recording a version of this project, if it's
    /// still to be done. `last` is the last version now. True when that changed
    /// something. The version itself is safe, so a failure only means that a
    /// later call tries again.
    pub fn mend(&self, last: Option<&str>) -> bool {
        let pending = self.pending();
        let Ok(text) = fs::read_to_string(&pending) else {
            return false;
        };
        let lock = self.history.join("index.lock");
        if lock.exists() {
            return false;
        }
        let mut parts = text.splitn(3, '\0');
        let (version, prefix) = (parts.next(), parts.next());
        if prefix != Some(&self.prefix) {
            return false;
        }
        let Ok(skipped) = self.recorded_since(version.unwrap_or_default(), last) else {
            return false;
        };
        let Some(skipped) = skipped else {
            // It was never recorded, unless a call is just doing that.
            if !self.history.join(MARKER).exists() {
                let _ = fs::remove_file(pending);
            }
            return false;
        };
        let names = Names::read(parts.next().unwrap_or_default(), &skipped);
        let done = names.put(&self.repo.clone().recording());
        let done = done.is_ok_and(|done| done);
        if done || !lock.exists() {
            let _ = fs::remove_file(pending);
        }
        done
    }

    /// The files that newer versions than `version` changed. `None` when it
    /// isn't in the current line at all.
    fn recorded_since(
        &self,
        version: &str,
        last: Option<&str>,
    ) -> Result<Option<HashSet<String>>, Problem> {
        let (Ok(version), Some(last)) = (id(version.as_bytes()), last) else {
            return Ok(None);
        };
        if version == last {
            return Ok(Some(HashSet::new()));
        }
        let question = ["merge-base", "--is-ancestor", &version, last];
        if self.repo.expecting(&[1]).run(&question, b"")?.code != 0 {
            return Ok(None);
        }
        let diff = [
            "diff",
            "--raw",
            "-z",
            "--no-renames",
            "--no-abbrev",
            &version,
            last,
            "--",
        ];
        Ok(Some(self.changed_names(&asked(&self.repo, &diff, b"")?)))
    }
}

/// The ticked files that still differ. When a file became a folder or the
/// other way round, neither can be recorded without the other.
fn chosen<'a>(entries: &'a [Entry], ticked: &[String]) -> Vec<&'a Entry> {
    let ticked: HashSet<&str> = ticked.iter().map(String::as_str).collect();
    let paths = |what: What| {
        let found = entries.iter().filter(move |entry| entry.what == what);
        found.map(|e| e.path.as_str()).collect::<HashSet<_>>()
    };
    let (added, removed) = (paths(What::Added), paths(What::Removed));
    let mut wanted = ticked.clone();
    // A file became a folder: with it goes everything new in the folder, and
    // with any of that goes the file.
    for path in &added {
        if let Some(file) = above(path).find(|folder| removed.contains(folder))
            && (ticked.contains(path) || ticked.contains(file))
        {
            wanted.extend([*path, file]);
        }
    }
    // A folder became a file, which needs everything in the folder to go.
    let pairs: Vec<(&str, &str)> = removed
        .iter()
        .filter_map(|path| Some((*path, above(path).find(|folder| added.contains(folder))?)))
        .collect();
    for (path, file) in &pairs {
        if ticked.contains(path) {
            wanted.insert(file);
        }
    }
    for (path, file) in pairs {
        if wanted.contains(file) {
            wanted.insert(path);
        }
    }
    let files = entries.iter();
    files
        .filter(|entry| wanted.contains(entry.path.as_str()))
        .collect()
}

/// The id that a command printed.
fn id(out: &[u8]) -> Result<String, Problem> {
    let id = String::from_utf8_lossy(out).trim_end().to_owned();
    if matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(id)
    } else {
        Err(Problem::failed())
    }
}

/// Who recorded a version and when, as the timeline shows it, and how many
/// files it changed.
fn details(project: &Project, version: &str) -> Option<(String, String, usize)> {
    let log = [
        "log",
        "-1",
        "--first-parent",
        "--no-renames",
        "--raw",
        "-z",
        "--format=%an%x00%aI",
        version,
        "--",
    ];
    let out = asked(&project.repo, &log, b"").ok()?;
    let out = String::from_utf8_lossy(&out);
    let mut fields = out.split('\0');
    let (author, time) = (fields.next()?, fields.next()?);
    // Each file has two fields. The first starts with a colon.
    let first = fields.skip_while(|field| !field.trim_start().starts_with(':'));
    let files = first.filter(|field| !field.is_empty()).count() / 2;
    Some((author.into(), time.trim_end().into(), files))
}

fn message(note: &str, kind: &VersionKind) -> String {
    let kind = match kind {
        VersionKind::Saved => return format!("{note}\n"),
        VersionKind::First => "first",
        VersionKind::BeforeRestoring => "before-restoring",
        VersionKind::Restored => "restored",
    };
    format!("{note}\n\n{KIND}{kind}\n")
}

/// A problem that names the files, when there are any.
pub(super) fn refuse(message: &str, files: &[&str]) -> Result<(), Problem> {
    if files.is_empty() {
        return Ok(());
    }
    let mut named = files.iter().take(NAMED).copied().collect::<Vec<_>>();
    if files.len() > NAMED {
        named.push("…");
    }
    Err(Problem(409, message.replace("{}", &named.join(", "))))
}

pub(super) fn one_line(text: &str) -> bool {
    !text.contains(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

pub(crate) fn check_writer(writer: &Writer) -> Result<(), Problem> {
    if writer.name.trim().is_empty() {
        Err(Problem(400, NO_WRITER.into()))
    } else if writer.is_valid() && one_line(&writer.name) && one_line(&writer.email) {
        Ok(())
    } else {
        Err(Problem(400, BAD_WRITER.into()))
    }
}

/// `Project::rules` in `repo`, asked with `options`.
pub(super) fn rules<'n>(
    repo: &Repo,
    options: &[&str],
    names: impl Iterator<Item = &'n String>,
    attributes: &[&str],
) -> Result<HashMap<String, Vec<String>>, Problem> {
    let names: String = names.map(|name| format!("{name}\0")).collect();
    let mut rules: HashMap<String, Vec<String>> = HashMap::new();
    if names.is_empty() {
        return Ok(rules);
    }
    let question = [&["check-attr", "-z", "--stdin"], options, attributes].concat();
    let out = asked(repo, &question, names.as_bytes())?;
    let out = String::from_utf8(out).map_err(|_| Problem::failed())?;
    let fields: Vec<&str> = out.split('\0').collect();
    for &[name, _, value] in fields.as_chunks::<3>().0 {
        rules.entry(name.into()).or_default().push(value.into());
    }
    if rules.values().any(|rule| rule.len() != attributes.len()) {
        return Err(Problem::failed());
    }
    Ok(rules)
}
