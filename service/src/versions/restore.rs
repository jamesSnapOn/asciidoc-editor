//! Brings files back as they were in a version. It writes over the writer's
//! files, so before that, what they hold must be in a version itself. Whatever
//! goes wrong on the way, the files are put back.
use super::{
    history::{LARGEST, OldEntry, about, check_name},
    model::{FileKind, Restored, RestoredFile, VersionKind},
    record::{check_writer, one_line, refuse},
    state::{Entry, Project, above, asked, kind},
    *,
};
use crate::{files, hash};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
};

/// How much one restore keeps in memory. Reading the largest file takes a few
/// times its size for a moment.
pub(super) const TOGETHER: u64 = if cfg!(test) { 8 << 20 } else { 1 << 30 };

/// Where another program can do something in between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    BeforeRecording,
    AfterRecording,
    /// Before the file with this number is written.
    Writing(usize),
    PuttingBack,
}

#[cfg(test)]
type Meanwhile = Option<Box<dyn FnMut(Step)>>;

#[cfg(test)]
thread_local! {
    /// What another program does at each step.
    pub(super) static MEANWHILE: std::cell::RefCell<Meanwhile> =
        const { std::cell::RefCell::new(None) };
}

fn reached(step: Step) {
    #[cfg(test)]
    MEANWHILE.with_borrow_mut(|then| {
        if let Some(then) = then {
            then(step);
        }
    });
    let _ = step;
}

/// A file that differs from the version to restore.
struct Old {
    /// As it was asked for, and as the history has it.
    path: String,
    name: String,
    /// The content in the version, as the folder would get it.
    content: Vec<u8>,
    /// What the folder has now, if anything.
    now: Option<Vec<u8>>,
}

impl Versions {
    /// Brings `files` back as they were in the version `id`. Everything that
    /// has changed in the project becomes a version of its own first.
    pub fn restore(
        &self,
        line: &Line,
        writer: &Writer,
        id: &str,
        files: &[String],
    ) -> Result<Restored, Problem> {
        check_writer(writer)?;
        for path in files {
            check_name(path)?;
        }
        let project = self.here()?;
        if project.line()? != *line {
            return Err(Problem::new(OTHER_TOOL));
        }
        project.check_version(id, line)?;
        let last = project.last.clone().ok_or_else(Problem::failed)?;
        let version = project.entries_at(id, &project.as_recorded(files)?)?;
        let mut old = self.differing(&project, files, &version)?;
        if old.is_empty() {
            return Err(Problem::new(ALREADY));
        }
        let held = self.check_place(&project, &last, &mut old)?;
        for old in &mut old {
            old.keep_line_endings(&project, &version[&old.name], held.get(&old.name))?;
        }
        let converted = project.converted(old.iter().map(|old| &old.name))?;
        old.retain(|old| {
            let now = old.now.as_deref();
            let same = |now| converted.contains(&old.name) && old.is_same_text(now);
            now != Some(&old.content) && !now.is_some_and(same)
        });
        if old.is_empty() {
            return Err(Problem::new(ALREADY));
        }
        let note = project.note(id)?;
        let note: String = note
            .chars()
            .map(|c| if one_line(&c.to_string()) { c } else { ' ' })
            .collect();

        reached(Step::BeforeRecording);
        let (project, last) = if project.entries.is_empty() {
            (project, last)
        } else {
            let all: Vec<&Entry> = project.entries.iter().collect();
            let kind = VersionKind::BeforeRestoring;
            let before = self.record(&project, &all, writer, BEFORE_RESTORING, kind)?;
            let now = self.here()?;
            if now.last.as_ref() != Some(&before.id) || now.line()? != *line {
                return Err(Problem::new(BUSY));
            }
            (now, before.id)
        };
        reached(Step::AfterRecording);
        self.check_recorded(&project, &last, &old)?;

        let mut change = Change::new(&self.root);
        for (number, old) in old.iter().enumerate() {
            reached(Step::Writing(number));
            change.write(old)?;
        }
        let new = written(&old);
        let version = self.record(
            &project,
            &new.iter().collect::<Vec<_>>(),
            writer,
            &RESTORED.replace("{}", &note),
            VersionKind::Restored,
        );
        let version = version.map_err(|problem| {
            let problem = if problem.1 == NOTHING_CHANGED {
                Problem::new(ALREADY)
            } else {
                problem
            };
            change.undo(problem)
        })?;
        let files = old.into_iter().map(Old::restored).collect();
        Ok(Restored { version, files })
    }

    /// Those of `files` that the folder doesn't have as `version` has them.
    fn differing(
        &self,
        project: &Project,
        files: &[String],
        version: &HashMap<String, OldEntry>,
    ) -> Result<Vec<Old>, Problem> {
        let names = project.as_recorded(files)?;
        for (path, name) in files.iter().zip(&names) {
            match version.get(name) {
                Some(entry) if !entry.is_folder() => (),
                _ => return Err(about(400, NOT_IN_VERSION, path)),
            }
        }
        let same = self.same(project, version)?;
        let mut seen = HashSet::new();
        let mut old: Vec<Old> = Vec::new();
        let mut total = 0;
        for (path, name) in files.iter().zip(names) {
            if !same.contains(&name) && seen.insert(name.clone()) {
                let entry = &version[&name];
                check_total(total + entry.size.unwrap_or_default().min(LARGEST))?;
                let content = project.original(&name, entry, path)?;
                total += content.len() as u64;
                check_total(total)?;
                old.push(Old {
                    content,
                    now: None,
                    path: path.clone(),
                    name,
                });
            }
        }
        Ok(old)
    }

    /// The files in the folder with the same content as in `entries`, as far
    /// as a version can tell. It looks at the files themselves. The project's
    /// own list can say that a file is as it was without a look at it.
    fn same(
        &self,
        project: &Project,
        entries: &HashMap<String, OldEntry>,
    ) -> Result<HashSet<String>, Problem> {
        let mut same: HashSet<String> = HashSet::new();
        let mut list = String::new();
        for (name, entry) in entries.iter().filter(|(_, entry)| entry.is_file()) {
            // Without a file there, or with a link, nothing is the same.
            if let Ok(file) = files::open(&self.root, name) {
                let mode = mode(&file.metadata()?);
                list += &format!("{mode} {}\t{}{name}\0", entry.id, project.prefix);
                same.insert(name.clone());
            }
        }
        if !same.is_empty() {
            let dir = tempfile::tempdir()?;
            let repo = project.repo.clone().recording();
            let apart = repo.with_index(&dir.path().join("index"));
            let fill = ["update-index", "-z", "--index-info"];
            asked(&apart, &fill, list.as_bytes())?;
            let diff = ["diff", "--raw", "-z", "--no-renames", "--no-abbrev", "--"];
            for name in project.changed_names(&asked(&apart, &diff, b"")?) {
                same.remove(&name);
            }
        }
        Ok(same)
    }

    /// Reads what the folder has in the place of the files, and gives what a
    /// version has of it, or would have. Refuses when that isn't all of it: for
    /// a file that the project ignores, for example, or one behind a link.
    fn check_place(
        &self,
        project: &Project,
        last: &str,
        old: &mut [Old],
    ) -> Result<HashMap<String, OldEntry>, Problem> {
        let mut names: Vec<String> = Vec::new();
        for old in &*old {
            names.push(old.name.clone());
            names.extend(above(&old.name).map(str::to_owned));
        }
        names.sort();
        names.dedup();
        let mut recorded = project.entries_at(last, &names)?;
        let unwatched = project.unwatched(&*old)?;
        let changed: HashSet<&str> = project.entries.iter().map(|e| e.path.as_str()).collect();
        let mut total: u64 = old.iter().map(|old| old.content.len() as u64).sum();
        let (mut refused, mut respelled) = (Vec::new(), Vec::new());
        let mut held = HashMap::new();
        for old in &mut *old {
            // A link or a project that the last version has stays in it.
            let kept = |name: &str| {
                let entry = recorded.get(name);
                entry.is_some_and(|entry| !entry.is_file() && !entry.is_folder())
            };
            let free = !kept(&old.name)
                && !above(&old.name).any(|folder| kept(folder) || self.is_apart(folder))
                && !unwatched.contains(&old.name);
            let mut other = false;
            for folder in above(&old.name).filter(|_| free) {
                let known = recorded.get(folder).is_some_and(OldEntry::is_folder);
                other |= !known && !self.is_spelled(project, folder)?;
            }
            match files::find(&self.root, &old.path) {
                Ok(_) if free && other => respelled.push(old.path.as_str()),
                Ok(None) if free => (),
                Ok(Some(file)) if free => {
                    let size = file.metadata()?.len();
                    if size > LARGEST {
                        return Err(about(413, TOO_LARGE, &old.path));
                    }
                    total += size;
                    check_total(total)?;
                    let mut now = Vec::new();
                    file.take(LARGEST + 1).read_to_end(&mut now)?;
                    if !changed.contains(old.name.as_str()) {
                        match recorded.remove(&old.name) {
                            Some(entry) if project.holds(&old.name, &entry, &now)? => {
                                held.insert(old.name.clone(), entry);
                            }
                            _ => refused.push(old.path.as_str()),
                        }
                    }
                    old.now = Some(now);
                }
                _ => refused.push(old.path.as_str()),
            }
        }
        refuse(NOT_KEPT, &refused)?;
        refuse(OTHER_LETTERS, &respelled)?;
        // Every change is saved first, also in files that aren't restored.
        self.check_programs(
            project,
            &project.entries.iter().collect::<Vec<_>>(),
            UNDO_FIRST,
        )?;
        let new = written(old);
        self.check_programs(project, &new.iter().collect::<Vec<_>>(), RESTORE_REST)?;

        // Only a try can tell what a version would have of the changed ones.
        let others = old.iter().zip(&new);
        let others = others.filter(|(old, _)| old.now.is_some() && !held.contains_key(&old.name));
        let (others, new): (Vec<&Old>, Vec<&Entry>) = others.unzip();
        let mut tried = self.tried(project, &new)?;
        self.check_content(project, &tried, UNDO_FIRST)?;
        let mut refused = Vec::new();
        for old in others {
            let now = old.now.as_deref().unwrap_or_default();
            match tried.remove(&old.name) {
                Some(entry) if project.holds(&old.name, &entry, now)? => {
                    held.insert(old.name.clone(), entry);
                }
                _ => refused.push(old.path.as_str()),
            }
        }
        refuse(NOT_KEPT, &refused)?;
        Ok(held)
    }

    /// False for a folder that the disk has in other letters. A file in it would
    /// have one name for the disk, and another one in a version.
    fn is_spelled(&self, project: &Project, folder: &str) -> Result<bool, Problem> {
        let path = self.root.join(folder);
        if fs::symlink_metadata(&path).is_err() {
            return Ok(true);
        }
        let Some(real) = self.name_on_disk(folder)? else {
            return Ok(false);
        };
        // A Mac can also have the accents in another way.
        Ok(real == folder || project.as_recorded(&[real])? == [folder])
    }

    /// True for a folder with a history of its own, and for what is no folder.
    fn is_apart(&self, folder: &str) -> bool {
        let folder = self.root.join(folder);
        fs::symlink_metadata(folder.join(".git")).is_ok()
            || files::linked(&folder)
            || fs::symlink_metadata(&folder).is_ok_and(|meta| !meta.is_dir())
    }

    /// Makes sure that the last version has the files as they were read. Since
    /// then, another program can have changed them.
    fn check_recorded(&self, project: &Project, last: &str, old: &[Old]) -> Result<(), Problem> {
        let names: Vec<String> = old.iter().map(|old| old.name.clone()).collect();
        let recorded = project.entries_at(last, &names)?;
        for old in old {
            let Some(now) = &old.now else { continue };
            let entry = recorded.get(&old.name);
            let holds = |entry| project.holds(&old.name, entry, now);
            if entry.map(holds).transpose()? != Some(true) {
                return Err(about(409, CHANGED_MEANWHILE, &old.path));
            }
        }
        Ok(())
    }
}

impl Project<'_> {
    /// The files that somebody told Git to leave alone. It would never show
    /// that they have changed.
    fn unwatched(&self, old: &[Old]) -> Result<HashSet<String>, Problem> {
        let mut found = HashSet::new();
        // Windows limits how long a command can be.
        for part in old.chunks(50) {
            let mut list = vec!["ls-files", "-v", "-z", "--"];
            list.extend(part.iter().map(|old| old.name.as_str()));
            let out = asked(&self.repo, &list, b"")?;
            for line in String::from_utf8_lossy(&out).split_terminator('\0') {
                let (mark, name) = line.split_once(' ').ok_or_else(Problem::failed)?;
                if mark != "H" {
                    found.insert(name.to_owned());
                }
            }
        }
        Ok(found)
    }
}

impl Old {
    /// Git can change line endings between the history and the folder, when
    /// the computer is set up for it. Then the restored text gets those that
    /// the file in the folder has. Otherwise every byte comes back as it was.
    fn keep_line_endings(
        &mut self,
        project: &Project,
        version: &OldEntry,
        last: Option<&OldEntry>,
    ) -> Result<(), Problem> {
        let (Some(now), Some(last)) = (&self.now, last) else {
            return Ok(());
        };
        let has = |text: &[u8]| text.windows(2).any(|two| two == b"\r\n");
        let text = |content| content::is_text(&self.path, content);
        if has(now) == has(&self.content) || !text(now) || !text(&self.content) {
            return Ok(());
        }
        let as_recorded = project.as_it_is(version)?;
        let last = project.as_it_is(last)?;
        if has(&self.content) {
            // Only on its way to the folder did the text get these.
            if *now == last && with_crlf(&as_recorded) == self.content {
                self.content = as_recorded;
            }
        } else if *now != last && *now == with_crlf(&last) && as_recorded == self.content {
            // The file lost its own on the way to the history.
            self.content = with_crlf(&as_recorded);
        }
        Ok(())
    }

    fn is_same_text(&self, now: &[u8]) -> bool {
        content::same_text(&self.path, now, &self.content)
    }

    fn restored(self) -> RestoredFile {
        RestoredFile {
            previous: self.now.map(hash),
            revision: hash(&self.content),
            source: (kind(&self.path) != FileKind::Picture && files::text(&self.content).is_ok())
                .then(|| String::from_utf8_lossy(&self.content).into_owned()),
            path: self.path,
        }
    }
}

fn written(old: &[Old]) -> Vec<Entry> {
    old.iter().map(|old| Entry::written(&old.name)).collect()
}

fn check_total(size: u64) -> Result<(), Problem> {
    if size > TOGETHER {
        return Err(Problem(413, TOO_MANY.into()));
    }
    Ok(())
}

fn with_crlf(text: &[u8]) -> Vec<u8> {
    let mut found = Vec::with_capacity(text.len() + text.len() / 16);
    for (at, byte) in text.iter().enumerate() {
        if *byte == b'\n' && (at == 0 || text[at - 1] != b'\r') {
            found.push(b'\r');
        }
        found.push(*byte);
    }
    found
}

/// The mode that a version would give this file, so that a comparison only
/// finds other content.
fn mode(meta: &fs::Metadata) -> &'static str {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o100 != 0 {
            return "100755";
        }
    }
    let _ = meta;
    "100644"
}

/// What has been written so far.
struct Change<'a> {
    root: &'a Path,
    written: Vec<&'a Old>,
    /// The folders that were made, each after the one it's in.
    folders: Vec<String>,
}

impl<'a> Change<'a> {
    fn new(root: &'a Path) -> Self {
        Self {
            root,
            written: Vec::new(),
            folders: Vec::new(),
        }
    }

    /// Writes one file, if the folder still has what was recorded. Otherwise
    /// everything is put back.
    fn write(&mut self, old: &'a Old) -> Result<(), Problem> {
        let missing = |folder: &&str| fs::symlink_metadata(self.root.join(folder)).is_err();
        let mut made: Vec<_> = above(&old.path)
            .take_while(missing)
            .map(str::to_owned)
            .collect();
        made.reverse();
        self.folders.extend(made);
        match files::put(self.root, &old.path, old.now.as_deref(), &old.content) {
            Ok(true) => {
                self.written.push(old);
                Ok(())
            }
            Ok(false) => Err(self.undo(about(409, CHANGED_MEANWHILE, &old.path))),
            Err(error) => {
                eprintln!("Versions: {} wasn't restored: {error:#}", old.path);
                Err(self.undo(Problem(500, CANT_RESTORE.into())))
            }
        }
    }

    /// Puts everything back that is still as it was written. Gives `problem`,
    /// or the names of the files that couldn't be put back.
    fn undo(&mut self, problem: Problem) -> Problem {
        reached(Step::PuttingBack);
        let mut stuck = Vec::new();
        for old in self.written.drain(..).rev() {
            let done = match &old.now {
                Some(now) => files::put(self.root, &old.path, Some(&old.content), now),
                None => files::take_back(self.root, &old.path, &old.content),
            };
            if !matches!(done, Ok(true)) {
                eprintln!("Versions: {} wasn't put back: {done:?}", old.path);
                stuck.push(old.path.as_str());
            }
        }
        for folder in self.folders.drain(..).rev() {
            // One that has something in it stays.
            let _ = files::remove_folder(self.root, &folder);
        }
        match refuse(NOT_PUT_BACK, &stuck) {
            Ok(()) => problem,
            Err(Problem(_, message)) => Problem(500, message),
        }
    }
}
